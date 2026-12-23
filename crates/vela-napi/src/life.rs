//! How long things live: references, the finalizers of objects that die, instance data and
//! what runs when the program ends.
//!
//! A finalizer never runs inside the collector. As in Node it runs in the loop's next check
//! phase, ahead of the immediates, and one that throws is an uncaught exception. What is
//! left when the program ends by itself runs then, newest first, after the cleanup hooks;
//! JavaScript is not called any more. After `process.exit`, or an exception nothing
//! caught, none of it runs.
use crate::*;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::{self, Thread};

/// Values by index, whose places are used again.
pub(crate) struct Slab<T> {
    items: Vec<Option<T>>,
    free: Vec<u32>,
}

impl<T> Default for Slab<T> {
    fn default() -> Self {
        Slab { items: Vec::new(), free: Vec::new() }
    }
}

impl<T> Slab<T> {
    pub(crate) fn insert(&mut self, item: T) -> u32 {
        if let Some(at) = self.free.pop() {
            self.items[at as usize] = Some(item);
            return at;
        }
        self.items.push(Some(item));
        self.items.len() as u32 - 1
    }

    pub(crate) fn get_mut(&mut self, at: u32) -> Option<&mut T> {
        self.items.get_mut(at as usize)?.as_mut()
    }

    pub(crate) fn remove(&mut self, at: u32) -> Option<T> {
        let item = self.items.get_mut(at as usize)?.take();
        if item.is_some() {
            self.free.push(at);
        }
        item
    }
}

// Finalizers.

/// What to call when something dies: `cb(env, data, hint)`.
struct Finalizer {
    /// Which it is of all its environment made: a later one may get its place.
    number: u64,
    cb: unsafe extern "C" fn(napi_env, *mut c_void, *mut c_void),
    data: *mut c_void,
    hint: *mut c_void,
    /// It lets go of memory that a buffer is on: the first to run as the program ends.
    outside: bool,
}

/// Names a [Finalizer] of an environment, which may have run or been removed since.
#[derive(Clone, Copy)]
pub(crate) struct Key {
    at: u32,
    number: u64,
}

/// The finalizers of an environment that have not run.
#[derive(Default)]
pub(crate) struct Finalizers {
    made: u64,
    waiting: Slab<Finalizer>,
}

/// A finalizer that runs once what holds it is dropped (its object collected).
pub(crate) struct OnDrop {
    env: *const Env,
    key: Key,
}

impl Drop for OnDrop {
    fn drop(&mut self) {
        // The queue is gone when the thread ends, and nothing would run it.
        let _ = QUEUE.try_with(|queue| queue.borrow_mut().push_back((self.env, self.key)));
    }
}

/// What an `ArrayBuffer` on memory of an addon keeps of it.
pub(crate) struct Outside(#[expect(dead_code, reason = "dropped")] Option<OnDrop>);

// SAFETY: it is in a heap, which stays on its thread, so it is dropped there.
unsafe impl Send for Outside {}
// SAFETY: it has nothing to call.
unsafe impl Sync for Outside {}

/// `node_api_noenv_finalize`: it may run at any time, on any thread.
type NoEnvFinalize = Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>;

/// What a `SharedArrayBuffer` on memory of an addon keeps of it: its number in [SHARED].
pub(crate) struct OutsideShared(u64);

struct SharedMemory {
    env: *const Env,
    cb: unsafe extern "C" fn(*mut c_void, *mut c_void),
    data: *mut c_void,
    hint: *mut c_void,
}

impl SharedMemory {
    fn let_go(self) {
        // SAFETY: the addon's finalizer, with the data and hint it gave.
        unsafe { (self.cb)(self.data, self.hint) };
    }
}

impl Drop for OutsideShared {
    fn drop(&mut self) {
        // As above, the table may be gone.
        let memory = SHARED.try_with(|shared| shared.borrow_mut().left.remove(&self.0));
        if let Ok(Some(memory)) = memory {
            memory.let_go();
        }
    }
}

/// The memory of addons that `SharedArrayBuffer`s are on, by number.
#[derive(Default)]
struct Shared {
    made: u64,
    left: BTreeMap<u64, SharedMemory>,
}

/// What runs as the program ends: Node's cleanup queue.
enum Cleanup {
    Hook {
        env: *const Env,
        fun: unsafe extern "C" fn(*mut c_void),
        arg: *mut c_void,
    },
    Async(*mut AsyncHook),
    /// The finalizers an environment still has.
    Env(*const Env),
}

/// A `napi_async_cleanup_hook_handle`: a hook that says when it is done, by removing itself.
pub struct AsyncHook {
    env: *const Env,
    fun: unsafe extern "C" fn(napi_async_cleanup_hook_handle, *mut c_void),
    arg: *mut c_void,
    /// Once it runs: what waits for it.
    running: Option<Arc<Unfinished>>,
}

pub type napi_async_cleanup_hook_handle = *mut AsyncHook;

/// The asynchronous hooks that run, which may end on any thread.
struct Unfinished {
    count: AtomicUsize,
    waiting: Thread,
}

impl Cleanup {
    fn env(&self) -> &'static Env {
        let env = match *self {
            Cleanup::Hook { env, .. } | Cleanup::Env(env) => env,
            // SAFETY: a handle lives until it is removed, which takes it out of the queue.
            Cleanup::Async(hook) => unsafe { (*hook).env },
        };
        // SAFETY: environments are never freed.
        unsafe { &*env }
    }
}

