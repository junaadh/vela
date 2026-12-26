//! Node-API for Vela: native addons, shared libraries written against Node-API (by hand in
//! C or C++, with node-addon-api, or with napi-rs), loaded with `dlopen` and run against
//! the VM through its host API ([vela_vm::Cx]).
//!
//! The functions are Node-API's, from its documented contract: `#[no_mangle] extern "C"`,
//! exported by the executable that links this crate (see `crates/vela/build.rs`), which
//! is where an addon's undefined `napi_*` symbols resolve.
//!
//! - A `napi_env` is an [Env], one per load of an addon, never freed (as Node keeps an
//!   addon's environment for the life of the process).
//! - A `napi_value` is a place on the VM's handle stack, plus one (`NULL` is none). Each
//!   call of a native function opens a scope there, closed when it returns.
//! - A `napi_ref` is a value with a count: rooted, or held weakly while that is 0.
//! - Only while the VM is calling the addon (its module initializer, a native function,
//!   a finalizer) is there a JavaScript context: the [Cx] of that call, which [Env]
//!   holds as a pointer for its length.

#![allow(non_camel_case_types, clippy::missing_safety_doc)] // Node-API's names; its contract.

mod life;
mod napi;
mod scope;
mod threadsafe;
pub mod uv;
mod uv_missing;
mod uv_threads;
mod work;

use std::cell::{Cell, RefCell, UnsafeCell};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use vela_vm::api::ErrorKind;
use vela_vm::{Arguments, Cx, Handle, Invocation, JsValue, Kind, Root, Throw, WeakRoot};

use life::{Finalizers, Key, OnDrop, Reference, Slab, with_native};
pub use life::*;
pub use napi::*;
pub use scope::*;
pub use threadsafe::*;
pub use work::*;

pub type napi_status = c_int;
pub type napi_env = *mut Env;
pub type napi_value = *mut c_void;
pub type napi_ref = *mut c_void;
pub type napi_handle_scope = *mut c_void;
pub type napi_escapable_handle_scope = *mut c_void;
pub type napi_callback_info = *const CallbackInfo;
pub type napi_deferred = *mut c_void;
pub type napi_async_work = *mut c_void;
pub type napi_async_context = *mut c_void;
pub type napi_callback_scope = *mut c_void;
pub type napi_callback = Option<unsafe extern "C" fn(napi_env, napi_callback_info) -> napi_value>;
pub type napi_finalize = Option<unsafe extern "C" fn(napi_env, *mut c_void, *mut c_void)>;
pub type napi_addon_register_func = Option<unsafe extern "C" fn(napi_env, napi_value) -> napi_value>;

pub const NAPI_OK: napi_status = 0;
pub const NAPI_INVALID_ARG: napi_status = 1;
pub const NAPI_OBJECT_EXPECTED: napi_status = 2;
pub const NAPI_STRING_EXPECTED: napi_status = 3;
pub const NAPI_NAME_EXPECTED: napi_status = 4;
pub const NAPI_FUNCTION_EXPECTED: napi_status = 5;
pub const NAPI_NUMBER_EXPECTED: napi_status = 6;
pub const NAPI_BOOLEAN_EXPECTED: napi_status = 7;
pub const NAPI_ARRAY_EXPECTED: napi_status = 8;
pub const NAPI_GENERIC_FAILURE: napi_status = 9;
pub const NAPI_PENDING_EXCEPTION: napi_status = 10;
pub const NAPI_CANCELLED: napi_status = 11;
pub const NAPI_ESCAPE_CALLED_TWICE: napi_status = 12;
pub const NAPI_HANDLE_SCOPE_MISMATCH: napi_status = 13;
pub const NAPI_CALLBACK_SCOPE_MISMATCH: napi_status = 14;
pub const NAPI_BIGINT_EXPECTED: napi_status = 17;
pub const NAPI_DATE_EXPECTED: napi_status = 18;
pub const NAPI_ARRAYBUFFER_EXPECTED: napi_status = 19;
pub const NAPI_DETACHABLE_ARRAYBUFFER_EXPECTED: napi_status = 20;
pub const NAPI_NO_EXTERNAL_BUFFERS_ALLOWED: napi_status = 22;
pub const NAPI_CANNOT_RUN_JS: napi_status = 23;

