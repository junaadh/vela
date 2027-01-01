//! The host's view of JavaScript values: handles into the heap, read and written through
//! a [Cx], instead of copies.
//!
//! A handle ([JsValue], and the typed [Object], [Array], [Function] and [JsString]) is a
//! value plus the *epoch* it was made in. The epoch moves on whenever JavaScript runs and
//! whenever a host call returns, so a handle is good for the host call (or the
//! [crate::Vm::cx] scope) that made it; a stale one is refused with an error rather than
//! read. To keep a value longer, root it ([Cx::root]): the slot keeps it alive until it
//! is unrooted, and [Cx::rooted] gives a fresh handle in a later scope.
//!
//! Reads run no JavaScript: a getter met on the way is an error, as is a proxy would be.

pub use crate::heap::buffers::ElementKind;
pub use crate::heap::hosted::{FastGet, FastGetter, Unhosted};
use crate::heap::buffers::Moves;
use crate::heap::{self, Heap};
use std::any::{Any, TypeId};
use std::sync::atomic::{AtomicU32, Ordering};
use crate::value::{Units, V, Val, Wide, units};
use vela_sys::shared::{SharedBytes, Ticket};
use crate::{Fault, Host, Limits, Program, RunError, Vm};

/// A JavaScript value, for the scope that made it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JsValue {
    pub(crate) val: Val,
    pub(crate) epoch: u32,
}

macro_rules! handle {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct $name(pub(crate) JsValue);

        impl $name {
            pub fn value(self) -> JsValue {
                self.0
            }
        }

        impl From<$name> for JsValue {
            fn from(handle: $name) -> JsValue {
                handle.0
            }
        }
    };
}

handle!(
    /// An object (not an array or a function).
    Object
);
handle!(
    /// An array.
    Array
);
handle!(
    /// A function: callable with [Cx::call] inside a host call, or `Run::call` between runs.
    Function
);
handle!(
    /// A string, read without copying with [Cx::units].
    JsString
);
handle!(
    /// An `ArrayBuffer`, its bytes read and written in place with [Cx::bytes] and
    /// [Cx::bytes_mut].
    ArrayBuffer
);

/// What a typed array holds, as Rust sees it: `f32` for a `Float32Array`, `u8` for a
/// `Uint8Array`. (`Uint8ClampedArray` and `Float16Array` have no element type here:
/// their bytes are [Cx::bytes] of their buffer.)
pub trait Element: bytemuck::Pod + sealed::Sealed {
    const KIND: ElementKind;
}

mod sealed {
    pub trait Sealed {}
}

macro_rules! elements {
    ($($t:ty => $kind:ident),*) => {$(
        impl sealed::Sealed for $t {}
        impl Element for $t {
            const KIND: ElementKind = ElementKind::$kind;
        }
    )*};
}

elements!(i8 => Int8, u8 => Uint8, i16 => Int16, u16 => Uint16, i32 => Int32, u32 => Uint32, f32 => Float32, f64 => Float64, i64 => BigInt64, u64 => BigUint64);

/// A typed array of `T`s (`TypedArray<f32>` is a `Float32Array`), its elements read and
/// written in place with [Cx::slice] and [Cx::slice_mut].
#[derive(Debug, PartialEq)]
pub struct TypedArray<T> {
    value: JsValue,
    element: std::marker::PhantomData<T>,
}

impl<T> Clone for TypedArray<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for TypedArray<T> {}

impl<T> TypedArray<T> {
    fn new(value: JsValue) -> TypedArray<T> {
        TypedArray {
            value,
            element: std::marker::PhantomData,
        }
    }

    pub fn value(self) -> JsValue {
        self.value
    }
}

impl<T> From<TypedArray<T>> for JsValue {
    fn from(handle: TypedArray<T>) -> JsValue {
        handle.value
    }
}

/// What `typeof` would say, with arrays apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Undefined,
    Null,
    Boolean,
    Number,
    String,
    Symbol,
    BigInt,
    Object,
    Array,
    Function,
}

impl Kind {
    /// As TypeScript names the type.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Undefined => "undefined",
            Kind::Null => "null",
            Kind::Boolean => "boolean",
            Kind::Number => "number",
            Kind::String => "string",
            Kind::Symbol => "symbol",
            Kind::BigInt => "bigint",
            Kind::Object => "object",
            Kind::Array => "array",
            Kind::Function => "function",
        }
    }
}

/// The class of an `Error` the host throws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    Error,
    TypeError,
    RangeError,
    ReferenceError,
    SyntaxError,
}

impl ErrorKind {
    pub(crate) fn heap(self) -> heap::ErrorKind {
        match self {
            ErrorKind::Error => heap::ErrorKind::Error,
            ErrorKind::TypeError => heap::ErrorKind::TypeError,
            ErrorKind::RangeError => heap::ErrorKind::RangeError,
            ErrorKind::ReferenceError => heap::ErrorKind::ReferenceError,
            ErrorKind::SyntaxError => heap::ErrorKind::SyntaxError,
        }
    }
}

/// What a host function throws into JavaScript, or why a [Cx] operation failed.
#[derive(Debug)]
pub enum Throw {
    /// A new `Error` of this class and message.
    Error { kind: ErrorKind, message: String },
    /// This value, as `throw value` would.
    Value(JsValue),
    /// A failure of the VM itself (a limit, say), which JavaScript may not catch.
    Vm(RunError),
}

impl Throw {
    pub fn error(message: impl Into<String>) -> Throw {
        Throw::Error {
            kind: ErrorKind::Error,
            message: message.into(),
        }
    }

    pub fn type_error(message: impl Into<String>) -> Throw {
        Throw::Error {
            kind: ErrorKind::TypeError,
            message: message.into(),
        }
    }

    pub fn range_error(message: impl Into<String>) -> Throw {
        Throw::Error {
            kind: ErrorKind::RangeError,
            message: message.into(),
        }
    }
}

impl From<RunError> for Throw {
    fn from(error: RunError) -> Throw {
        Throw::Vm(error)
    }
}

impl std::fmt::Display for Throw {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Throw::Error { kind, message } => write!(f, "{}: {message}", kind.heap().name()),
            Throw::Value(_) => f.write_str("a thrown value"),
            Throw::Vm(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for Throw {}

/// The host's access to the heap: a host call's, or [Vm::cx]'s between runs.
pub struct Cx<'a> {
    pub(crate) vm: &'a mut Vm,
    pub(crate) program: &'a Program,
    /// Inside a host call: what lets it call JavaScript ([Cx::call]).
    pub(crate) inside: Option<Inside<'a>>,
}

/// A host call in progress: its host, the run's limits, and where its caller's frame
/// ends, above which JavaScript it calls runs.
#[derive(Clone, Copy)]
pub(crate) struct Inside<'a> {
    pub(crate) host: &'a dyn Host,
    pub(crate) limits: Limits,
    pub(crate) top: usize,
}

/// What a typed array, or with no kind a `DataView`, shows of its buffer: `length` elements
/// (of a `DataView`, bytes) from byte `offset`.
#[derive(Clone, Copy)]
pub struct ViewInfo {
    pub kind: Option<ElementKind>,
    pub buffer: ArrayBuffer,
    pub offset: usize,
    pub length: usize,
}

/// A call of a function whose body is native code ([Cx::new_function]): the function,
/// its receiver, `new.target` (`undefined` for a plain call), what it was made to keep
/// ([Cx::new_function_with]) and its arguments.
pub struct Invocation {
    pub callee: JsValue,
    pub this: JsValue,
    pub new_target: JsValue,
    pub held: JsValue,
    pub args: Arguments,
}

/// The arguments of an [Invocation], on the handle stack until the body returns.
#[derive(Clone, Copy, Debug)]
pub struct Arguments {
    /// Where the receiver is; the arguments follow it.
    pub(crate) this: u32,
    pub(crate) len: u32,
}

impl Arguments {
    pub fn len(self) -> usize {
        self.len as usize
    }

    pub fn is_empty(self) -> bool {
        self.len == 0
    }

    /// The receiver.
    pub fn this(self) -> Handle {
        Handle(self.this)
    }

    /// Argument `index`, if the call has that many.
    pub fn get(self, index: usize) -> Option<Handle> {
        (index < self.len()).then(|| Handle(self.this + 1 + index as u32))
    }
}