thread_local! {
    /// Finalizers to run in the next check phase.
    static QUEUE: RefCell<VecDeque<(*const Env, Key)>> = RefCell::default();
    static CLEANUP: RefCell<Vec<Cleanup>> = RefCell::default();
    static SHARED: RefCell<Shared> = RefCell::default();
}

impl Env {
    /// Whether it was made in the run `cx` is of: one of an earlier run has no loop.
    pub(crate) fn is_current(&self, cx: &Cx<'_>) -> bool {
        cx.rooted(self.global).is_ok()
    }

    fn add_finalizer(&self, cb: napi_finalize, data: *mut c_void, hint: *mut c_void, outside: bool) -> Option<Key> {
        let cb = cb?;
        let mut finalizers = self.finalizers.borrow_mut();
        finalizers.made += 1;
        let number = finalizers.made;
        let at = finalizers.waiting.insert(Finalizer { number, cb, data, hint, outside });
        Some(Key { at, number })
    }

    fn take_finalizer(&self, key: Key) -> Option<Finalizer> {
        let waiting = &mut self.finalizers.borrow_mut().waiting;
        if waiting.get_mut(key.at)?.number != key.number {
            return None;
        }
        waiting.remove(key.at)
    }

    /// [Env::add_finalizer], to run when what is given is dropped.
    pub(crate) fn on_drop(&self, cb: napi_finalize, data: *mut c_void, hint: *mut c_void) -> Option<OnDrop> {
        self.add_finalizer(cb, data, hint, false).map(|key| OnDrop { env: self, key })
    }

    /// The owner of memory that a buffer is on: `cb` runs once nothing uses it.
    pub(crate) fn outside(&self, cb: napi_finalize, data: *mut c_void, hint: *mut c_void) -> Arc<Outside> {
        let key = self.add_finalizer(cb, data, hint, true);
        Arc::new(Outside(key.map(|key| OnDrop { env: self, key })))
    }

    /// [Env::outside] for memory that is shared: `cb` runs at once when nothing uses it.
    pub(crate) fn outside_shared(&self, cb: NoEnvFinalize, data: *mut c_void, hint: *mut c_void) -> Arc<OutsideShared> {
        SHARED.with_borrow_mut(|shared| {
            shared.made += 1;
            if let Some(cb) = cb {
                shared.left.insert(shared.made, SharedMemory { env: self, cb, data, hint });
            }
            Arc::new(OutsideShared(shared.made))
        })
    }

    /// Calls the finalizer `key` names, if it is still to run: what it threw.
    fn finalize(&self, cx: &mut Cx<'_>, key: Key) -> std::result::Result<(), Throw> {
        let Some(Finalizer { cb, data, hint, .. }) = self.take_finalizer(key) else {
            return Ok(());
        };
        self.call_into(cx, |env| {
            // SAFETY: the addon's finalizer, with the data and hint it gave.
            unsafe { cb(env, data, hint) };
            std::ptr::null_mut()
        })
        .map(drop)
    }

