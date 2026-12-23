//! `napi_async_work`: an addon's `execute` on a pool thread, its `complete` on the event
//! loop, as Node runs them on libuv's.
//!
//! A `napi_async_work` is an id in the table of the thread that made it. The pool's
//! threads see only the addon's function and data and tell the loop the id, so deleting a
//! work that runs frees nothing they use.
use crate::scope::{Resource, leave};
use crate::*;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread::{self, Thread};
use vela_host::Pool;

type Execute = unsafe extern "C" fn(napi_env, *mut c_void);
type Complete = unsafe extern "C" fn(napi_env, napi_status, *mut c_void);

/// Where a work is: [Ticket] holds one of these while it is with the pool.
pub(crate) const WAITING: u8 = 0;
pub(crate) const RUNNING: u8 = 1;
pub(crate) const CANCELLED: u8 = 2;

/// The pool's, of the size libuv's has: addons see it, for work that has begun cannot be
/// cancelled.
pub(crate) static POOL: LazyLock<Pool> = LazyLock::new(|| {
    let size = std::env::var("UV_THREADPOOL_SIZE").map_or(4, |size| size.trim().parse().unwrap_or(1));
    Pool::new(size.clamp(1, 1024))
});

/// What the pool's threads tell a loop: the ids of the works that ended.
struct Ended {
    loop_thread: Thread,
    ids: Mutex<VecDeque<usize>>,
}

impl Ended {
    fn push(&self, id: usize) {
        self.ids.lock().unwrap().push_back(id);
        self.loop_thread.unpark();
    }
}

struct Work {
    env: *const Env,
    execute: Execute,
    complete: Option<Complete>,
    data: *mut c_void,
    resource: Resource,
    /// While it is queued: how far it is.
    ticket: Option<Arc<AtomicU8>>,
}

/// The works of one loop's thread.
struct Works {
    made: HashMap<usize, Work>,
    next: usize,
    /// Queued and not completed. Each keeps its environment's loop running.
    queued: usize,
    ended: Arc<Ended>,
}

thread_local! {
    static WORKS: RefCell<Works> = RefCell::new(Works {
        made: HashMap::new(),
        next: 1,
        queued: 0,
        ended: Arc::new(Ended { loop_thread: thread::current(), ids: Mutex::default() }),
    });
}

/// Whether work keeps the loop going.
pub(crate) fn alive(cx: &Cx<'_>) -> bool {
    WORKS.with_borrow(|works| {
        // SAFETY: environments are never freed.
        works.queued > 0 && works.made.values().any(|work| work.ticket.is_some() && unsafe { &*work.env }.is_current(cx))
    })
}

/// The function that completes the next work that ended, if one did.
pub(crate) fn ready(cx: &Cx<'_>) -> Option<JsValue> {
    WORKS.with_borrow_mut(|works| {
        // Works without a `complete`, and those of an earlier run, just end.
        while works.queued > 0 {
            let id = works.ended.ids.lock().unwrap().front().copied()?;
            if let Some(work) = works.made.get(&id)
                && work.complete.is_some()
                // SAFETY: environments are never freed.
                && let Some(completer) = unsafe { &*work.env }.completer.get()
                && let Ok(completer) = cx.rooted(completer)
            {
                return Some(completer);
            }
            works.end();
        }
        None
    })
}

impl Works {
    /// Takes the work that ended first out of the queue: it, if it was not deleted, and
    /// whether it was cancelled.
    fn end(&mut self) -> Option<(&Work, bool)> {
        let id = self.ended.ids.lock().unwrap().pop_front()?;
        self.queued -= 1;
        let work = self.made.get_mut(&id)?;
        let ticket = work.ticket.take()?;
        Some((work, ticket.load(Ordering::Acquire) == CANCELLED))
    }
}