/// The body of a function made with [Cx::new_function], which goes when the function does.
pub type NativeFn = std::rc::Rc<dyn Fn(&mut Cx<'_>, Invocation) -> Result<JsValue, Throw>>;

/// A place on the handle stack ([Cx::push_handle]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handle(pub u32);

/// The error for a typed array or buffer made before the prelude defined their classes.
fn no_prelude() -> Throw {
    Throw::type_error("typed arrays need the prelude: import them from a module that loads it")
}

/// Names up to this many UTF-16 units are converted on the stack.
const SHORT: usize = 64;

impl<'a> Cx<'a> {
    /// What the heap holds, and the most it may keep.
    pub fn heap_statistics(&self) -> (crate::HeapStatistics, usize) {
        let limit = self.inside.map_or(usize::MAX, |inside| inside.limits.heap_bytes);
        (self.vm.heap.statistics(), limit)
    }

    /// In how many milliseconds the next timer is due (less than 0 when it is late), and how many
    /// the event loop waits for.
    pub fn next_timer(&mut self) -> Option<(i64, u32)> {
        let (due, now) = (self.vm.next_timer()?, crate::Instant::now());
        let left = due.duration_since(now).as_millis() as i64;
        Some((if due < now { -(now.duration_since(due).as_millis() as i64) } else { left }, self.vm.heap.timers_refed()))
    }

    /// How many promises of host calls the event loop waits for.
    pub fn host_calls_alive(&self) -> usize {
        (self.vm.pending_host_promises() as i64 - i64::from(self.vm.unref_host_ops())).max(0) as usize
    }

    /// The exports whose promises are not settled, as [Host::call_async] was given them.
    pub fn host_calls(&self) -> Vec<u32> {
        self.vm.heap.host_calls().collect()
    }

    /// The program's stack, innermost first, where the host was called: `limit` frames at most.
    pub fn frames(&mut self, limit: usize) -> Vec<crate::StackFrame> {
        self.vm.stack_frames(self.program, Some(self.vm.fault_pc), limit)
    }

    /// Runs `f`, which calls JavaScript that the host may interrupt ([Host::interrupted])
    /// without ending the run: then what was running is dropped, and the caller can go on.
    /// With `own_jobs`, `f` has a microtask queue of its own.
    pub fn isolated<R>(&mut self, own_jobs: bool, f: impl FnOnce(&mut Self) -> Result<R, Throw>) -> Result<R, Throw> {
        let floor = self.vm.heap.tasks.running.len();
        self.vm.heap.promises.enter(own_jobs);
        let result = f(self);
        let stopped = matches!(&result, Err(Throw::Vm(error)) if matches!(error.inner(), RunError::Interrupted));
        if stopped {
            self.vm.abandon_tasks(floor);
        }
        self.vm.heap.promises.leave(stopped);
        result
    }

    /// Does `f` in a `vm` context, `realm` its `Scope` (`undefined`: the main realm): the
    /// top level of code it loads runs there, and so do the functions that code makes.
    pub fn in_realm<R>(&mut self, realm: impl Into<JsValue>, f: impl FnOnce(&mut Self) -> R) -> Result<R, Throw> {
        let realm = self.val(realm)?;
        let saved = (self.vm.current_realm, self.vm.run_realm);
        (self.vm.current_realm, self.vm.run_realm) = (realm, realm);
        let result = f(self);
        (self.vm.current_realm, self.vm.run_realm) = saved;
        Ok(result)
    }

    /// The program can ask for a collection and see what it frees: calls no longer leave
    /// behind what earlier ones held.
    pub fn expose_collection(&mut self) {
        self.program.clear_variables();
        self.vm.heap.targets.clear();
    }

    /// Collect at the safe point immediately after returning from the host.
    pub fn request_collection(&mut self) {
        self.vm.heap.request_collection();
    }

    /// Collects as [Cx::request_collection] does, and makes a snapshot of the heap then, which
    /// [Cx::heap_snapshot] gives. `numbers`: with the numbers that objects hold.
    pub fn request_heap_snapshot(&mut self, numbers: bool) {
        self.vm.heap.ask_dump(self.program.pool(), numbers);
    }

    /// The snapshot that was asked for, as the text of a `.heapsnapshot` file of V8's.
    pub fn heap_snapshot(&mut self) -> Option<Vec<u8>> {
        self.vm.heap.take_dump(self.program.pool())
    }

    /// Has a heap that is full make a snapshot, which `write` gets, and go on, `count` times.
    pub fn snapshot_near_heap_limit(&mut self, count: u32, write: fn(Vec<u8>)) {
        self.vm.heap.dump_near_limit(count, write);
    }

    /// Has the heap note each collection, for [Cx::take_collections], or no longer.
    pub fn track_collections(&mut self, on: bool) {
        let tracked = &mut self.vm.heap.tracked;
        *tracked = on.then(|| tracked.take().unwrap_or_default());
    }

    /// The collections noted since the last call.
    pub fn take_collections(&mut self) -> Vec<heap::Collection> {
        self.vm.heap.tracked.as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// The host took `bytes` of memory for what an object carries ([Cx::attach]): enough of
    /// them make a collection due.
    pub fn count_outside(&mut self, bytes: usize) {
        self.vm.heap.count_outside(bytes);
    }

    fn heap(&mut self) -> &mut Heap {
        &mut self.vm.heap
    }

    /// A pending host call on an `unref`'d handle (`delta` -1) or the call settling
    /// (`delta` 1). The event loop ignores that many host promises when deciding to exit.
    pub fn adjust_unref_host(&mut self, delta: i32) {
        self.vm.adjust_unref_host(delta);
    }

    fn handle(&self, val: Val) -> JsValue {
        JsValue {
            val,
            epoch: self.vm.epoch,
        }
    }

    /// The value behind `value`, if it is from this scope.
    pub(crate) fn val(&self, value: impl Into<JsValue>) -> Result<Val, Throw> {
        let value = value.into();
        if value.epoch != self.vm.epoch {
            return Err(Throw::Vm(RunError::Fault(Fault::HandleScope)));
        }
        Ok(value.val)
    }

    /// Calls `function` with `this` and `args`, running JavaScript now; only inside a
    /// host call (between runs, `Run::call` does it). What it returns, or what it throws
    /// as [Throw::Value], which a host function returns to throw it on. JavaScript running
    /// spends every handle made before: keep what is needed after on the handle stack
    /// ([Cx::push_handle]) or rooted ([Cx::root]).
    pub fn call(&mut self, function: impl Into<JsValue>, this: impl Into<JsValue>, args: &[JsValue]) -> Result<JsValue, Throw> {
        self.inside()?;
        for (index, &arg) in args.iter().enumerate() {
            self.pass(index, arg)?;
        }
        self.call_passed(function, this, args.len())
    }

    /// Puts argument `index` of the call that [Cx::call_passed] or [Cx::construct_passed]
    /// makes next in place: every one of them, in order, and nothing else in between.
    #[inline]
    pub fn pass(&mut self, index: usize, value: impl Into<JsValue>) -> Result<(), Throw> {
        let value = self.val(value)?;
        // One place is left for the class of [Cx::construct_passed].
        let at = self.inside()?.top + 1 + index;
        self.vm.reserve(at + 1);
        self.vm.regs[at] = value;
        Ok(())
    }

    /// [Cx::call] with the `argc` arguments [Cx::pass] put in place.
    pub fn call_passed(&mut self, function: impl Into<JsValue>, this: impl Into<JsValue>, argc: usize) -> Result<JsValue, Throw> {
        let (callee, this) = (self.val(function)?, self.val(this)?);
        let inside = self.inside()?;
        let outcome = self.vm.call_nested(self.program, inside.host, inside.limits, inside.top + 1, callee, this, argc)?;
        self.outcome(outcome)
    }

    /// `new class(...)` with the `argc` arguments [Cx::pass] put in place, as [Cx::call].
    pub fn construct_passed(&mut self, class: impl Into<JsValue>, argc: usize) -> Result<JsValue, Throw> {
        let class = self.val(class)?;
        let inside = self.inside()?;
        self.vm.reserve(inside.top + 1);
        self.vm.regs[inside.top] = class;
        let outcome = self.vm.construct_nested(self.program, inside.host, inside.limits, inside.top, argc)?;
        self.outcome(outcome)
    }

    #[inline(always)]
    fn inside(&self) -> Result<Inside<'a>, Throw> {
        match self.inside {
            Some(inside) => Ok(inside),
            None => Err(Throw::Vm(RunError::Fault(Fault::CallOutsideHost))),
        }
    }

    fn outcome(&self, outcome: Result<Val, Val>) -> Result<JsValue, Throw> {
        match outcome {
            Ok(value) => Ok(self.handle(value)),
            Err(value) => Err(Throw::Value(self.handle(value))),
        }
    }

    /// A new function whose body is `body`, native code: callable, constructible (`new`
    /// gives it a new object as `this`, and its result unless that is not an object), with
    /// `name` and `length` as given and `[native code]` as its source.
    pub fn new_function(
        &mut self,
        name: &str,
        length: u32,
        body: impl Fn(&mut Cx<'_>, Invocation) -> Result<JsValue, Throw> + 'static,
    ) -> Result<Function, Throw> {
        let nothing = self.undefined();
        self.native_function(crate::NATIVE, name, length, nothing, std::rc::Rc::new(body), None)
    }

    /// [Cx::new_function] that keeps `held`, for its body to find in [Invocation::held]. A
    /// body that kept a [Root] would keep the value for the whole run.
    pub fn new_function_with(
        &mut self,
        name: &str,
        length: u32,
        held: JsValue,
        body: impl Fn(&mut Cx<'_>, Invocation) -> Result<JsValue, Throw> + 'static,
    ) -> Result<Function, Throw> {
        self.native_function(crate::NATIVE, name, length, held, std::rc::Rc::new(body), None)
    }

    /// [Cx::new_function], but `new` refuses it, as it does a method: it has no `prototype`.
    pub fn new_method(
        &mut self,
        name: &str,
        length: u32,
        body: impl Fn(&mut Cx<'_>, Invocation) -> Result<JsValue, Throw> + 'static,
    ) -> Result<Function, Throw> {
        let nothing = self.undefined();
        self.native_function(crate::NATIVE_METHOD, name, length, nothing, std::rc::Rc::new(body), None)
    }

    /// [Cx::new_method], with code that is tried before `body`.
    pub fn new_quick_method(
        &mut self,
        name: &str,
        length: u32,
        quick: Option<crate::Quick>,
        body: impl Fn(&mut Cx<'_>, Invocation) -> Result<JsValue, Throw> + 'static,
    ) -> Result<Function, Throw> {
        let nothing = self.undefined();
        self.native_function(crate::NATIVE_METHOD, name, length, nothing, std::rc::Rc::new(body), quick)
    }

    fn native_function(
        &mut self,
        template: &str,
        name: &str,
        length: u32,
        held: JsValue,
        body: crate::NativeFn,
        quick: Option<crate::Quick>,
    ) -> Result<Function, Throw> {
        let held = self.val(held)?;
        let pool = self.program.pool();
        let func = self
            .vm
            .main_program_ref(self.program)
            .names
            .get(template)
            .ok_or(Throw::Vm(RunError::Fault(Fault::NativeWithoutFunction)))?;
        let heap = &mut self.vm.heap;
        let entry = crate::heap::direct::Entry { direct: crate::heap::direct::Direct::Body, leaf: None };
        heap.make_direct(func, entry);
        let carrier = heap.new_object(0)?;
        heap.attach_body(carrier, body, quick);
        let cells = [carrier, held].map(|value| {
            let V::Cell(cell) = heap.new_cell().unpack() else {
                unreachable!("new_cell makes a cell")
            };
            if let Some(slot) = heap.cell_mut(cell) {
                *slot = value;
            }
            cell
        });
        let function = heap.new_closure(func, &cells)?;
        heap.function_object(pool, function)?;
        let length_atom = crate::value::LENGTH;
        heap.define(pool, function, length_atom, Val::num(f64::from(length)), crate::shape::CONFIGURABLE)?;
        let name = heap.alloc_utf8(name)?;
        let key = heap.alloc_utf8("name")?;
        let name_atom = heap.key(pool, key)?;
        heap.define(pool, function, name_atom, name, crate::shape::CONFIGURABLE)?;
        Ok(Function(self.handle(function)))
    }

    /// `object[key]` as JavaScript reads it: `key` a string, number or symbol (anything
    /// else converted as a property key is, without calling `toString`), and a getter met
    /// on the way called (running JavaScript, so only inside a host call).
    pub fn get_value(&mut self, object: impl Into<JsValue>, key: impl Into<JsValue>) -> Result<JsValue, Throw> {
        let target = self.val(object)?;
        let key = self.val(key)?;
        let pool = self.program.pool();
        let atom = self.vm.heap.key(pool, key)?;
        match self.vm.heap.get(pool, target, atom) {
            Ok(val) => Ok(self.handle(if val == Val::HOLE { Val::UNDEFINED } else { val })),
            Err(RunError::Fault(Fault::AccessorCall)) => {
                self.call_pending()
            }
            Err(error) => Err(Throw::Vm(error)),
        }
    }

    /// `object[key] = value` as JavaScript writes it, a setter met on the way called.
    pub fn set_value(
        &mut self,
        object: impl Into<JsValue>,
        key: impl Into<JsValue>,
        value: impl Into<JsValue>,
    ) -> Result<(), Throw> {
        let target = self.val(object)?;
        let key = self.val(key)?;
        let value = self.val(value)?;
        let pool = self.program.pool();
        let atom = self.vm.heap.key(pool, key)?;
        match self.vm.heap.set(pool, target, atom, value) {
            Ok(_) => Ok(()),
            Err(RunError::Fault(Fault::AccessorCall)) => {
                self.call_pending().map(|_| ())
            }
            Err(error) => Err(Throw::Vm(error)),
        }
    }

    /// `key in object`, for a `key` as [Cx::get_value] takes it and any object or primitive.
    pub fn has_value(&mut self, object: impl Into<JsValue>, key: impl Into<JsValue>) -> Result<bool, Throw> {
        let target = self.val(object)?;
        let key = self.val(key)?;
        let pool = self.program.pool();
        let atom = self.vm.heap.key(pool, key)?;
        match self.vm.heap.has(pool, target, atom) {
            Ok(has) => Ok(has),
            // A proxy's `has` trap.
            Err(RunError::Fault(Fault::AccessorCall)) => {
                let has = self.call_pending()?;
                Ok(self.as_bool(has)?.unwrap_or(false))
            }
            Err(error) => Err(Throw::Vm(error)),
        }
    }

    /// The receiver of a native call, also once the handles made before are spent.
    pub fn receiver(&self, args: Arguments) -> Result<JsValue, Throw> {
        self.handle_at(Handle(args.this))
    }

    /// Argument `index` of a call: `undefined` when it has fewer.
    pub fn argument(&self, args: Arguments, index: usize) -> Result<JsValue, Throw> {
        args.get(index).map_or(Ok(self.undefined()), |handle| self.handle_at(handle))
    }

    /// Calls the getter, setter or `Symbol.hasInstance` the heap's last answer needs.
    fn call_pending(&mut self) -> Result<JsValue, Throw> {
        let pending = self.vm.heap.pending.take().ok_or(Throw::Vm(RunError::Fault(Fault::AccessorCall)))?;
        let (function, this) = (self.handle(pending.function), self.handle(pending.this));
        let args: Vec<JsValue> = pending.args().iter().map(|&value| self.handle(value)).collect();
        self.call(function, this, &args)
    }

    /// `value instanceof class`: `class[Symbol.hasInstance]` called when it has its own.
    pub fn instance_of(&mut self, value: impl Into<JsValue>, class: impl Into<JsValue>) -> Result<bool, Throw> {
        let value = self.val(value)?;
        let class = self.val(class)?;
        let pool = self.program.pool();
        match self.vm.heap.instance_of(pool, value, class) {
            Ok(result) => Ok(result),
            Err(RunError::Fault(Fault::AccessorCall)) => {
                let result = self.call_pending()?;
                Ok(self.as_bool(result)?.unwrap_or(false))
            }
            Err(error) => Err(Throw::Vm(error)),
        }
    }

    /// Whether `proto` is on `value`'s prototype chain; false for anything but objects.
    pub fn inherits(&self, value: impl Into<JsValue>, proto: impl Into<JsValue>) -> Result<bool, Throw> {
        Ok(self.vm.heap.on_chain(self.val(value)?, self.val(proto)?))
    }

    /// `a === b`.
    pub fn strict_equals(&self, a: impl Into<JsValue>, b: impl Into<JsValue>) -> Result<bool, Throw> {
        let (a, b) = (self.val(a)?, self.val(b)?);
        Ok(crate::value::strict_eq(self.program.pool(), &self.vm.heap, a, b))
    }

    /// What a `catch` would see of `thrown`: the value thrown, or the Error object for an
    /// error the host or the VM raised. Errors JavaScript cannot catch (limits, a broken
    /// program) stay errors.
    pub fn catch(&mut self, thrown: Throw) -> Result<JsValue, Throw> {
        match thrown {
            Throw::Value(value) => {
                self.val(value)?;
                Ok(value)
            }
            Throw::Error { kind, message } => Ok(self.new_error(kind, &message)?.value()),
            Throw::Vm(error) => match crate::catchable(&error) {
                Some(kind) => {
                    let message = match &error {
                        RunError::Thrown { message, .. } => message.clone(),
                        error => error.to_string(),
                    };
                    let value = self.vm.heap.error_value(self.program.pool(), kind, &message)?;
                    Ok(self.handle(value))
                }
                None => Err(Throw::Vm(error)),
            },
        }
    }

    /// Puts `value` at `handle` on the handle stack: an escapable scope's slot.
    pub fn set_handle(&mut self, handle: Handle, value: impl Into<JsValue>) -> Result<(), Throw> {
        let val = self.val(value)?;
        match self.vm.heap.handles.get_mut(handle.0 as usize) {
            Some(slot) => {
                *slot = val;
                Ok(())
            }
            None => Err(Throw::Vm(RunError::Fault(Fault::HandleOutside))),
        }
    }

    /// Whether [Cx::call] can run JavaScript here: inside a host call.
    pub fn can_call(&self) -> bool {
        self.inside.is_some()
    }

    /// Keeps `value` alive, and reachable through [Cx::handle_at] after JavaScript runs,
    /// until the stack is cut below it ([Cx::truncate_handles]): handle scopes, as
    /// Node-API's are.
    pub fn push_handle(&mut self, value: impl Into<JsValue>) -> Result<Handle, Throw> {
        let val = self.val(value)?;
        let handles = &mut self.vm.heap.handles;
        let index = u32::try_from(handles.len()).map_err(|_| Throw::range_error("too many handles"))?;
        handles.push(val);
        Ok(Handle(index))
    }

    /// The value at `handle`, as a handle for this scope.
    pub fn handle_at(&self, handle: Handle) -> Result<JsValue, Throw> {
        match self.vm.heap.handles.get(handle.0 as usize) {
            Some(&val) => Ok(self.handle(val)),
            None => match self.vm.heap.lapsed_handle(handle.0 as usize) {
                Some(val) => Ok(self.handle(val)),
                None => Err(Throw::Vm(RunError::Fault(Fault::HandleOutside))),
            },
        }
    }

    /// How many values the handle stack holds: where a scope that begins now starts.
    pub fn handles_len(&self) -> usize {
        self.vm.heap.handles.len()
    }

    /// Ends the scopes above `len`: their values may be collected.
    pub fn truncate_handles(&mut self, len: usize) {
        self.vm.heap.handles.truncate(len);
    }

    /// [Cx::truncate_handles] for a scope an addon closes itself: [Cx::handle_at] still finds
    /// its values until the next one closes or a collection.
    pub fn close_handles(&mut self, len: usize) {
        self.vm.heap.close_handles(len);
    }

    pub fn undefined(&self) -> JsValue {
        self.handle(Val::UNDEFINED)
    }

    pub fn null(&self) -> JsValue {
        self.handle(Val::NULL)
    }

    pub fn boolean(&self, value: bool) -> JsValue {
        self.handle(Val::bool(value))
    }

    pub fn number(&self, value: f64) -> JsValue {
        self.handle(Val::num_canonical(value))
    }

    pub fn string(&mut self, value: &str) -> Result<JsString, Throw> {
        let val = if value.is_ascii() {
            self.heap().alloc_bytes(value.as_bytes())?
        } else if value.len() <= SHORT {
            let mut buffer = [0u16; SHORT];
            let len = encode(value, &mut buffer);
            self.heap().alloc_str(&buffer[..len])?
        } else {
            self.heap().alloc_utf8(value)?
        };
        Ok(JsString(self.handle(val)))
    }

    pub fn string_from_units(&mut self, units: &[u16]) -> Result<JsString, Throw> {
        let val = self.heap().alloc_str(units)?;
        Ok(JsString(self.handle(val)))
    }

    /// The code units of `string` from `start` to `end`: a view of it when it is long.
    pub fn substring(&mut self, string: JsString, start: usize, end: usize) -> Result<JsString, Throw> {
        let V::Str(s) = self.val(string)?.unpack() else {
            unreachable!("a JsString holds a string")
        };
        let end = end.min(units(self.program.pool(), &self.vm.heap, s).len());
        let val = self.vm.heap.substring(self.program.pool(), s, start, end)?;
        Ok(JsString(self.handle(val)))
    }

    /// The string of `bytes`, each a code unit.
    pub fn string_from_latin1(&mut self, bytes: &[u8]) -> Result<JsString, Throw> {
        let val = self.heap().alloc_bytes(bytes)?;
        Ok(JsString(self.handle(val)))
    }

    pub fn new_object(&mut self) -> Result<Object, Throw> {
        let val = self.heap().new_object(0)?;
        Ok(Object(self.handle(val)))
    }

    pub fn new_array(&mut self) -> Result<Array, Throw> {
        let val = self.heap().new_array(std::iter::empty())?;
        Ok(Array(self.handle(val)))
    }

    /// A new `Error` (or `TypeError`, ...) of `message`.
    pub fn new_error(&mut self, kind: ErrorKind, message: &str) -> Result<Object, Throw> {
        let pool = self.program.pool();
        let val = self.vm.heap.error_value(pool, kind.heap(), message)?;
        // Between runs nothing is on the stack.
        if self.inside.is_some() {
            let frames = self.vm.capture_frames(self.program, Some(self.vm.fault_pc), Val::UNDEFINED)?;
            if frames != Val::UNDEFINED {
                self.vm.heap.set_frame_ids(pool, val, frames)?;
            }
        }
        Ok(Object(self.handle(val)))
    }

    /// Gives `object` a Rust value to carry: a host object. JavaScript cannot see or reach
    /// the value; the host takes it out with [Cx::take_hosted] for the length of a call.
    /// It is dropped when the object is collected, or when the next run starts.
    pub fn attach<T: Any>(&mut self, object: impl Into<JsValue>, value: T) -> Result<(), Throw> {
        let object = self.val(object)?;
        self.vm.heap.function_object(self.program.pool(), object)?;
        if self.vm.heap.attach(object, Box::new(value)) {
            Ok(())
        } else {
            Err(Throw::type_error("Illegal invocation"))
        }
    }

    /// Attaches a fast Rust getter to a JS getter function; on `FastGet::Miss` the JS body runs.
    pub fn attach_getter(&mut self, object: impl Into<JsValue>, getter: FastGetter) -> Result<(), Throw> {
        let object = self.val(object)?;
        self.vm.heap.function_object(self.program.pool(), object)?;
        if self.vm.heap.attach_getter(object, getter) {
            Ok(())
        } else {
            Err(Throw::type_error("Illegal invocation"))
        }
    }

    /// A new object carrying `value`, an instance of the class recorded for `T` with
    /// [Cx::set_class] (its constructor is not called).
    pub fn new_hosted<T: Any>(&mut self, value: T) -> Result<Object, Throw> {
        let Some(object) = self.vm.heap.new_class_instance(TypeId::of::<T>())? else {
            return Err(Throw::type_error(format!(
                "no class is registered for {}",
                std::any::type_name::<T>()
            )));
        };
        self.vm.heap.attach(object, Box::new(value));
        Ok(Object(self.handle(object)))
    }

    /// Takes the `T` that `value` carries out of it, until [Cx::put_hosted] puts it back:
    /// meanwhile another take of it fails with [Unhosted::InUse].
    pub fn take_hosted<T: Any>(&mut self, value: impl Into<JsValue>) -> Result<Box<T>, Unhosted> {
        let value = self.val(value).map_err(|_| Unhosted::Missing)?;
        self.vm.heap.take_hosted(value)
    }

    /// Puts back what [Cx::take_hosted] took from `value`.
    pub fn put_hosted<T: Any>(&mut self, value: impl Into<JsValue>, hosted: Box<T>) {
        if let Ok(value) = self.val(value) {
            self.vm.heap.put_back(value, hosted);
        }
    }

    /// The `T` that `value` carries, in place; none also while a call has taken it out.
    pub fn hosted<T: Any>(&self, value: impl Into<JsValue>) -> Option<&T> {
        self.vm.heap.hosted(self.val(value).ok()?)
    }

    /// Has `object`, a host object, keep `value` alive as a property would, but where JavaScript
    /// cannot see it. It keeps one value, the last given.
    pub fn keep(&mut self, object: impl Into<JsValue>, value: impl Into<JsValue>) -> Result<(), Throw> {
        let (object, value) = (self.val(object)?, self.val(value)?);
        if self.vm.heap.keep_beside(object, value) { Ok(()) } else { Err(Throw::type_error("Illegal invocation")) }
    }

    /// The value that `object` keeps ([Cx::keep]), or `undefined`.
    pub fn kept(&self, object: impl Into<JsValue>) -> Result<JsValue, Throw> {
        Ok(self.handle(self.vm.heap.kept(self.val(object)?).unwrap_or(Val::UNDEFINED)))
    }

    /// Whether `value` is an object carrying a `T`.
    pub fn hosts<T: Any>(&self, value: impl Into<JsValue>) -> bool {
        self.val(value).is_ok_and(|value| self.vm.heap.hosts::<T>(value))
    }

    /// The `TypeId` of the host value `value` carries, if any.
    pub fn host_type(&self, value: impl Into<JsValue>) -> Option<TypeId> {
        self.vm.heap.host_type(self.val(value).ok()?)
    }

    /// Records `proto` as the prototype of new objects carrying a `T` ([Cx::new_hosted]),
    /// for the rest of the run.
    pub fn set_class<T: Any>(&mut self, proto: impl Into<JsValue>) -> Result<(), Throw> {
        let proto = self.val(proto)?;
        if !matches!(proto.unpack(), V::Object(_)) {
            return Err(Throw::type_error("a class prototype must be an object"));
        }
        self.vm.heap.set_class(TypeId::of::<T>(), proto, false);
        Ok(())
    }

    /// For generated host classes whose instances have private methods or
    /// live field accessors. The template never carries a Rust value.
    #[doc(hidden)]
    pub fn set_class_template<T: Any>(&mut self, template: Object) -> Result<(), Throw> {
        let object = self.val(template)?;
        if !matches!(object.unpack(), V::Object(_)) {
            return Err(Throw::type_error("expected a class instance"));
        }
        self.vm.heap.set_class(TypeId::of::<T>(), object, true);
        Ok(())
    }

    pub fn kind(&self, value: impl Into<JsValue>) -> Result<Kind, Throw> {
        let value = self.val(value)?;
        Ok(match value.unpack() {
            V::Undefined | V::Uninit | V::Cell(_) => Kind::Undefined,
            V::Null => Kind::Null,
            V::Bool(_) => Kind::Boolean,
            V::Num(_) => Kind::Number,
            V::Str(_) => Kind::String,
            V::Symbol(_) => Kind::Symbol,
            V::BigInt(_) => Kind::BigInt,
            V::Object(_) if self.vm.heap.constructor(value).is_some() => Kind::Function,
            V::Object(_) => Kind::Object,
            V::Array(_) => Kind::Array,
            V::Fn(_) | V::Closure(_) => Kind::Function,
        })
    }

    /// The description of symbol `value` (`Symbol("a")` is `Some("a")`); `None` for a
    /// symbol without one or for what is not a symbol.
    pub fn symbol_description(&mut self, value: JsValue) -> Result<Option<String>, Throw> {
        let val = self.val(value)?;
        if !matches!(val.unpack(), V::Symbol(_)) {
            return Ok(None);
        }
        let description = self.vm.heap.symbol_description(val);
        if !matches!(description.unpack(), V::Str(_)) {
            return Ok(None);
        }
        let handle = self.handle(description);
        self.to_rust_string(JsString(handle)).map(Some)
    }

    pub fn as_number(&self, value: JsValue) -> Result<Option<f64>, Throw> {
        Ok(self.val(value)?.as_num())
    }

    /// The BigInt `value` is, if it is one.
    pub fn as_bigint(&self, value: JsValue) -> Result<Option<crate::BigInt>, Throw> {
        let val = self.val(value)?;
        Ok(self.vm.heap.big(val).map(|n| n.into_owned()))
    }

    /// A BigInt.
    pub fn bigint(&mut self, value: crate::BigInt) -> JsValue {
        let val = self.vm.heap.bigint(value);
        self.handle(val)
    }

    pub fn as_bool(&self, value: JsValue) -> Result<Option<bool>, Throw> {
        Ok(match self.val(value)?.unpack() {
            V::Bool(b) => Some(b),
            _ => None,
        })
    }

    pub fn as_string(&self, value: JsValue) -> Result<Option<JsString>, Throw> {
        Ok(matches!(self.val(value)?.unpack(), V::Str(_)).then_some(JsString(value)))
    }

    pub fn as_object(&self, value: JsValue) -> Result<Option<Object>, Throw> {
        Ok(matches!(self.val(value)?.unpack(), V::Object(_)).then_some(Object(value)))
    }

    pub fn as_array(&self, value: JsValue) -> Result<Option<Array>, Throw> {
        Ok(matches!(self.val(value)?.unpack(), V::Array(_)).then_some(Array(value)))
    }

    /// `value` as an `ArrayBuffer` or a `SharedArrayBuffer`, if it is one.
    pub fn as_array_buffer(&self, value: JsValue) -> Result<Option<ArrayBuffer>, Throw> {
        let val = self.val(value)?;
        Ok(self.vm.heap.buffer_len(val).map(|_| ArrayBuffer(value)))
    }

    /// Whether `buffer` is a `SharedArrayBuffer`.
    pub fn is_shared(&self, buffer: ArrayBuffer) -> Result<bool, Throw> {
        Ok(self.vm.heap.is_shared_buffer(self.val(buffer)?))
    }

    /// Whether `buffer` was detached.
    pub fn is_detached(&self, buffer: ArrayBuffer) -> Result<bool, Throw> {
        Ok(self.vm.heap.buffer_detached(self.val(buffer)?) == Some(true))
    }

    /// Whether `buffer` can be detached: not a `SharedArrayBuffer`, nor a
    /// `WebAssembly.Memory`'s.
    pub fn is_detachable(&self, buffer: ArrayBuffer) -> Result<bool, Throw> {
        let val = self.val(buffer)?;
        Ok(!self.vm.heap.is_shared_buffer(val) && self.vm.heap.buffer_moves(val) != Some(Moves::Nowhere))
    }

    /// What `value` shows of its buffer, if it is a typed array or a `DataView`.
    pub fn as_view(&self, value: JsValue) -> Result<Option<ViewInfo>, Throw> {
        let Some(view) = self.vm.heap.view(self.val(value)?) else { return Ok(None) };
        let gone = self.vm.heap.view_out_of_bounds(&view);
        Ok(Some(ViewInfo {
            kind: ElementKind::from_code(view.kind),
            buffer: ArrayBuffer(self.handle(view.buffer)),
            offset: if gone { 0 } else { view.offset as usize },
            length: if gone { 0 } else { view.length as usize },
        }))
    }

    /// A new view as `view` says: a typed array, or with no kind a `DataView`. It inherits
    /// from `proto`, or as its class says. The buffer has to hold it.
    pub fn new_view(&mut self, view: ViewInfo, proto: Option<JsValue>) -> Result<JsValue, Throw> {
        let buffer = self.val(view.buffer)?;
        let proto = proto.map(|proto| self.val(proto)).transpose()?;
        let made = self.vm.heap.host_view(view.kind, buffer, view.offset, view.length, proto)?;
        Ok(self.handle(made.ok_or_else(no_prelude)?))
    }

    /// `value` as a typed array of `T`s, if it is one: a `Float32Array` for `f32`.
    pub fn as_typed_array<T: Element>(&self, value: JsValue) -> Result<Option<TypedArray<T>>, Throw> {
        Ok((self.typed_kind(value)? == Some(T::KIND)).then(|| TypedArray::new(value)))
    }

    /// The element kind of `value`, if it is a typed array.
    pub fn typed_kind(&self, value: JsValue) -> Result<Option<ElementKind>, Throw> {
        let val = self.val(value)?;
        Ok(self.vm.heap.typed_array(val).map(|(_, kind)| kind))
    }

    /// A new `ArrayBuffer`, or `SharedArrayBuffer`, of `len` zero bytes.
    pub fn new_buffer(&mut self, len: usize, shared: bool) -> Result<ArrayBuffer, Throw> {
        let buffer = self.vm.heap.host_buffer(len, shared)?.ok_or_else(no_prelude)?;
        Ok(ArrayBuffer(self.handle(buffer)))
    }

    /// A new `ArrayBuffer` holding a copy of `bytes`.
    pub fn new_array_buffer(&mut self, bytes: &[u8]) -> Result<ArrayBuffer, Throw> {
        let buffer = self.new_buffer(bytes.len(), false)?;
        self.bytes_mut(buffer)?.copy_from_slice(bytes);
        Ok(buffer)
    }

    /// A new typed array of `T`s (a `Float32Array` for `f32`) holding a copy of `items`,
    /// over a new buffer of its own.
    pub fn new_typed_array<T: Element>(&mut self, items: &[T]) -> Result<TypedArray<T>, Throw> {
        let bytes: &[u8] = bytemuck::cast_slice(items);
        let buffer = self.vm.heap.host_buffer(bytes.len(), false)?.ok_or_else(no_prelude)?;
        if let Some(out) = self.vm.heap.buffer_bytes_mut(buffer) {
            out.copy_from_slice(bytes);
        }
        let array = self.vm.heap.host_view(Some(T::KIND), buffer, 0, items.len(), None)?.ok_or_else(no_prelude)?;
        Ok(TypedArray::new(self.handle(array)))
    }

    /// The VM this runs in, as [Root::vm] names it.
    pub fn vm_id(&self) -> u32 {
        self.vm.id
    }

    /// A new `ArrayBuffer` on `region`, which it does not copy.
    pub fn new_region_buffer(&mut self, region: vela_sys::region::Region) -> Result<ArrayBuffer, Throw> {
        let buffer = self.new_buffer(0, false)?;
        self.move_buffer(buffer, region)?;
        Ok(buffer)
    }

    /// A new `ArrayBuffer`, or `SharedArrayBuffer`, on `region`, memory of an addon that goes
    /// when the buffer does: the collector counts it, and no message moves it.
    pub fn new_outside_buffer(&mut self, region: vela_sys::region::Region, shared: bool) -> Result<ArrayBuffer, Throw> {
        let buffer = self.new_buffer(0, shared)?;
        self.move_buffer(buffer, region)?;
        let val = self.val(buffer)?;
        self.vm.heap.buffer_outside(val);
        Ok(buffer)
    }

    /// Puts `buffer` on `region`: a resizable one whose memory grew. Its views follow.
    pub fn move_buffer(&mut self, buffer: ArrayBuffer, region: vela_sys::region::Region) -> Result<(), Throw> {
        let val = self.val(buffer)?;
        Ok(self.vm.heap.buffer_place(val, region)?)
    }

    /// The bytes `buffer` shares with other processes. It gets a place in `directory` the
    /// first time. `None` when its bytes are not the VM's to move (a `WebAssembly.Memory`'s).
    pub fn share_buffer(
        &mut self,
        buffer: ArrayBuffer,
        directory: &std::path::Path,
    ) -> Result<Option<std::sync::Arc<SharedBytes>>, Throw> {
        let val = self.val(buffer)?;
        if let Some(shared) = self.vm.heap.buffer_shared(val) {
            return Ok(Some(shared));
        }
        if !self.vm.heap.buffer_owned(val) {
            return Ok(None);
        }
        let failed = |_| Throw::range_error("Array buffer allocation failed");
        let shared = SharedBytes::new(directory, self.bytes(buffer)?).map_err(failed)?;
        let region = shared.region().ok_or_else(|| Throw::range_error("Array buffer allocation failed"))?;
        self.vm.heap.buffer_place(val, region)?;
        Ok(Some(shared))
    }

    /// `Atomics.waitAsync` on element `index` of `array`, whose buffer [Cx::share_buffer]
    /// placed: what to sleep on, or `None` when the element is not `value`.
    pub fn enqueue_wait(
        &mut self,
        shared: &SharedBytes,
        array: JsValue,
        index: f64,
        value: JsValue,
    ) -> Result<Option<Ticket>, Throw> {
        let (array, value) = (self.val(array)?, self.val(value)?);
        Ok(self.vm.heap.atomics_enqueue(self.program.pool(), shared, array, index, value)?)
    }

    /// Detaches `buffer`: it and its views are empty from now on.
    pub fn detach_buffer(&mut self, buffer: ArrayBuffer) -> Result<(), Throw> {
        let val = self.val(buffer)?;
        self.vm.heap.buffer_detach(val);
        Ok(())
    }

    /// A BigInt of `value`.
    pub fn bigint_from(&mut self, value: i64) -> JsValue {
        let val = self.vm.heap.bigint_wide(value.into());
        self.handle(val)
    }

    /// The low 64 bits of the BigInt `value` is, if it is one.
    pub fn bigint_bits(&self, value: JsValue) -> Result<Option<u64>, Throw> {
        Ok(self.vm.heap.bigint_word(self.val(value)?))
    }

    /// The bytes of `buffer`, in place.
    pub fn bytes(&self, buffer: ArrayBuffer) -> Result<&[u8], Throw> {
        let val = self.val(buffer)?;
        self.vm.heap.buffer_bytes(val).ok_or_else(|| Throw::type_error("not an ArrayBuffer"))
    }

    /// The bytes of `buffer`, in place, to write.
    pub fn bytes_mut(&mut self, buffer: ArrayBuffer) -> Result<&mut [u8], Throw> {
        let val = self.val(buffer)?;
        self.vm.heap.buffer_bytes_mut(val).ok_or_else(|| Throw::type_error("not an ArrayBuffer"))
    }

    /// The elements of `array`, in place: the part of its buffer it views.
    pub fn slice<T: Element>(&self, array: TypedArray<T>) -> Result<&[T], Throw> {
        let val = self.val(array)?;
        let (view, _) = self.vm.heap.typed_array(val).ok_or_else(|| Throw::type_error("not a typed array"))?;
        bytemuck::try_cast_slice(self.vm.heap.view_bytes(&view)).map_err(|_| Throw::type_error("misaligned typed array"))
    }

    /// The elements of `array`, in place, to write: what JavaScript reads next.
    pub fn slice_mut<T: Element>(&mut self, array: TypedArray<T>) -> Result<&mut [T], Throw> {
        let val = self.val(array)?;
        let (view, _) = self.vm.heap.typed_array(val).ok_or_else(|| Throw::type_error("not a typed array"))?;
        bytemuck::try_cast_slice_mut(self.vm.heap.view_bytes_mut(&view))
            .map_err(|_| Throw::type_error("misaligned typed array"))
    }

    /// The `ArrayBuffer` that `array` views.
    pub fn buffer_of<T>(&self, array: TypedArray<T>) -> Result<ArrayBuffer, Throw> {
        let val = self.val(array)?;
        let view = self.vm.heap.view(val).ok_or_else(|| Throw::type_error("not a typed array"))?;
        Ok(ArrayBuffer(self.handle(view.buffer)))
    }

    pub fn as_function(&self, value: JsValue) -> Result<Option<Function>, Throw> {
        Ok(
            matches!(self.val(value)?.unpack(), V::Fn(_) | V::Closure(_))
                .then_some(Function(value)),
        )
    }

    /// The string's UTF-16 code units: in place, or widened from one byte each.
    pub fn units(&self, string: JsString) -> Result<Wide<'_>, Throw> {
        Ok(self.stored(string)?.wide())
    }

    /// `f` with the string's code units when they are stored as one byte each (Latin-1);
    /// `None` when they are not.
    pub fn with_latin1<R>(&self, string: JsString, f: impl FnOnce(&[u8]) -> R) -> Result<Option<R>, Throw> {
        Ok(self.stored(string)?.latin1().map(f))
    }

    fn stored(&self, string: JsString) -> Result<Units<'_>, Throw> {
        let V::Str(s) = self.val(string)?.unpack() else {
            unreachable!("a JsString holds a string")
        };
        Ok(units(self.program.pool(), &self.vm.heap, s))
    }

    /// The string as Rust's UTF-8; lone surrogates become U+FFFD.
    pub fn to_rust_string(&self, string: JsString) -> Result<String, Throw> {
        Ok(self.stored(string)?.lossy())
    }

    /// Writes the string to `out` as UTF-8, as many whole characters as fit, lone surrogates
    /// as U+FFFD: how many bytes.
    pub fn write_utf8(&self, string: JsString, out: &mut [u8]) -> Result<usize, Throw> {
        Ok(self.stored(string)?.write_utf8(out))
    }

    /// How many bytes [Cx::write_utf8] needs for all of the string.
    pub fn utf8_len(&self, string: JsString) -> Result<usize, Throw> {
        Ok(self.stored(string)?.utf8_len())
    }

    /// `f` with the string as `&str`, decoded on the stack when it is short. `None` when
    /// it holds a lone surrogate.
    pub fn with_str<R>(
        &self,
        string: JsString,
        f: impl FnOnce(&str) -> R,
    ) -> Result<Option<R>, Throw> {
        let units = self.stored(string)?;
        Ok(match units.ascii() {
            Some(text) => Some(f(text)),
            None => with_utf8(&units.wide(), f),
        })
    }

    fn atom(&mut self, name: &str) -> u32 {
        let pool = self.program.pool();
        if name.len() <= SHORT {
            let mut buffer = [0u16; SHORT];
            let len = encode(name, &mut buffer);
            self.vm.heap.atom(pool, &buffer[..len])
        } else {
            let units: Vec<u16> = name.encode_utf16().collect();
            self.vm.heap.atom(pool, &units)
        }
    }

    /// `object[name]`, inherited properties included.
    pub fn get(&mut self, object: impl Into<JsValue>, name: &str) -> Result<JsValue, Throw> {
        let target = self.val(object)?;
        let atom = self.atom(name);
        let pool = self.program.pool();
        let result = self.vm.heap.get(pool, target, atom);
        // An accessor the read met, which the host does not call.
        self.vm.heap.pending = None;
        let val = result.map_err(|error| accessor(error, name))?;
        Ok(self.handle(if val == Val::HOLE {
            Val::UNDEFINED
        } else {
            val
        }))
    }

    /// `object[name] = value`.
    pub fn set(
        &mut self,
        object: impl Into<JsValue>,
        name: &str,
        value: impl Into<JsValue>,
    ) -> Result<(), Throw> {
        let target = self.val(object)?;
        let value = self.val(value)?;
        let atom = self.atom(name);
        let pool = self.program.pool();
        let result = self.vm.heap.set(pool, target, atom, value);
        self.vm.heap.pending = None;
        result.map_err(|error| accessor(error, name))?;
        Ok(())
    }

    /// Gives `error` the source line and caret that are shown above its stack (Node's
    /// `arrow_message_private_symbol`). Nothing where there are no Node bindings.
    pub fn set_arrow(&mut self, error: Object, arrow: &str) -> Result<(), Throw> {
        let symbol = self.vm.heap.intrinsics[crate::heap::ARROW_MESSAGE];
        if symbol == Val::UNDEFINED {
            return Ok(());
        }
        let text = self.string(arrow)?;
        let (target, value) = (self.val(error)?, self.val(text)?);
        let pool = self.program.pool();
        let atom = self.vm.heap.key(pool, symbol).map_err(Throw::Vm)?;
        self.vm.heap.set(pool, target, atom, value).map_err(Throw::Vm)?;
        Ok(())
    }

    /// Puts `place` above the stack of new `error`, whose first line is `header`.
    pub fn place_in_stack(&mut self, error: Object, place: &str, header: &str) -> Result<(), Throw> {
        let pool = self.program.pool();
        let target = self.val(error)?;
        let stack = self.vm.heap.stack_text(pool, target).map_err(Throw::Vm)?.unwrap_or_default();
        let frames = stack.find("\n    at ").map_or("", |at| &stack[at..]);
        let text = self.string(&format!("{place}{header}{frames}"))?;
        let text = self.val(text)?;
        let [frames, value] = [crate::heap::STACK_FRAMES, crate::heap::STACK_VALUE].map(|slot| self.vm.heap.intrinsics[slot]);
        if frames != Val::UNDEFINED && self.vm.heap.private_has(pool, target, frames).map_err(Throw::Vm)? {
            self.vm.heap.private_set(pool, target, frames, Val::UNDEFINED).map_err(Throw::Vm)?;
            self.vm.heap.private_set(pool, target, value, text).map_err(Throw::Vm)?;
        }
        Ok(())
    }

    /// Whether `error` has a source line and caret ([Self::set_arrow]) already.
    pub fn has_arrow(&mut self, error: Object) -> Result<bool, Throw> {
        let symbol = self.vm.heap.intrinsics[crate::heap::ARROW_MESSAGE];
        let target = self.val(error)?;
        Ok(symbol != Val::UNDEFINED && self.vm.heap.private_has(self.program.pool(), target, symbol).map_err(Throw::Vm)?)
    }

    /// Where `thrown`, which code this host function ran threw last, was thrown first.
    pub fn thrown_place(&self, thrown: JsValue) -> Result<Option<crate::StackFrame>, Throw> {
        let value = self.val(thrown)?;
        Ok(self.vm.passing.as_ref().filter(|(passed, _)| *passed == value).and_then(|(_, place)| place.clone()))
    }

    /// The object's own enumerable string keys, in order.
    pub fn keys(&mut self, object: Object) -> Result<Vec<String>, Throw> {
        let V::Object(index) = self.val(object)?.unpack() else {
            unreachable!("an Object holds an object")
        };
        let pool = self.program.pool();
        let heap = &self.vm.heap;
        Ok(heap
            .properties(index)
            .into_iter()
            .filter(|&(atom, _)| !heap.is_symbol_atom(atom))
            .map(|(atom, _)| String::from_utf16_lossy(heap.atoms.name(pool, atom)))
            .collect())
    }

    /// The object's own enumerable string-keyed properties, in order.
    pub fn entries(&mut self, object: Object) -> Result<Vec<(String, JsValue)>, Throw> {
        let V::Object(index) = self.val(object)?.unpack() else {
            unreachable!("an Object holds an object")
        };
        let pool = self.program.pool();
        let epoch = self.vm.epoch;
        let heap = &self.vm.heap;
        Ok(heap
            .properties(index)
            .into_iter()
            .filter(|&(atom, _)| !heap.is_symbol_atom(atom))
            .map(|(atom, val)| {
                (
                    String::from_utf16_lossy(heap.atoms.name(pool, atom)),
                    JsValue { val, epoch },
                )
            })
            .collect())
    }

    pub fn len(&self, array: Array) -> Result<usize, Throw> {
        let V::Array(index) = self.val(array)?.unpack() else {
            unreachable!("an Array holds an array")
        };
        Ok(self.vm.heap.elements(index).len())
    }

    /// `array[index]`: `undefined` past the end or in a hole.
    pub fn index(&self, array: Array, index: usize) -> Result<JsValue, Throw> {
        let V::Array(rec) = self.val(array)?.unpack() else {
            unreachable!("an Array holds an array")
        };
        let val = match self.vm.heap.elements(rec).get(index) {
            Some(&val) if val != Val::HOLE => val,
            _ => Val::UNDEFINED,
        };
        Ok(self.handle(val))
    }

    /// `array[index] = value`, growing the array as JavaScript would.
    pub fn set_index(
        &mut self,
        array: Array,
        index: usize,
        value: impl Into<JsValue>,
    ) -> Result<(), Throw> {
        let V::Array(rec) = self.val(array)?.unpack() else {
            unreachable!("an Array holds an array")
        };
        let value = self.val(value)?;
        let index = u32::try_from(index).map_err(|_| Throw::range_error("invalid array index"))?;
        self.vm.heap.set_element(rec, index, value)?;
        Ok(())
    }

    pub fn push(&mut self, array: Array, value: impl Into<JsValue>) -> Result<(), Throw> {
        let len = self.len(array)?;
        self.set_index(array, len, value)
    }

    /// An array of `values`, made at once.
    pub fn array_of(&mut self, values: &[JsValue]) -> Result<Array, Throw> {
        let mut vals = Vec::with_capacity(values.len());
        for &value in values {
            vals.push(self.val(value)?);
        }
        let val = self.heap().new_array(vals.into_iter())?;
        Ok(Array(self.handle(val)))
    }

    /// What the run's entry returned (see [Vm::start]), as a handle.
    pub fn result(&self) -> JsValue {
        self.handle(self.vm.heap.held())
    }

    /// Keeps `value` alive past this scope, in a slot of the heap's handle table, until
    /// [Cx::unroot]. Rooting the same value twice takes two slots.
    pub fn root(&mut self, value: impl Into<JsValue>) -> Result<Root, Throw> {
        let val = self.val(value)?;
        Ok(Root {
            slot: self.vm.heap.root(val),
            run: self.vm.run,
            vm: self.vm.id,
        })
    }

    /// A handle for this scope to a rooted value.
    pub fn rooted(&self, root: Root) -> Result<JsValue, Throw> {
        if root.run != self.vm.run || root.vm != self.vm.id {
            return Err(Throw::Vm(RunError::Fault(Fault::StaleRoot)));
        }
        Ok(self.handle(self.vm.heap.rooted(root.slot)))
    }

    /// Frees a root's slot. A root from an earlier run (whose heap is gone) is ignored.
    pub fn unroot(&mut self, root: Root) {
        if root.run == self.vm.run && root.vm == self.vm.id {
            self.vm.heap.unroot(root.slot);
        }
    }

    /// Holds `value` past this scope for as long as something else keeps it alive, until
    /// [Cx::weak_unroot].
    pub fn weak_root(&mut self, value: impl Into<JsValue>) -> Result<WeakRoot, Throw> {
        let val = self.val(value)?;
        Ok(WeakRoot(Root {
            slot: self.vm.heap.weak_root(val),
            run: self.vm.run,
            vm: self.vm.id,
        }))
    }

    /// A handle for this scope to a weakly rooted value: none once it was collected, or for
    /// a root from an earlier run.
    pub fn weak_rooted(&self, WeakRoot(root): WeakRoot) -> Option<JsValue> {
        if root.run != self.vm.run || root.vm != self.vm.id {
            return None;
        }
        self.vm.heap.weak_rooted(root.slot).map(|val| self.handle(val))
    }

    /// Frees a weak root's slot, as [Cx::unroot] does.
    pub fn weak_unroot(&mut self, WeakRoot(root): WeakRoot) {
        if root.run == self.vm.run && root.vm == self.vm.id {
            self.vm.heap.weak_unroot(root.slot);
        }
    }
}

/// A property name known when the host is compiled (a field of a `#[derive(Js)]` type),
/// read and written faster than a `&str`: the VM keeps its atom, and the shape and slot
/// where it was last found, by the key's id. Declare it `static`.
pub struct Key {
    name: &'static str,
    /// 0 until the key is first used.
    id: AtomicU32,
}

impl Key {
    pub const fn new(name: &'static str) -> Key {
        Key {
            name,
            id: AtomicU32::new(0),
        }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    /// The key's index in each VM's cache, given out once.
    fn index(&self) -> usize {
        static NEXT: AtomicU32 = AtomicU32::new(1);
        let id = match self.id.load(Ordering::Relaxed) {
            0 => {
                let fresh = NEXT.fetch_add(1, Ordering::Relaxed);
                match self.id.compare_exchange(0, fresh, Ordering::Relaxed, Ordering::Relaxed) {
                    Ok(_) => fresh,
                    Err(won) => won,
                }
            }
            id => id,
        };
        id as usize - 1
    }
}

/// What a VM knows about a [Key] in its current run.
#[derive(Clone, Copy, Default)]
pub(crate) struct KeyCache {
    run: u32,
    atom: u32,
    /// Where an object last had it as an own data property; `u32::MAX` when not known.
    shape: u32,
    slot: u32,
}

impl Cx<'_> {
    /// `key`'s atom, and its cache entry's index.
    fn key(&mut self, key: &Key) -> (usize, u32) {
        let index = key.index();
        let run = self.vm.run;
        if self.vm.keys.len() <= index {
            self.vm.keys.resize(index + 1, KeyCache::default());
        }
        let cache = self.vm.keys[index];
        if cache.run == run && run != 0 {
            return (index, cache.atom);
        }
        let atom = self.atom(key.name);
        self.vm.keys[index] = KeyCache {
            run,
            atom,
            shape: u32::MAX,
            slot: 0,
        };
        (index, atom)
    }

    /// `object[key]`: for an object shaped as the last one read, a slot read.
    pub fn get_key(&mut self, object: impl Into<JsValue>, key: &Key) -> Result<JsValue, Throw> {
        let target = self.val(object)?;
        let (index, atom) = self.key(key);
        let cache = self.vm.keys[index];
        if let Some(val) = self.vm.heap.own_slot(target, cache.shape, cache.slot) {
            return Ok(self.handle(val));
        }
        let pool = self.program.pool();
        let result = self.vm.heap.get(pool, target, atom);
        self.vm.heap.pending = None;
        let val = result.map_err(|error| accessor(error, key.name))?;
        if let Some(ic) = self.vm.heap.site_ic(pool, target, atom).filter(heap::Ic::own) {
            self.vm.keys[index].shape = ic.shape;
            self.vm.keys[index].slot = ic.slot;
        }
        Ok(self.handle(if val == Val::HOLE { Val::UNDEFINED } else { val }))
    }

    /// `object[key] = value`.
    pub fn set_key(&mut self, object: impl Into<JsValue>, key: &Key, value: impl Into<JsValue>) -> Result<(), Throw> {
        let target = self.val(object)?;
        let value = self.val(value)?;
        let (_, atom) = self.key(key);
        let pool = self.program.pool();
        let result = self.vm.heap.set(pool, target, atom, value);
        self.vm.heap.pending = None;
        result.map_err(|error| accessor(error, key.name))?;
        Ok(())
    }

    /// A new object with room for `capacity` properties.
    pub fn new_object_with(&mut self, capacity: usize) -> Result<Object, Throw> {
        let val = self.heap().new_object(capacity)?;
        Ok(Object(self.handle(val)))
    }

    /// A new object that inherits from `proto`: an object, or `null`.
    pub fn new_object_from(&mut self, proto: impl Into<JsValue>) -> Result<Object, Throw> {
        let proto = self.val(proto)?;
        let val = self.heap().new_object_proto(proto)?;
        Ok(Object(self.handle(val)))
    }

    /// A new object with the properties and prototype of `like`, which holds `values` in the
    /// order that `like` got them. For many objects made alike: only plain values may be in
    /// `like`. None when it has another number of properties.
    pub fn new_object_like(&mut self, like: impl Into<JsValue>, values: &[JsValue]) -> Result<Option<Object>, Throw> {
        let like = self.val(like)?;
        if values.iter().any(|value| value.epoch != self.vm.epoch) {
            return Err(Throw::Vm(RunError::Fault(Fault::HandleScope)));
        }
        let mut few = [Val::UNDEFINED; 16];
        let many: Vec<Val>;
        let vals = if values.len() <= few.len() {
            values.iter().zip(&mut few).for_each(|(value, place)| *place = value.val);
            &few[..values.len()]
        } else {
            many = values.iter().map(|value| value.val).collect();
            &many
        };
        let made = self.heap().new_object_like(like, vals)?;
        Ok(made.map(|val| Object(self.handle(val))))
    }

    /// `Object.setPrototypeOf(object, proto)`.
    pub fn set_prototype(&mut self, object: impl Into<JsValue>, proto: impl Into<JsValue>) -> Result<(), Throw> {
        let (object, proto) = (self.val(object)?, self.val(proto)?);
        Ok(self.vm.heap.set_prototype(self.program.pool(), object, proto)?)
    }

    /// Defines `object[key]` with `getter` and no setter, enumerable but not configurable.
    pub fn define_getter(&mut self, object: impl Into<JsValue>, key: impl Into<JsValue>, getter: Function) -> Result<(), Throw> {
        let (object, key, getter) = (self.val(object)?, self.val(key)?, self.val(getter)?);
        let pool = self.program.pool();
        let atom = self.vm.heap.key(pool, key)?;
        Ok(self.vm.heap.define_accessor(pool, object, atom, getter, Val::UNDEFINED, 3, crate::shape::ENUMERABLE)?)
    }

    /// The values on the handle stack from `start` on, as an array.
    pub fn array_of_handles(&mut self, start: usize) -> Result<Array, Throw> {
        let vals = self.vm.heap.handles.get(start..).unwrap_or_default().to_vec();
        let val = self.heap().new_array(vals.into_iter())?;
        Ok(Array(self.handle(val)))
    }

    pub fn is_promise(&self, value: impl Into<JsValue>) -> Result<bool, Throw> {
        Ok(self.vm.heap.is_promise(self.val(value)?))
    }

    pub fn is_proxy(&self, value: impl Into<JsValue>) -> Result<bool, Throw> {
        Ok(self.vm.heap.proxy_id(self.val(value)?).is_some())
    }

    /// Returns the current `AsyncLocalStorage` context value propagated across microtasks.
    pub fn get_async_context(&self) -> JsValue {
        self.handle(self.vm.heap.promises.async_ctx)
    }

    /// Sets the current `AsyncLocalStorage` context value and returns the previous one.
    pub fn set_async_context(&mut self, value: impl Into<JsValue>) -> Result<JsValue, Throw> {
        let val = self.val(value)?;
        let prev = self.vm.heap.promises.async_ctx;
        self.vm.heap.promises.async_ctx = val;
        Ok(self.handle(prev))
    }

    /// The file of the innermost function on the stack that is in one, and not in the library
    /// or in evaluated text: whose code called this host function.
    pub fn caller_file(&self) -> Option<String> {
        self.vm.caller_file(self.program)
    }

    /// Where the innermost code of the program's is, the way a stack trace says it.
    pub fn caller_place(&self) -> Option<String> {
        self.vm.caller_place(self.program)
    }

    /// Loads a dynamically compiled IR module onto this VM and runs its `@init` entry
    /// function, returning its completion value. `late` has the code of the functions that
    /// are stubs in `module`, each compiled when it is first called; `shares` is what modules
    /// loaded later may name of it.
    pub fn eval_ir_module(
        &mut self,
        module: vela_ir::Module,
        prelude_globals: u32,
        late: Option<Box<dyn vela_ir::FunctionSource>>,
        shares: Option<vela_ir::Shares>,
    ) -> Result<JsValue, Throw> {
        let loaded = self.load_ir_module(module, prelude_globals, late, shares)?;
        self.run_loaded(loaded)
    }

    /// Loads a dynamically compiled IR module, for [run_loaded](Self::run_loaded).
    pub fn load_ir_module(
        &mut self,
        module: vela_ir::Module,
        prelude_globals: u32,
        late: Option<Box<dyn vela_ir::FunctionSource>>,
        shares: Option<vela_ir::Shares>,
    ) -> Result<Loaded, Throw> {
        let Some(inside) = self.inside else {
            return Err(Throw::Vm(RunError::Fault(Fault::EvalOutsideCall)));
        };
        let entry = self
            .vm
            .load_dynamic_module(self.program, inside.host, module, prelude_globals, late, shares)?;
        Ok(Loaded { entry, run: self.vm.run, vm: self.vm.id })
    }

    /// Whether this run has `loaded`: another run starts without it.
    pub fn has_loaded(&self, loaded: Loaded) -> bool {
        loaded.run == self.vm.run && loaded.vm == self.vm.id
    }

    /// Runs the top level of a loaded module: its completion value. Its top-level bindings are
    /// the same ones each time.
    pub fn run_loaded(&mut self, loaded: Loaded) -> Result<JsValue, Throw> {
        let Some(inside) = self.inside.filter(|_| self.has_loaded(loaded)) else {
            return Err(Throw::Vm(RunError::Fault(Fault::EvalOutsideCall)));
        };
        let global_entry = loaded.entry;
        let result = self.vm.call_foreign_values(
            self.program,
            inside.host,
            inside.limits,
            inside.top,
            global_entry,
            Val::function(global_entry),
            None,
            Val::UNDEFINED,
            &[],
        );
        match result {
            Ok(val) => Ok(self.handle(val)),
            Err(err)
                if matches!(err.inner(), RunError::Fault(Fault::HostThrow)) =>
            {
                let thrown = self.vm.thrown.take().unwrap_or(Val::UNDEFINED);
                Err(Throw::Value(self.handle(thrown)))
            }
            Err(err) => Err(Throw::Vm(err)),
        }
    }
}

/// Code loaded at runtime, for the run that loaded it: see [Cx::load_ir_module].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loaded {
    entry: u32,
    run: u32,
    vm: u32,
}

/// A slot in the heap's handle table, for the run that made it: see [Cx::root].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Root {
    slot: u32,
    run: u32,
    vm: u32,
}

/// A root that does not keep its value alive: see [Cx::weak_root].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WeakRoot(Root);

impl Root {
    /// The VM it belongs to ([Vm::id]).
    pub fn vm(&self) -> u32 {
        self.vm
    }
}

/// The heap's request to call an accessor, which the host cannot do, as an error.
fn accessor(error: RunError, name: &str) -> Throw {
    match error {
        RunError::Fault(Fault::AccessorCall) => Throw::type_error(
            format!("property '{name}' is a getter or setter, which the host cannot call"),
        ),
        error => Throw::Vm(error),
    }
}

/// Writes `text` as UTF-16 into `buffer`, which is long enough (`text.len()` units at
/// most); the length written.
fn encode(text: &str, buffer: &mut [u16]) -> usize {
    let mut len = 0;
    for unit in text.encode_utf16() {
        buffer[len] = unit;
        len += 1;
    }
    len
}

/// Decodes UTF-16 for `f`, on the stack up to 256 UTF-8 bytes. `None` for lone
/// surrogates.
pub fn with_utf8<R>(units: &[u16], f: impl FnOnce(&str) -> R) -> Option<R> {
    let mut buffer = [0u8; 256];
    let mut len = 0;
    for ch in char::decode_utf16(units.iter().copied()) {
        let ch = ch.ok()?;
        if len + ch.len_utf8() > buffer.len() {
            let owned = String::from_utf16(units).ok()?;
            return Some(f(&owned));
        }
        len += ch.encode_utf8(&mut buffer[len..]).len();
    }
    Some(f(std::str::from_utf8(&buffer[..len]).expect("valid UTF-8")))
}