    /// Runs all that are left, newest first, as the environment ends; or only those of
    /// memory that buffers are on.
    fn finalize_all(&self, cx: &mut Cx<'_>, outside: bool) {
        loop {
            let mut left: Vec<Key> = (0..)
                .zip(&self.finalizers.borrow().waiting.items)
                .filter_map(|(at, item)| {
                    let finalizer = item.as_ref().filter(|finalizer| finalizer.outside || !outside)?;
                    Some(Key { at, number: finalizer.number })
                })
                .collect();
            if left.is_empty() {
                return;
            }
            left.sort_unstable_by_key(|key| std::cmp::Reverse(key.number));
            for key in left {
                // Nobody is left to hear of an exception.
                let _ = self.finalize(cx, key);
            }
        }
    }
}

/// Whether finalizers wait for the check phase: they keep the loop going until then.
pub(crate) fn alive(cx: &Cx<'_>) -> bool {
    QUEUE.with_borrow_mut(|queue| {
        // SAFETY: environments are never freed.
        while let Some(&(env, _)) = queue.front()
            && !unsafe { &*env }.is_current(cx)
        {
            queue.pop_front();
        }
        !queue.is_empty()
    })
}

/// The function that runs the finalizers that wait, for the loop to call in its check
/// phase until there is none. It stops at one that throws.
pub fn finalizing(cx: &mut Cx<'_>) -> Option<JsValue> {
    if !alive(cx) {
        return None;
    }
    let (env, _) = QUEUE.with_borrow(|queue| queue.front().copied())?;
    // SAFETY: environments are never freed.
    cx.rooted(unsafe { &*env }.finisher).ok()
}

/// What [Env::finisher] does.
pub(crate) fn finish_waiting(cx: &mut Cx<'_>) -> std::result::Result<JsValue, Throw> {
    // In the order they were made: a collection finds what died in any order.
    QUEUE.with_borrow_mut(|queue| queue.make_contiguous().sort_by_key(|(_, key)| key.number));
    while let Some((env, key)) = QUEUE.with_borrow_mut(VecDeque::pop_front) {
        // SAFETY: environments are never freed.
        let env = unsafe { &*env };
        if env.is_current(cx) {
            env.finalize(cx, key)?;
        }
    }
    Ok(cx.undefined())
}

/// `env` was made: it ends with the program.
pub(crate) fn opened(env: &'static Env) {
    CLEANUP.with_borrow_mut(|cleanup| cleanup.push(Cleanup::Env(env)));
}