/// Calls the `complete` of the work that ended first, one of `env`'s.
fn complete_next(env: &Env, cx: &mut Cx<'_>) -> std::result::Result<JsValue, Throw> {
    let Some((complete, data, resource, cancelled)) = WORKS.with_borrow_mut(|works| {
        let (work, cancelled) = works.end()?;
        Some((work.complete?, work.data, work.resource, cancelled))
    }) else {
        return Ok(cx.undefined());
    };
    let status = if cancelled { NAPI_CANCELLED } else { NAPI_OK };
    resource.enter(env, cx)?;
    // It may delete the work or queue it again.
    env.call_into(cx, |env| {
        // SAFETY: the addon's function, with the data it gave, on the thread of its loop.
        unsafe { complete(env, status, data) };
        std::ptr::null_mut()
    })?;
    leave(env, cx, false)?;
    Ok(cx.undefined())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_async_work(
    env: napi_env,
    async_resource: napi_value,
    async_resource_name: napi_value,
    execute: Option<Execute>,
    complete: Option<Complete>,
    data: *mut c_void,
    result: *mut napi_async_work,
) -> napi_status {
    run(env, |env, cx| {
        let (Some(execute), false) = (execute, async_resource_name.is_null() || result.is_null()) else {
            return Err(Fail::Status(NAPI_INVALID_ARG));
        };
        if env.completer.get().is_none() {
            let ptr = env.ptr() as usize;
            let completer = cx.new_function("", 0, move |cx, _| {
                // SAFETY: environments are never freed.
                complete_next(unsafe { &*(ptr as *const Env) }, cx)
            })?;
            env.completer.set(Some(cx.root(completer)?));
        }
        let resource = Resource::new(env, cx, async_resource, async_resource_name)?;
        let id = WORKS.with_borrow_mut(|works| {
            let id = works.next;
            works.next += 1;
            works.made.insert(id, Work { env, execute, complete, data, resource, ticket: None });
            id
        });
        write(result, id as napi_async_work)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_delete_async_work(env: napi_env, work: napi_async_work) -> napi_status {
    run(env, |env, cx| match WORKS.with_borrow_mut(|works| works.made.remove(&(work as usize))) {
        Some(work) => Ok(work.resource.destroy(env, cx)?),
        None => Err(Fail::Status(NAPI_INVALID_ARG)),
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_queue_async_work(env: napi_env, work: napi_async_work) -> napi_status {
    run(env, |env, _| {
        WORKS.with_borrow_mut(|works| {
            let id = work as usize;
            let Some(work) = works.made.get_mut(&id) else {
                return Err(Fail::Status(NAPI_INVALID_ARG));
            };
            if work.ticket.is_some() {
                return Err(Fail::Status(NAPI_GENERIC_FAILURE));
            }
            let ticket = Arc::new(AtomicU8::new(WAITING));
            work.ticket = Some(ticket.clone());
            works.queued += 1;
            let (execute, ended) = (work.execute, works.ended.clone());
            // As numbers, which may go to another thread.
            let (env, data) = (env.ptr() as usize, work.data as usize);
            POOL.submit([Box::new(move || {
                if ticket.compare_exchange(WAITING, RUNNING, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                    // SAFETY: Node-API lets `execute` run on any thread with what the addon
                    // gave; it may not call JavaScript there, and environments are never freed.
                    unsafe { execute(env as napi_env, data as *mut c_void) };
                    ended.push(id);
                }
            }) as vela_host::Work]);
            Ok(())
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_cancel_async_work(env: napi_env, work: napi_async_work) -> napi_status {
    run(env, |_, _| {
        WORKS.with_borrow_mut(|works| {
            let id = work as usize;
            let Some(work) = works.made.get(&id) else {
                return Err(Fail::Status(NAPI_INVALID_ARG));
            };
            let Some(ticket) = &work.ticket else {
                return Err(Fail::Status(NAPI_GENERIC_FAILURE));
            };
            match ticket.compare_exchange(WAITING, CANCELLED, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => works.ended.push(id),
                // Cancelled already, which is a success as libuv has it.
                Err(CANCELLED) => {}
                Err(_) => return Err(Fail::Status(NAPI_GENERIC_FAILURE)),
            }
            Ok(())
        })
    })
}
