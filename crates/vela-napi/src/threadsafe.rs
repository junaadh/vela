//! Workers only enqueue opaque pointers. The owning loop calls JavaScript and
//! runs finalizers with a live addon environment, outside the queue lock.
use crate::scope::{Resource, leave, throws_uncaught};
use crate::*;
use std::sync::{
    Arc, Condvar, LazyLock, Mutex, RwLock,
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc::{Receiver, Sender, channel},
};
use vela_sys::poller::Waker;

type CallJs = unsafe extern "C" fn(napi_env, napi_value, *mut c_void, *mut c_void);
const FULL: napi_status = 15;
const CLOSING: napi_status = 16;

struct State {
    pending: VecDeque<usize>,
    users: usize,
    aborted: bool,
    /// The loop was told that there is something to do, and has not taken all of it.
    told: bool,
}
struct Queue {
    owner: Waker,
    /// Where the loop is told of this queue, by its id.
    ready: Sender<usize>,
    referenced: AtomicBool,
    state: Mutex<State>,
    space: Condvar,
    context: usize,
    limit: usize,
}

// Opaque IDs let a racing worker observe closing without dereferencing a freed handle.
static NEXT: AtomicUsize = AtomicUsize::new(1);
static QUEUES: LazyLock<RwLock<HashMap<usize, Arc<Queue>>>> = LazyLock::new(Default::default);

/// The functions of a loop. An addon can have thousands (a bundler has some for each plugin), so
/// those with something to do are told of and not looked for.
struct Local {
    functions: HashMap<usize, (Root, Arc<Queue>)>,
    ready: Sender<usize>,
    told: Receiver<usize>,
    /// The ids that came from `told`, in turn.
    waiting: VecDeque<usize>,
}

impl Default for Local {
    fn default() -> Self {
        let (ready, told) = channel();
        Local { functions: HashMap::new(), ready, told, waiting: VecDeque::new() }
    }
}

thread_local! {
    static LOCAL: RefCell<Local> = RefCell::default();
}

impl Queue {
    /// Tells the loop that `state`, this queue's, has something for it.
    fn tell(&self, id: usize, state: &mut State) {
        if !std::mem::replace(&mut state.told, true) {
            // A loop that has ended has nobody to tell.
            let _ = self.ready.send(id);
        }
        self.owner.wake();
    }
}
fn lookup(handle: *mut c_void) -> Option<Arc<Queue>> {
    QUEUES.read().unwrap().get(&(handle as usize)).cloned()
}

pub(crate) fn alive(cx: &mut Cx<'_>) -> bool {
    LOCAL.with_borrow_mut(|local| {
        local.waiting.extend(local.told.try_iter());
        let lives = |root: Root| cx.rooted(root).is_ok();
        local.functions.values().any(|(root, q)| q.referenced.load(Ordering::Relaxed) && lives(*root))
            || local.waiting.iter().filter_map(|id| local.functions.get(id)).any(|(root, _)| lives(*root))
    })
}