/// The environments of this run.
pub(crate) fn environments(cx: &Cx<'_>) -> Vec<&'static Env> {
    CLEANUP.with_borrow(|cleanup| {
        let envs = cleanup.iter().filter(|item| matches!(item, Cleanup::Env(_)));
        envs.map(Cleanup::env).filter(|env| env.is_current(cx)).collect()
    })
}

/// The program ended by itself: runs the cleanup hooks and the finalizers that are left.
pub fn close(cx: &mut Cx<'_>) {
    CLEANUP.with_borrow_mut(|cleanup| {
        cleanup.retain(|item| item.env().is_current(cx));
        for item in cleanup {
            item.env().closing.set(true);
        }
    });
    let envs = CLEANUP.with_borrow(|cleanup| {
        let envs = cleanup.iter().rev().filter(|item| matches!(item, Cleanup::Env(_)));
        envs.map(Cleanup::env).collect::<Vec<_>>()
    });
    for env in envs {
        env.finalize_all(cx, true);
    }
    let unfinished = Arc::new(Unfinished { count: AtomicUsize::new(0), waiting: thread::current() });
    while let Some(next) = CLEANUP.with_borrow_mut(Vec::pop) {
        let env = next.env();
        match next {
            Cleanup::Hook { fun, arg, .. } => {
                let _ = env.call_into(cx, |_| {
                    // SAFETY: the addon's hook, with the argument it gave.
                    unsafe { fun(arg) };
                    std::ptr::null_mut()
                });
            }
            Cleanup::Async(hook) => {
                unfinished.count.fetch_add(1, Ordering::Relaxed);
                // SAFETY: as in [Cleanup::env]; the hook may remove itself, so it is not
                // touched after the call.
                let (fun, arg) = unsafe {
                    (*hook).running = Some(unfinished.clone());
                    ((*hook).fun, (*hook).arg)
                };
                let _ = env.call_into(cx, |_| {
                    // SAFETY: the addon's hook, with its handle and the argument it gave.
                    unsafe { fun(hook, arg) };
                    std::ptr::null_mut()
                });
            }
            Cleanup::Env(_) => env.finalize_all(cx, false),
        }
    }
    // As in Node, one that never ends keeps the process.
    while unfinished.count.load(Ordering::Acquire) > 0 {
        thread::park();
    }
    // What the heap takes with it.
    let left = SHARED.with_borrow_mut(|shared| {
        // SAFETY: environments are never freed.
        shared.left.extract_if(.., |_, memory| unsafe { &*memory.env }.is_current(cx)).collect::<Vec<_>>()
    });
    for (_, memory) in left {
        memory.let_go();
    }
}

/// A finalizer for the next check phase.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn node_api_post_finalizer(env: napi_env, finalize_cb: napi_finalize, finalize_data: *mut c_void, finalize_hint: *mut c_void) -> napi_status {
    basic(env, |env| {
        // Dropped at once, which queues it.
        env.on_drop(finalize_cb, finalize_data, finalize_hint).map(drop).ok_or(Fail::Status(NAPI_INVALID_ARG))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_add_env_cleanup_hook(env: napi_env, fun: Option<unsafe extern "C" fn(*mut c_void)>, arg: *mut c_void) -> napi_status {
    basic(env, |env| {
        let fun = fun.ok_or(Fail::Status(NAPI_INVALID_ARG))?;
        CLEANUP.with_borrow_mut(|cleanup| cleanup.push(Cleanup::Hook { env, fun, arg }));
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_remove_env_cleanup_hook(env: napi_env, fun: Option<unsafe extern "C" fn(*mut c_void)>, arg: *mut c_void) -> napi_status {
    basic(env, |_| {
        let fun = fun.ok_or(Fail::Status(NAPI_INVALID_ARG))?;
        CLEANUP.with_borrow_mut(|cleanup| {
            cleanup.retain(|item| !matches!(item, Cleanup::Hook { fun: hook, arg: its, .. } if std::ptr::fn_addr_eq(*hook, fun) && *its == arg));
        });
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_add_async_cleanup_hook(
    env: napi_env,
    hook: Option<unsafe extern "C" fn(napi_async_cleanup_hook_handle, *mut c_void)>,
    arg: *mut c_void,
    remove_handle: *mut napi_async_cleanup_hook_handle,
) -> napi_status {
    basic(env, |env| {
        let fun = hook.ok_or(Fail::Status(NAPI_INVALID_ARG))?;
        let hook = Box::into_raw(Box::new(AsyncHook { env, fun, arg, running: None }));
        CLEANUP.with_borrow_mut(|cleanup| cleanup.push(Cleanup::Async(hook)));
        if remove_handle.is_null() { Ok(()) } else { write(remove_handle, hook) }
    })
}

/// Before the hook runs: takes it back. After: it is done.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_remove_async_cleanup_hook(remove_handle: napi_async_cleanup_hook_handle) -> napi_status {
    if remove_handle.is_null() {
        return NAPI_INVALID_ARG;
    }
    // SAFETY: the addon removes a handle once, which ends it.
    let hook = unsafe { Box::from_raw(remove_handle) };
    match hook.running {
        Some(unfinished) => {
            unfinished.count.fetch_sub(1, Ordering::Release);
            unfinished.waiting.unpark();
        }
        None => CLEANUP.with_borrow_mut(|cleanup| {
            cleanup.retain(|item| !matches!(item, Cleanup::Async(hook) if std::ptr::eq(*hook, remove_handle)));
        }),
    }
    NAPI_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_set_instance_data(env: napi_env, data: *mut c_void, finalize_cb: napi_finalize, finalize_hint: *mut c_void) -> napi_status {
    basic(env, |env| {
        let finalizer = env.add_finalizer(finalize_cb, data, finalize_hint, false);
        // What it replaces is not finalized.
        if let (_, Some(old)) = env.instance_data.replace((data, finalizer)) {
            env.take_finalizer(old);
        }
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_instance_data(env: napi_env, data: *mut *mut c_void) -> napi_status {
    basic(env, |env| write(data, env.instance_data.get().0))
}

// References.

/// What a reference holds its value by.
#[derive(Clone, Copy)]
enum Held {
    Strong(Root),
    Weak(WeakRoot),
    /// It died, or cannot be held weakly.
    Gone,
}

/// A reference: strong while its count is not 0.
pub(crate) struct Reference {
    held: Held,
    count: u32,
    /// The finalizer of the `napi_wrap` or `napi_add_finalizer` that gave it: deleting the
    /// reference takes it back.
    finalizer: Option<Key>,
}

/// Holds `value` weakly, if it is of a kind that dies.
fn weakly(cx: &mut Cx<'_>, value: JsValue) -> Result<Held> {
    Ok(match cx.kind(value)? {
        Kind::Object | Kind::Array | Kind::Function | Kind::Symbol => Held::Weak(cx.weak_root(value)?),
        _ => Held::Gone,
    })
}

fn new_reference(env: &Env, cx: &mut Cx<'_>, value: JsValue, count: u32, finalizer: Option<Key>) -> Result<napi_ref> {
    let held = if count > 0 { Held::Strong(cx.root(value)?) } else { weakly(cx, value)? };
    let at = env.references.borrow_mut().insert(Reference { held, count, finalizer });
    Ok((at as usize + 1) as napi_ref)
}

/// Runs `f` on the reference `reference` names.
fn with_reference<T>(env: &Env, reference: napi_ref, f: impl FnOnce(&mut Reference) -> Result<T>) -> Result<T> {
    let at = (reference as usize).checked_sub(1).ok_or(Fail::Status(NAPI_INVALID_ARG))?;
    let mut references = env.references.borrow_mut();
    f(references.get_mut(at as u32).ok_or(Fail::Status(NAPI_INVALID_ARG))?)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_reference(env: napi_env, value: napi_value, initial_refcount: u32, result: *mut napi_ref) -> napi_status {
    run(env, |env, cx| {
        let value = from_napi(cx, value)?;
        // Before version 10, only what can be held weakly.
        if env.version < 10 && !matches!(cx.kind(value)?, Kind::Object | Kind::Array | Kind::Function | Kind::Symbol) {
            return Err(Fail::Status(NAPI_INVALID_ARG));
        }
        write(result, new_reference(env, cx, value, initial_refcount, None)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_delete_reference(env: napi_env, reference: napi_ref) -> napi_status {
    run(env, |env, cx| {
        let at = (reference as usize).checked_sub(1).ok_or(Fail::Status(NAPI_INVALID_ARG))?;
        let removed = env.references.borrow_mut().remove(at as u32).ok_or(Fail::Status(NAPI_INVALID_ARG))?;
        match removed.held {
            Held::Strong(root) => cx.unroot(root),
            Held::Weak(root) => cx.weak_unroot(root),
            Held::Gone => {}
        }
        if let Some(finalizer) = removed.finalizer {
            env.take_finalizer(finalizer);
        }
        Ok(())
    })
}

/// Writes a reference's count, when it is asked for.
fn write_count(result: *mut u32, count: u32) -> Result<()> {
    if result.is_null() { Ok(()) } else { write(result, count) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_reference_ref(env: napi_env, reference: napi_ref, result: *mut u32) -> napi_status {
    run(env, |env, cx| {
        let count = with_reference(env, reference, |reference| {
            match reference.held {
                Held::Strong(_) => {}
                Held::Weak(root) => {
                    let Some(value) = cx.weak_rooted(root) else { return Ok(0) };
                    reference.held = Held::Strong(cx.root(value)?);
                    cx.weak_unroot(root);
                }
                Held::Gone => return Ok(0),
            }
            reference.count += 1;
            Ok(reference.count)
        })?;
        write_count(result, count)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_reference_unref(env: napi_env, reference: napi_ref, result: *mut u32) -> napi_status {
    run(env, |env, cx| {
        let count = with_reference(env, reference, |reference| {
            let Held::Strong(root) = reference.held else {
                return Err(Fail::Status(NAPI_GENERIC_FAILURE));
            };
            reference.count -= 1;
            if reference.count == 0 {
                let value = cx.rooted(root)?;
                reference.held = weakly(cx, value)?;
                cx.unroot(root);
            }
            Ok(reference.count)
        })?;
        write_count(result, count)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_reference_value(env: napi_env, reference: napi_ref, result: *mut napi_value) -> napi_status {
    run(env, |env, cx| {
        let value = match with_reference(env, reference, |reference| Ok(reference.held))? {
            Held::Strong(root) => Some(cx.rooted(root)?),
            Held::Weak(root) => cx.weak_rooted(root),
            Held::Gone => None,
        };
        let value = value.map_or(Ok(std::ptr::null_mut()), |value| to_napi(cx, value))?;
        write(result, value)
    })
}

// What an addon keeps on an object.

/// The object behind `value`, for data to be kept on.
fn holder(cx: &Cx<'_>, value: napi_value) -> Result<JsValue> {
    let value = from_napi(cx, value)?;
    match cx.kind(value)? {
        Kind::Object | Kind::Array | Kind::Function => Ok(value),
        _ => Err(Fail::Status(NAPI_INVALID_ARG)),
    }
}

/// Runs `f` on what Node-API keeps on `object` (nothing yet: an empty record).
pub(crate) fn with_native<T>(cx: &mut Cx<'_>, object: JsValue, f: impl FnOnce(&mut Native) -> T) -> Result<T> {
    match cx.take_hosted::<Native>(object) {
        Ok(mut native) => {
            let result = f(&mut native);
            cx.put_hosted(object, native);
            Ok(result)
        }
        Err(vela_vm::Unhosted::InUse) => Err(Fail::Status(NAPI_GENERIC_FAILURE)),
        Err(vela_vm::Unhosted::Missing) => {
            let mut native = Native::default();
            let result = f(&mut native);
            if native.wrap.is_some() || native.external.is_some() || native.tag.is_some() || !native.finalizers.is_empty() {
                cx.attach(object, native).map_err(|_| Fail::Status(NAPI_INVALID_ARG))?;
            }
            Ok(result)
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_wrap(
    env: napi_env,
    js_object: napi_value,
    native_object: *mut c_void,
    finalize_cb: napi_finalize,
    finalize_hint: *mut c_void,
    result: *mut napi_ref,
) -> napi_status {
    run_js(env, |env, cx| {
        let object = holder(cx, js_object)?;
        if with_native(cx, object, |native| native.wrap.is_some())? || (finalize_cb.is_none() && !result.is_null()) {
            return Err(Fail::Status(NAPI_INVALID_ARG));
        }
        let finalizer = env.on_drop(finalize_cb, native_object, finalize_hint);
        let key = finalizer.as_ref().map(|finalizer| finalizer.key);
        with_native(cx, object, |native| native.wrap = Some((native_object, finalizer)))?;
        if result.is_null() { Ok(()) } else { write(result, new_reference(env, cx, object, 0, key)?) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_unwrap(env: napi_env, js_object: napi_value, result: *mut *mut c_void) -> napi_status {
    run_js(env, |_, cx| {
        let object = holder(cx, js_object)?;
        let data = with_native(cx, object, |native| native.wrap.as_ref().map(|(data, _)| *data))?;
        write(result, data.ok_or(Fail::Status(NAPI_INVALID_ARG))?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_remove_wrap(env: napi_env, js_object: napi_value, result: *mut *mut c_void) -> napi_status {
    run_js(env, |env, cx| {
        let object = holder(cx, js_object)?;
        let (data, finalizer) = with_native(cx, object, |native| native.wrap.take())?.ok_or(Fail::Status(NAPI_INVALID_ARG))?;
        if let Some(finalizer) = finalizer {
            env.take_finalizer(finalizer.key);
        }
        if result.is_null() { Ok(()) } else { write(result, data) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_add_finalizer(
    env: napi_env,
    js_object: napi_value,
    finalize_data: *mut c_void,
    finalize_cb: napi_finalize,
    finalize_hint: *mut c_void,
    result: *mut napi_ref,
) -> napi_status {
    run(env, |env, cx| {
        let object = holder(cx, js_object)?;
        let finalizer = env.on_drop(finalize_cb, finalize_data, finalize_hint).ok_or(Fail::Status(NAPI_INVALID_ARG))?;
        let key = finalizer.key;
        with_native(cx, object, |native| native.finalizers.push(finalizer))?;
        if result.is_null() { Ok(()) } else { write(result, new_reference(env, cx, object, 0, Some(key))?) }
    })
}