/// What `napi_get_last_error_info` says for each status, as Node words it.
const MESSAGES: [&std::ffi::CStr; 24] = [
    c"",
    c"Invalid argument",
    c"An object was expected",
    c"A string was expected",
    c"A string or symbol was expected",
    c"A function was expected",
    c"A number was expected",
    c"A boolean was expected",
    c"An array was expected",
    c"Unknown failure",
    c"An exception is pending",
    c"The async work item was cancelled",
    c"napi_escape_handle already called on scope",
    c"Invalid handle scope usage",
    c"Invalid callback scope usage",
    c"Thread-safe function queue is full",
    c"Thread-safe function handle is closing",
    c"A bigint was expected",
    c"A date was expected",
    c"An arraybuffer was expected",
    c"A detachable arraybuffer was expected",
    c"Main thread would deadlock",
    c"External buffers are not allowed",
    c"Cannot run JavaScript",
];

#[repr(C)]
pub struct napi_extended_error_info {
    pub error_message: *const c_char,
    pub engine_reserved: *mut c_void,
    pub engine_error_code: u32,
    pub error_code: napi_status,
}

#[repr(C)]
pub struct napi_property_descriptor {
    pub utf8name: *const c_char,
    pub name: napi_value,
    pub method: napi_callback,
    pub getter: napi_callback,
    pub setter: napi_callback,
    pub value: napi_value,
    pub attributes: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct napi_module {
    pub nm_version: c_int,
    pub nm_flags: u32,
    pub nm_filename: *const c_char,
    pub nm_register_func: napi_addon_register_func,
    pub nm_modname: *const c_char,
    pub nm_priv: *mut c_void,
    pub reserved: [*mut c_void; 4],
}

#[repr(C)]
pub struct napi_node_version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub release: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct napi_type_tag {
    pub lower: u64,
    pub upper: u64,
}

/// Property attributes (`napi_property_attributes`).
pub(crate) const WRITABLE: c_int = 1;
pub(crate) const ENUMERABLE: c_int = 1 << 1;
pub(crate) const CONFIGURABLE: c_int = 1 << 2;
pub(crate) const STATIC: c_int = 1 << 10;

/// The Node-API version Vela implements, as Node 26 reports it.
pub const NAPI_VERSION: u32 = 10;
/// The version of an addon that names none.
const DEFAULT_VERSION: i32 = 8;
/// `NAPI_VERSION_EXPERIMENTAL`.
const EXPERIMENTAL: i32 = i32::MAX;

/// Compiles and runs its argument as a classic script: the embedder's, which has the
/// compiler.
pub type Script = std::rc::Rc<dyn Fn(&mut Cx<'_>, String) -> std::result::Result<JsValue, Throw>>;

/// What Node-API uses of the Node library, which gives it as the program starts: what a
/// program then puts in the place of a built-in on `globalThis` changes nothing.
#[derive(Clone, Copy)]
pub struct Library {
    /// Gives `primordials`. A function, as making them all takes a tenth of the time a
    /// program takes to start, and few load an addon.
    primordials: Root,
    /// `Buffer.prototype`.
    pub(crate) buffer_proto: Root,
    /// Gives internal/node_api.ts, loaded when an addon first needs it.
    pub(crate) node_api: Root,
}

impl Library {
    pub fn new(cx: &mut Cx<'_>, primordials: JsValue, buffer_proto: JsValue, node_api: JsValue) -> std::result::Result<Library, Throw> {
        Ok(Library { primordials: cx.root(primordials)?, buffer_proto: cx.root(buffer_proto)?, node_api: cx.root(node_api)? })
    }
}

/// What a call of a native function gives `napi_get_cb_info`: its handles.
pub struct CallbackInfo {
    args: Arguments,
    new_target: Option<Handle>,
    data: *mut c_void,
}

/// What Node-API keeps on an object: what `napi_wrap` gave it, an external's data,
/// its type tag and the finalizers `napi_add_finalizer` added. Carried as the object's
/// host value, dropped with it.
#[derive(Default)]
pub(crate) struct Native {
    pub(crate) wrap: Option<(*mut c_void, Option<OnDrop>)>,
    pub(crate) external: Option<(*mut c_void, Option<OnDrop>)>,
    pub(crate) tag: Option<napi_type_tag>,
    pub(crate) finalizers: Vec<OnDrop>,
}

/// Why a Node-API function failed: a status, or something thrown that becomes the
/// pending exception.
pub(crate) enum Fail {
    Status(napi_status),
    Thrown(Throw),
}

impl From<Throw> for Fail {
    fn from(thrown: Throw) -> Fail {
        Fail::Thrown(thrown)
    }
}

pub(crate) type Result<T> = std::result::Result<T, Fail>;

/// An addon's environment.
pub struct Env {
    /// The JavaScript context of the call into the addon in progress: a `*mut Cx`, or
    /// null when none is.
    cx: Cell<*mut c_void>,
    pub(crate) global: Root,
    /// What it has of the Node library, if the program has that.
    pub(crate) library: Option<Library>,
    /// The [Builtin]s used so far, by their number.
    builtins: [Cell<Option<Root>>; BUILTINS.len()],
    /// The target Node version: `major * 10000 + minor * 100 + patch`.
    pub(crate) node: u32,
    pub(crate) filename: CString,
    last_error: UnsafeCell<napi_extended_error_info>,
    /// The exception a call made pending, thrown when the addon returns.
    pub(crate) pending: RefCell<Option<Root>>,
    /// An error JavaScript cannot catch (a limit reached), which ends the run when the
    /// addon returns.
    pub(crate) fatal: RefCell<Option<Throw>>,
    /// The Node-API version the addon asks for.
    pub(crate) version: i32,
    pub(crate) script: Script,
    pub(crate) references: RefCell<Slab<Reference>>,
    pub(crate) instance_data: Cell<(*mut c_void, Option<Key>)>,
    pub(crate) finalizers: RefCell<Finalizers>,
    /// The function that runs the finalizers that wait.
    pub(crate) finisher: Root,
    /// The program ended: JavaScript is not called any more.
    pub(crate) closing: Cell<bool>,
    /// The escapable scopes' slots that `napi_escape_handle` filled.
    pub(crate) escaped: RefCell<HashSet<u32>>,
    pub(crate) external_memory: Cell<i64>,
    /// The function that completes this addon's async work, once it made some.
    pub(crate) completer: Cell<Option<Root>>,
    /// The library's functions for async contexts, once something needed one.
    pub(crate) async_functions: Cell<Option<scope::Functions>>,
    pub(crate) async_contexts: RefCell<Slab<scope::Resource>>,
    /// How many callback scopes the addon has open.
    pub(crate) callback_scopes: Cell<usize>,
}

impl Env {
    /// The context of the call in progress.
    #[allow(clippy::mut_from_ref)]
    pub(crate) fn cx(&self) -> Option<&mut Cx<'static>> {
        let cx = self.cx.get();
        // SAFETY: set by `enter` to a context that outlives the addon's call, and cleared
        // when it returns; nothing else holds it meanwhile (the VM is inside the addon).
        (!cx.is_null()).then(|| unsafe { &mut *cx.cast::<Cx<'static>>() })
    }

    /// Makes `cx` the context for a call into the addon: the one before, for [Env::leave].
    pub(crate) fn enter(&self, cx: &mut Cx<'_>) -> *mut c_void {
        self.cx.replace((cx as *mut Cx<'_>).cast())
    }

    pub(crate) fn leave(&self, previous: *mut c_void) {
        self.cx.set(previous);
    }

    pub(crate) fn ptr(&self) -> napi_env {
        (self as *const Env).cast_mut()
    }

    /// Records `status` as the last error: the status.
    pub(crate) fn status(&self, status: napi_status) -> napi_status {
        // SAFETY: only the addon's thread touches it, between Node-API calls.
        let info = unsafe { &mut *self.last_error.get() };
        info.error_code = status;
        status
    }

    pub(crate) fn last_error(&self) -> *const napi_extended_error_info {
        // SAFETY: as in [Env::status].
        let info = unsafe { &mut *self.last_error.get() };
        info.error_message = if info.error_code == NAPI_OK {
            std::ptr::null()
        } else {
            MESSAGES.get(info.error_code as usize).map_or(c"Unknown failure", |message| *message).as_ptr()
        };
        self.last_error.get()
    }

    /// Makes `thrown` the pending exception (what a `catch` would see of it).
    pub(crate) fn throw(&self, cx: &mut Cx<'_>, thrown: Throw) {
        match cx.catch(thrown) {
            Ok(value) => match cx.root(value) {
                Ok(root) => {
                    if let Some(old) = self.pending.replace(Some(root)) {
                        cx.unroot(old);
                    }
                }
                Err(error) => *self.fatal.borrow_mut() = Some(error),
            },
            Err(error) => *self.fatal.borrow_mut() = Some(error),
        }
    }

    pub(crate) fn has_pending(&self) -> bool {
        self.pending.borrow().is_some() || self.fatal.borrow().is_some()
    }

    /// Takes what is pending, when something is.
    #[cold]
    fn take_thrown(&self, cx: &mut Cx<'_>) -> Throw {
        if let Some(fatal) = self.fatal.borrow_mut().take() {
            return fatal;
        }
        match self.take_pending(cx) {
            Ok(exception) => Throw::Value(exception.unwrap_or(cx.undefined())),
            Err(error) => error,
        }
    }

    /// Takes the pending exception.
    pub(crate) fn take_pending(&self, cx: &mut Cx<'_>) -> std::result::Result<Option<JsValue>, Throw> {
        let Some(root) = self.pending.take() else {
            return Ok(None);
        };
        let value = cx.rooted(root);
        cx.unroot(root);
        value.map(Some)
    }

    /// Calls the addon with `body`, in a handle scope of its own: what it returned, or the
    /// exception it left pending, handed back.
    pub(crate) fn call_into(&self, cx: &mut Cx<'_>, body: impl FnOnce(napi_env) -> napi_value) -> std::result::Result<JsValue, Throw> {
        let scope = cx.handles_len();
        let previous = self.enter(cx);
        let returned = body(self.ptr());
        self.leave(previous);
        let result = finish(self, cx, returned);
        cx.truncate_handles(scope);
        result
    }
}

/// Whether an addon keeps the loop going: libuv's handles, async work queued, a referenced
/// thread-safe function, or finalizers to run.
pub fn alive(cx: &mut Cx<'_>) -> bool {
    uv::alive() || work::alive(cx) || threadsafe::alive(cx) || life::alive(cx)
}

/// The next function the loop has to call for an addon, if there is one.
pub fn ready(cx: &mut Cx<'_>) -> Option<JsValue> {
    work::ready(cx).or_else(|| threadsafe::ready(cx))
}

/// `value` on the handle stack, as a `napi_value`.
pub(crate) fn to_napi(cx: &mut Cx<'_>, value: impl Into<JsValue>) -> Result<napi_value> {
    let handle = cx.push_handle(value)?;
    Ok((handle.0 as usize + 1) as napi_value)
}

/// The handle behind a `napi_value`.
pub(crate) fn handle_of(value: napi_value) -> Result<Handle> {
    match value as usize {
        0 => Err(Fail::Status(NAPI_INVALID_ARG)),
        index => Ok(Handle((index - 1) as u32)),
    }
}

/// The value behind a `napi_value`, for this scope.
pub(crate) fn from_napi(cx: &Cx<'_>, value: napi_value) -> Result<JsValue> {
    Ok(cx.handle_at(handle_of(value)?)?)
}

/// Writes `value` to the out parameter `out`.
pub(crate) fn write<T>(out: *mut T, value: T) -> Result<()> {
    if out.is_null() {
        return Err(Fail::Status(NAPI_INVALID_ARG));
    }
    // SAFETY: the addon passes a pointer it owns, to write a `T` through.
    unsafe { out.write(value) };
    Ok(())
}

/// Runs a Node-API function's body with the environment and its context: its status.
pub(crate) fn run(env: napi_env, body: impl FnOnce(&Env, &mut Cx<'static>) -> Result<()>) -> napi_status {
    // SAFETY: a `napi_env` is an `Env` this crate made and never frees.
    let Some(env) = (unsafe { env.as_ref() }) else {
        return NAPI_INVALID_ARG;
    };
    let Some(cx) = env.cx() else {
        return env.status(NAPI_CANNOT_RUN_JS);
    };
    match body(env, cx) {
        Ok(()) => env.status(NAPI_OK),
        Err(Fail::Status(status)) => env.status(status),
        Err(Fail::Thrown(thrown)) => {
            env.throw(cx, thrown);
            env.status(NAPI_PENDING_EXCEPTION)
        }
    }
}

/// [run] for a function that needs no JavaScript context: an addon may call it at any time
/// on its thread.
pub(crate) fn basic(env: napi_env, body: impl FnOnce(&Env) -> Result<()>) -> napi_status {
    // SAFETY: as in [run].
    let Some(env) = (unsafe { env.as_ref() }) else {
        return NAPI_INVALID_ARG;
    };
    env.status(match body(env) {
        Ok(()) => NAPI_OK,
        Err(Fail::Status(status)) => status,
        Err(Fail::Thrown(_)) => NAPI_GENERIC_FAILURE,
    })
}

/// [run] for a function that may run JavaScript: refused while an exception is pending.
pub(crate) fn run_js(env: napi_env, body: impl FnOnce(&Env, &mut Cx<'static>) -> Result<()>) -> napi_status {
    // SAFETY: as in [run].
    if let Some(env) = unsafe { env.as_ref() }
        && (env.has_pending() || env.closing.get())
    {
        let closing = !env.has_pending() && env.version >= 10;
        return env.status(if closing { NAPI_CANNOT_RUN_JS } else { NAPI_PENDING_EXCEPTION });
    }
    run(env, body)
}

macro_rules! builtins {
    ($($name:ident: $($step:ident).+;)*) => {
        /// The built-ins Node-API functions call: a number, by their name in `primordials`
        /// and their path from `globalThis`.
        #[derive(Clone, Copy)]
        pub(crate) enum Builtin {
            $($name,)*
        }

        const BUILTINS: &[(&str, &[&str])] = &[$((stringify!($name), &[$(stringify!($step)),+]),)*];
    };
}

builtins! {
    Array: Array;
    Boolean: Boolean;
    Date: Date;
    DatePrototypeValueOf: Date.prototype.valueOf;
    Error: Error;
    Number: Number;
    Object: Object;
    ObjectCreate: Object.create;
    ObjectDefineProperty: Object.defineProperty;
    ObjectFreeze: Object.freeze;
    ObjectHasOwn: Object.hasOwn;
    ObjectSeal: Object.seal;
    ObjectSetPrototypeOf: Object.setPrototypeOf;
    Promise: Promise;
    RangeError: RangeError;
    ReflectDeleteProperty: Reflect.deleteProperty;
    ReflectGet: Reflect.get;
    ReflectGetOwnPropertyDescriptor: Reflect.getOwnPropertyDescriptor;
    ReflectGetPrototypeOf: Reflect.getPrototypeOf;
    ReflectHas: Reflect.has;
    ReflectOwnKeys: Reflect.ownKeys;
    ReflectSet: Reflect.set;
    ReflectSetPrototypeOf: Reflect.setPrototypeOf;
    String: String;
    Symbol: Symbol;
    SymbolFor: Symbol.for;
    SyntaxError: SyntaxError;
    TypeError: TypeError;
}

/// `which`, on the handle stack.
pub(crate) fn builtin(env: &Env, cx: &mut Cx<'_>, which: Builtin) -> Result<Handle> {
    let known = &env.builtins[which as usize];
    let value = match known.get() {
        Some(root) => cx.rooted(root)?,
        None => {
            let (name, path) = BUILTINS[which as usize];
            let value = match env.library {
                Some(library) => {
                    let give = cx.rooted(library.primordials)?;
                    let give = cx.push_handle(give)?;
                    let primordials = call(cx, give, None, &[])?;
                    let primordials = cx.handle_at(primordials)?;
                    cx.get(primordials, name)?
                }
                None => {
                    let mut value = cx.rooted(env.global)?;
                    for step in path {
                        value = cx.get(value, step)?;
                    }
                    value
                }
            };
            known.set(Some(cx.root(value)?));
            value
        }
    };
    Ok(cx.push_handle(value)?)
}

/// Calls `function` with `this` and `args`, all on the handle stack: the result on it.
pub(crate) fn call(cx: &mut Cx<'_>, function: Handle, this: Option<Handle>, args: &[Handle]) -> Result<Handle> {
    let function = cx.handle_at(function)?;
    let this = match this {
        Some(this) => cx.handle_at(this)?,
        None => cx.undefined(),
    };
    for (index, &arg) in args.iter().enumerate() {
        cx.pass(index, cx.handle_at(arg)?)?;
    }
    let result = cx.call_passed(function, this, args.len())?;
    Ok(cx.push_handle(result)?)
}

/// Calls `which` with `args`.
pub(crate) fn call_builtin(env: &Env, cx: &mut Cx<'_>, which: Builtin, args: &[Handle]) -> Result<Handle> {
    let function = builtin(env, cx, which)?;
    call(cx, function, None, args)
}

/// `new which(...args)`.
pub(crate) fn construct_builtin(env: &Env, cx: &mut Cx<'_>, which: Builtin, args: &[Handle]) -> Result<Handle> {
    let class = builtin(env, cx, which)?;
    let class = cx.handle_at(class)?;
    for (index, &arg) in args.iter().enumerate() {
        cx.pass(index, cx.handle_at(arg)?)?;
    }
    let made = cx.construct_passed(class, args.len())?;
    Ok(cx.push_handle(made)?)
}

/// A function whose body is the addon's `cb`, called with `data`.
pub(crate) fn native_function(
    env: &Env,
    cx: &mut Cx<'_>,
    name: &str,
    cb: napi_callback,
    data: *mut c_void,
) -> Result<JsValue> {
    method(env, cx, name, cb, data, None)
}

/// [native_function] for `proto`, a class's prototype: called on anything that does not
/// inherit from it, it throws a TypeError before the addon sees the call, as V8's signature check
/// does.
pub(crate) fn method(
    env: &Env,
    cx: &mut Cx<'_>,
    name: &str,
    cb: napi_callback,
    data: *mut c_void,
    proto: Option<Handle>,
) -> Result<JsValue> {
    let cb = cb.ok_or(Fail::Status(NAPI_INVALID_ARG))?;
    let (env, data) = (env as *const Env as usize, data as usize);
    let checked = proto.is_some();
    let held = match proto {
        Some(proto) => cx.handle_at(proto)?,
        None => cx.undefined(),
    };
    let function = cx.new_function_with(name, 0, held, move |cx, call| {
        if checked && !cx.inherits(call.this, call.held)? {
            return Err(Throw::type_error("Illegal invocation"));
        }
        // SAFETY: environments are never freed; `cb` and `data` are the addon's.
        unsafe { invoke(env as *const Env, cb, data as *mut c_void, cx, call) }
    })?;
    Ok(function.value())
}

/// A call of a native function, in the scope the VM opened for its arguments: the addon's `cb` called, and what it returned, or the exception it left pending,
/// handed back.
#[inline(always)]
unsafe fn invoke(
    env: *const Env,
    cb: unsafe extern "C" fn(napi_env, napi_callback_info) -> napi_value,
    data: *mut c_void,
    cx: &mut Cx<'_>,
    call: Invocation,
) -> std::result::Result<JsValue, Throw> {
    // SAFETY: environments are never freed.
    let env = unsafe { &*env };
    let new_target = if cx.kind(call.new_target)? == Kind::Undefined {
        None
    } else {
        Some(cx.push_handle(call.new_target)?)
    };
    let info = CallbackInfo { args: call.args, new_target, data };
    let previous = env.enter(cx);
    // SAFETY: the addon's callback, with its environment and this call's information.
    let returned = unsafe { cb(env.ptr(), &info) };
    env.leave(previous);
    finish(env, cx, returned)
}

/// What a call into the addon that returned `returned` gives JavaScript.
#[inline(always)]
fn finish(env: &Env, cx: &mut Cx<'_>, returned: napi_value) -> std::result::Result<JsValue, Throw> {
    if env.has_pending() {
        return Err(env.take_thrown(cx));
    }
    if returned.is_null() {
        return Ok(cx.undefined());
    }
    match handle_of(returned) {
        Ok(handle) => cx.handle_at(handle),
        Err(_) => Ok(cx.undefined()),
    }
}

unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}

/// `RTLD_LAZY`, as Node opens addons; the same value on macOS and Linux.
const RTLD_LAZY: c_int = 1;
/// Its names are for every library loaded later.
#[cfg(target_os = "macos")]
const RTLD_GLOBAL: c_int = 8;

thread_local! {
    /// The module an addon registered with `napi_module_register` while it loaded.
    static REGISTERING: Cell<*mut napi_module> = const { Cell::new(std::ptr::null_mut()) };
    /// Each loaded library's registered module, by its handle: a library loads once, so
    /// its static constructors run once, but a run may load it again.
    static REGISTERED: RefCell<HashMap<usize, usize>> = RefCell::default();
}

/// An Error with `code`, thrown.
pub(crate) fn coded_error(cx: &mut Cx<'_>, kind: ErrorKind, message: &str, code: &str) -> Throw {
    let error = match cx.new_error(kind, message) {
        Ok(error) => error,
        Err(thrown) => return thrown,
    };
    if let Err(thrown) = cx.string(code).and_then(|code| cx.set(error, "code", code)) {
        return thrown;
    }
    Throw::Value(error.value())
}

/// An addon among the files of the application this executable is, where the system can load it: in
/// a folder of its own that only this user can write to, until this is dropped.
struct Copy {
    folder: String,
    file: String,
}

impl Copy {
    /// `None`: the system has the file at `path` itself.
    fn of(path: &str) -> std::io::Result<Option<Self>> {
        use vela_sys::embedded::{Entry, inside};
        let path = std::path::Path::new(path);
        let Some((tree, inner)) = inside(path) else { return Ok(None) };
        let Some((_, Entry::File(content))) = tree.find(inner, true) else { return Err(std::io::ErrorKind::NotFound.into()) };
        let folder = vela_sys::fs::mkdtemp(&std::env::temp_dir().join("vela-addon-").to_string_lossy())?;
        let copy = Self { file: format!("{folder}/{}", path.file_name().unwrap_or_default().to_string_lossy()), folder };
        std::fs::write(&copy.file, content)?;
        Ok(Some(copy))
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// Loads the addon at `path` (`require` of a `.node` file, through `vela:addons`):
/// its exports. `global` is `globalThis`; `node` the target Node version.
/// [Env::script] for `napi_run_script`.
pub fn load(cx: &mut Cx<'_>, path: &str, global: JsValue, node_library: Option<Library>, node: u32, script: Script) -> std::result::Result<JsValue, Throw> {
    let copy = Copy::of(path).map_err(|error| coded_error(cx, ErrorKind::Error, &format!("cannot unpack {path}: {error}"), "ERR_DLOPEN_FAILED"))?;
    let Ok(c_path) = CString::new(copy.as_ref().map_or(path, |copy| &copy.file)) else {
        return Err(coded_error(cx, ErrorKind::Error, &format!("invalid path: {path}"), "ERR_DLOPEN_FAILED"));
    };
    // SAFETY: a NUL-terminated path; what loading runs is the addon's.
    let mut library = unsafe { dlopen(c_path.as_ptr(), RTLD_LAZY) };
    // Node is linked with these, and an addon can use them without saying so. They take
    // milliseconds to load, so only one that does not load without them has them.
    #[cfg(target_os = "macos")]
    if library.is_null() {
        for framework in [
            c"/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation",
            c"/System/Library/Frameworks/Security.framework/Security",
        ] {
            // SAFETY: a library of the system's, which stays loaded.
            unsafe { dlopen(framework.as_ptr(), RTLD_LAZY | RTLD_GLOBAL) };
        }
        // SAFETY: as above.
        library = unsafe { dlopen(c_path.as_ptr(), RTLD_LAZY) };
    }
    // What is loaded is mapped: it needs its name no more.
    drop(copy);
    if library.is_null() {
        // SAFETY: `dlerror` describes the failure just now, as a C string.
        let why = unsafe {
            let message = dlerror();
            if message.is_null() {
                format!("cannot open {path}")
            } else {
                std::ffi::CStr::from_ptr(message).to_string_lossy().into_owned()
            }
        };
        return Err(coded_error(cx, ErrorKind::Error, &why, "ERR_DLOPEN_FAILED"));
    }
    let registered = REGISTERING.with(|cell| cell.replace(std::ptr::null_mut()));
    if !registered.is_null() {
        REGISTERED.with(|map| map.borrow_mut().insert(library as usize, registered as usize));
    }
    let module = REGISTERED.with(|map| map.borrow().get(&(library as usize)).copied());
    let init: napi_addon_register_func = match module {
        // SAFETY: the `napi_module` the addon registered, static in it.
        Some(module) => unsafe { (*(module as *const napi_module)).nm_register_func },
        None => {
            // SAFETY: looks up a symbol in the library just opened.
            let symbol = unsafe { dlsym(library, c"napi_register_module_v1".as_ptr()) };
            // SAFETY: `napi_register_module_v1` has this signature in every addon.
            (!symbol.is_null()).then(|| unsafe {
                std::mem::transmute::<*mut c_void, unsafe extern "C" fn(napi_env, napi_value) -> napi_value>(symbol)
            })
        }
    };
    let Some(init) = init else {
        return Err(Throw::error(format!("Module did not self-register: '{path}'.")));
    };
    // SAFETY: the symbol has this signature in every addon that has it.
    let version = unsafe {
        let symbol = dlsym(library, c"node_api_module_get_api_version_v1".as_ptr());
        if symbol.is_null() { 0 } else { std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> i32>(symbol)() }
    };
    let version = version.max(DEFAULT_VERSION);
    if version > NAPI_VERSION as i32 && version != EXPERIMENTAL {
        return Err(Throw::error(format!(
            "file://{path} requires Node-API version {version}, but this version of Node.js only supports version {NAPI_VERSION} add-ons."
        )));
    }
    let global = cx.root(global)?;
    let finisher = cx.new_function("", 0, |cx, _| life::finish_waiting(cx))?;
    let finisher = cx.root(finisher)?;
    let env: &'static Env = Box::leak(Box::new(Env {
        cx: Cell::new(std::ptr::null_mut()),
        global,
        node,
        filename: CString::new(format!("file://{path}")).unwrap_or_default(),
        last_error: UnsafeCell::new(napi_extended_error_info {
            error_message: std::ptr::null(),
            engine_reserved: std::ptr::null_mut(),
            engine_error_code: 0,
            error_code: NAPI_OK,
        }),
        pending: RefCell::new(None),
        fatal: RefCell::new(None),
        version,
        script,
        references: RefCell::default(),
        instance_data: Cell::new((std::ptr::null_mut(), None)),
        finalizers: RefCell::default(),
        escaped: RefCell::default(),
        external_memory: Cell::new(0),
        completer: Cell::new(None),
        async_functions: Cell::new(None),
        async_contexts: RefCell::default(),
        callback_scopes: Cell::new(0),
        library: node_library,
        builtins: [const { Cell::new(None) }; BUILTINS.len()],
        finisher,
        closing: Cell::new(false),
    }));
    life::opened(env);
    uv::renew(cx)?;
    let scope = cx.handles_len();
    let exports = cx.new_object()?;
    let exports = cx.push_handle(exports)?;
    let previous = env.enter(cx);
    // SAFETY: the addon's initializer, with its new environment and exports object.
    let returned = unsafe { init(env.ptr(), (exports.0 as usize + 1) as napi_value) };
    env.leave(previous);
    let result = if returned.is_null() {
        finish(env, cx, std::ptr::null_mut()).and_then(|_| cx.handle_at(exports))
    } else {
        finish(env, cx, returned)
    };
    cx.truncate_handles(scope);
    result
}