pub(crate) fn ready(cx: &mut Cx<'_>) -> Option<JsValue> {
    LOCAL.with_borrow_mut(|local| {
        local.waiting.extend(local.told.try_iter());
        for _ in 0..local.waiting.len() {
            let id = local.waiting.pop_front()?;
            let Some((root, q)) = local.functions.get(&id) else { continue };
            let callback = cx.rooted(*root).ok();
            // A call takes one item, and the last one ends a function nobody uses.
            let more = callback.is_none() || {
                let mut s = q.state.lock().unwrap();
                s.told = s.pending.len() + usize::from(s.users == 0) > 1;
                s.told
            };
            if more {
                local.waiting.push_back(id);
            }
            if callback.is_some() {
                return callback;
            }
        }
        None
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_threadsafe_function(
    env: napi_env,
    func: napi_value,
    resource: napi_value,
    name: napi_value,
    limit: usize,
    users: usize,
    finalize_data: *mut c_void,
    finalize: napi_finalize,
    context: *mut c_void,
    call_js: Option<CallJs>,
    result: *mut *mut c_void,
) -> napi_status {
    run(env, |env, cx| {
        if users == 0 || name.is_null() || result.is_null() || (func.is_null() && call_js.is_none())
        {
            return Err(Fail::Status(NAPI_INVALID_ARG));
        }
        let function = if func.is_null() {
            None
        } else {
            let f = from_napi(cx, func)?;
            if cx.kind(f)? != Kind::Function {
                return Err(Fail::Status(NAPI_INVALID_ARG));
            }
            Some(cx.root(f)?)
        };
        let resource = Resource::new(env, cx, resource, name)?;
        let q = Arc::new(Queue {
            owner: Waker::current(),
            ready: LOCAL.with_borrow(|local| local.ready.clone()),
            referenced: AtomicBool::new(true),
            context: context as usize,
            limit,
            state: Mutex::new(State {
                pending: VecDeque::new(),
                users,
                aborted: false,
                told: false,
            }),
            space: Condvar::new(),
        });
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let ptr = env.ptr();
        let dispatcher = cx.new_function("dispatch", 0, move |cx, _| {
            // SAFETY: environments are process-lived. Only the creating loop invokes this closure.
            let env = unsafe { &*ptr };
            let Some(queue) = lookup(id as *mut c_void) else {
                return Ok(cx.undefined());
            };
            let (item, aborted, done) = {
                let mut s = queue.state.lock().unwrap();
                let data = s.pending.pop_front();
                (data, s.aborted, s.users == 0 && data.is_none())
            };
            queue.space.notify_one();
            // What is told of an abort, and nothing at all, run in no scope.
            let scoped = if item.is_some() { !aborted } else { done && finalize.is_some() };
            if scoped {
                resource.enter(env, cx)?;
            }
            let scope = cx.handles_len();
            let js = function.map(|root| cx.rooted(root)).transpose()?;
            let handle = if let Some(f) = js {
                (cx.push_handle(f)?.0 as usize + 1) as napi_value
            } else {
                std::ptr::null_mut()
            };
            let previous = env.enter(cx);
            if let Some(data) = item {
                if let Some(call) = call_js {
                    // SAFETY: data and context are supplied by the addon for this callback.
                    unsafe {
                        if aborted {
                            call(
                                std::ptr::null_mut(),
                                std::ptr::null_mut(),
                                context,
                                data as *mut c_void,
                            )
                        } else {
                            call(ptr, handle, context, data as *mut c_void)
                        }
                    }
                } else if !aborted && let Some(f) = js {
                    if let Err(thrown) = cx.call(f, cx.undefined(), &[]) {
                        env.throw(cx, thrown);
                    }
                }
            } else if done {
                QUEUES.write().unwrap().remove(&id);
                if let Some((root, _)) = LOCAL.with_borrow_mut(|local| local.functions.remove(&id)) {
                    cx.unroot(root);
                }
                if let Some(f) = finalize {
                    // SAFETY: last release, all queued calls consumed.
                    unsafe { f(ptr, finalize_data, context) }
                }
                if let Some(root) = function {
                    cx.unroot(root);
                }
            }
            env.leave(previous);
            cx.truncate_handles(scope);
            if item.is_none() && done {
                resource.destroy(env, cx)?;
            }
            if env.has_pending() {
                let thrown = env.fatal.borrow().is_some() || throws_uncaught(env, cx)?;
                let outcome = finish(env, cx, std::ptr::null_mut());
                if thrown {
                    return outcome;
                }
            }
            if scoped {
                leave(env, cx, false)?;
            }
            Ok(cx.undefined())
        })?;
        let root = cx.root(dispatcher)?;
        QUEUES.write().unwrap().insert(id, q.clone());
        LOCAL.with_borrow_mut(|local| local.functions.insert(id, (root, q)));
        write(result, id as *mut c_void)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_call_threadsafe_function(
    handle: *mut c_void,
    data: *mut c_void,
    mode: c_int,
) -> napi_status {
    let Some(q) = lookup(handle) else {
        return CLOSING;
    };
    let mut s = q.state.lock().unwrap();
    while s.users != 0 && q.limit != 0 && s.pending.len() >= q.limit {
        if mode == 0 {
            return FULL;
        }
        if q.owner.is_current() {
            return 21;
        }
        s = q.space.wait(s).unwrap();
    }
    if s.users == 0 {
        return CLOSING;
    }
    s.pending.push_back(data as usize);
    q.tell(handle as usize, &mut s);
    NAPI_OK
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_threadsafe_function_context(
    handle: *mut c_void,
    out: *mut *mut c_void,
) -> napi_status {
    let Some(q) = lookup(handle) else {
        return NAPI_INVALID_ARG;
    };
    if write(out, q.context as *mut c_void).is_ok() {
        NAPI_OK
    } else {
        NAPI_INVALID_ARG
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_acquire_threadsafe_function(handle: *mut c_void) -> napi_status {
    let Some(q) = lookup(handle) else {
        return CLOSING;
    };
    let mut s = q.state.lock().unwrap();
    if s.users == 0 {
        return CLOSING;
    }
    s.users += 1;
    NAPI_OK
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_release_threadsafe_function(
    handle: *mut c_void,
    mode: c_int,
) -> napi_status {
    let Some(q) = lookup(handle) else {
        return CLOSING;
    };
    let mut s = q.state.lock().unwrap();
    if s.users == 0 {
        return CLOSING;
    }
    s.users -= 1;
    if mode != 0 {
        s.aborted = true;
        s.users = 0;
    }
    q.space.notify_all();
    if s.users == 0 {
        q.tell(handle as usize, &mut s);
    }
    NAPI_OK
}
fn reference(handle: *mut c_void, value: bool) -> napi_status {
    let Some(q) = lookup(handle) else {
        return NAPI_INVALID_ARG;
    };
    q.referenced.store(value, Ordering::Relaxed);
    NAPI_OK
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_ref_threadsafe_function(
    _env: napi_env,
    handle: *mut c_void,
) -> napi_status {
    reference(handle, true)
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_unref_threadsafe_function(
    _env: napi_env,
    handle: *mut c_void,
) -> napi_status {
    reference(handle, false)
}
