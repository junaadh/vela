//! Native modules: Rust functions JavaScript imports, with their TypeScript declarations.
//!
//! A host function is a plain Rust function or closure. Its arguments convert from
//! JavaScript with [FromJs] and its result to JavaScript with [IntoJs], which also name
//! the TypeScript types for the module's declaration. An `Err` result throws (see
//! [IntoJs] for `Result`). Big values need not be copied: take a handle ([Object],
//! [Array], [Function], [JsString]) and read what you need through the [Cx], or keep a
//! value across turns with [Persistent].

use std::cell::RefCell;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
pub use vela_sys::poller::Waker as LoopWaker;
pub use vela_vm::api::ErrorKind;
pub use vela_vm::{
    Array, ArrayBuffer, Cx, Element, ElementKind, Function, Handle, Invocation, JsString, JsValue, Kind, NativeFn, Object,
    Root, Throw, TypedArray, Unhosted, Value,
};
use std::any::Any;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Wake, Waker};
use vela_vm::Host;

/// An Error with `code`, thrown.
pub fn coded_error(cx: &mut Cx<'_>, kind: ErrorKind, message: &str, code: &str) -> Throw {
    let error = match cx.new_error(kind, message) {
        Ok(error) => error,
        Err(thrown) => return thrown,
    };
    if let Err(thrown) = cx.string(code).and_then(|code| cx.set(error, "code", code)) {
        return thrown;
    }
    Throw::Value(error.value())
}

/// What this thread's event loop did, as libuv counts it (`uv_metrics_info`).
#[derive(Clone, Copy, Default)]
pub struct LoopMetrics {
    /// Iterations of the loop.
    pub loops: u64,
    /// Events the poll phase took...
    pub events: u64,
    /// ...and those of them already there when it came to look.
    pub waiting: u64,
    /// When its first iteration began and when it ran out of work, if they did.
    pub started: Option<vela_vm::Instant>,
    pub ended: Option<vela_vm::Instant>,
    /// How long it slept (`uv_metrics_idle_time`).
    pub idle: std::time::Duration,
}

thread_local! {
    static LOOP_METRICS: std::cell::Cell<LoopMetrics> = const { std::cell::Cell::new(LoopMetrics { loops: 0, events: 0, waiting: 0, started: None, ended: None, idle: std::time::Duration::ZERO }) };
}

pub fn loop_metrics() -> LoopMetrics {
    LOOP_METRICS.get()
}

pub fn count_loop(update: impl FnOnce(&mut LoopMetrics)) {
    let mut metrics = LOOP_METRICS.get();
    update(&mut metrics);
    LOOP_METRICS.set(metrics);
}

/// What [on_loop]'s function hears of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopEvent {
    Started,
    Sleeping,
    Woke,
}

thread_local! {
    static ON_LOOP: std::cell::Cell<Option<fn(LoopEvent)>> = const { std::cell::Cell::new(None) };
    static WATCH: std::cell::Cell<Watch> = const { std::cell::Cell::new(Watch { deadline: None, signal: None }) };
}

/// Has `f` hear when this thread's loop starts, sleeps and wakes.
pub fn on_loop(f: fn(LoopEvent)) {
    ON_LOOP.set(Some(f));
}

fn tell_loop(event: LoopEvent) {
    if let Some(f) = ON_LOOP.get() {
        f(event);
    }
}

/// One more iteration of the loop.
pub fn loop_turned() {
    let mut started = false;
    count_loop(|metrics| {
        metrics.loops += 1;
        started = metrics.started.is_none();
        metrics.started.get_or_insert_with(vela_vm::Instant::now);
    });
    if started {
        tell_loop(LoopEvent::Started);
    }
}

/// All runs of the process are to stop, for good ([stop_scripts]).
static STOPPED: AtomicBool = AtomicBool::new(false);

/// Has every run of this process fail with `RunError::Interrupted`, as an [Interrupter] does for one.
/// A loop that sleeps has to be woken for it.
pub fn stop_scripts() {
    STOPPED.store(true, Ordering::Relaxed);
}

/// What another process or thread may ask of this one, though a script runs ([on_request]).
#[derive(Clone, Copy)]
struct Requests {
    asked: fn() -> bool,
    attend: fn(&Registry, &mut Cx<'_>) -> Result<(), vela_vm::RunError>,
}

thread_local! {
    static REQUESTS: std::cell::Cell<Option<Requests>> = const { std::cell::Cell::new(None) };
}

/// Has `attend` run between two instructions of this thread's script once `asked` says so, which it is
/// asked every few thousand steps. Its [Cx] is as a host call's.
pub fn on_request(asked: fn() -> bool, attend: fn(&Registry, &mut Cx<'_>) -> Result<(), vela_vm::RunError>) {
    REQUESTS.set(Some(Requests { asked, attend }));
}

/// What stops the script running on this thread, besides an [Interrupter].
#[derive(Clone, Copy)]
struct Watch {
    deadline: Option<vela_vm::Instant>,
    signal: Option<fn() -> bool>,
}

impl Watch {
    fn stops(self) -> bool {
        self.deadline.is_some_and(|at| at <= vela_vm::Instant::now()) || self.signal.is_some_and(|came| came())
    }
}

/// Why [watched] stopped a script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Timeout,
    Signal,
}

/// Runs `f`, interrupting the JavaScript it runs after `timeout` or once `signal` says so.
/// The second value says that this call's own limit ended it; a limit around it ends the
/// caller too, which sees the interrupt as the error.
pub fn watched<R>(
    timeout: Option<std::time::Duration>,
    signal: Option<fn() -> bool>,
    f: impl FnOnce() -> Result<R, Throw>,
) -> (Result<R, Throw>, Option<Stop>) {
    let outer = WATCH.get();
    let own = timeout.map(|timeout| vela_vm::Instant::now() + timeout);
    let deadline = match (own, outer.deadline) {
        (Some(own), Some(outer)) => Some(own.min(outer)),
        (own, outer) => own.or(outer),
    };
    WATCH.set(Watch { deadline, signal: signal.or(outer.signal) });
    let result = f();
    WATCH.set(outer);
    let interrupted =
        matches!(&result, Err(Throw::Vm(error)) if matches!(error.inner(), vela_vm::RunError::Interrupted));
    let stop = if !interrupted {
        None
    } else if signal.is_some_and(|came| came()) {
        Some(Stop::Signal)
    } else if own.is_some_and(|own| own <= vela_vm::Instant::now() && outer.deadline.is_none_or(|outer| own < outer)) {
        Some(Stop::Timeout)
    } else {
        None
    };
    (result, stop)
}

/// Sleeps until `deadline` (`None`: for as long as it takes) or until a socket of this
/// thread's loop is ready or a completion comes from another thread, and counts the
/// time as the loop's idle time.
pub fn sleep_until(deadline: Option<vela_vm::Instant>) {
    let from = vela_vm::Instant::now();
    if deadline.is_some_and(|at| at <= from) {
        return;
    }
    tell_loop(LoopEvent::Sleeping);
    vela_sys::poller::sleep(deadline.map(|at| at - from));
    count_loop(|metrics| metrics.idle += from.elapsed());
    tell_loop(LoopEvent::Woke);
}

/// Named TypeScript declarations a module's types need (interfaces, from
/// `#[vela::object]`), by name, and the names host classes are registered under.
#[derive(Default)]
pub struct Declarations {
    items: BTreeMap<String, String>,
    classes: HashMap<std::any::TypeId, String>,
    /// The parameter names of the callbacks in the types being made.
    callbacks: Vec<CallbackNames>,
}

/// A `fn` type and what it calls its parameters, which the type itself does not keep.
pub type CallbackNames = (std::any::TypeId, &'static [&'static str]);

impl Declarations {
    /// The types `make` makes, whose callbacks call their parameters `names`.
    #[doc(hidden)]
    pub fn with_callbacks<R>(&mut self, names: Vec<CallbackNames>, make: impl FnOnce(&mut Declarations) -> R) -> R {
        let outer = std::mem::replace(&mut self.callbacks, names);
        let made = make(self);
        self.callbacks = outer;
        made
    }

    /// Adds the declaration of `name` once: `declare` makes it when it is not there yet.
    pub fn add(&mut self, name: &str, declare: impl FnOnce(&mut Declarations) -> String) {
        if !self.items.contains_key(name) {
            // Placed first, so that a recursive type does not declare itself again.
            self.items.insert(name.to_string(), String::new());
            let text = declare(self);
            self.items.insert(name.to_string(), text);
        }
    }

    /// The name host class `T` is registered under: its `NAME`, unless
    /// [Module::class_as] gave it another (as each instance of a generic class needs).
    pub fn class_name<T: HostClass>(&self) -> String {
        self.classes.get(&std::any::TypeId::of::<T>()).cloned().unwrap_or_else(|| T::NAME.to_string())
    }
}

/// A Rust type made from a JavaScript value.
pub trait FromJs: Sized {
    fn from_js(cx: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw>;
    /// The TypeScript type, adding what it names to `declarations`.
    fn ts_type(declarations: &mut Declarations) -> String;
}

/// A Rust value that becomes a JavaScript value.
pub trait IntoJs {
    fn into_js(self, cx: &mut Cx<'_>) -> Result<JsValue, Throw>;
    fn ts_type(declarations: &mut Declarations) -> String;
}

/// How a value is shown in a conversion error, as Node shows it (its
/// `determineSpecificType`). Getters are not run: an object whose `constructor` is one
/// is shown as one without a constructor.
pub fn describe(cx: &mut Cx<'_>, value: JsValue) -> String {
    match cx.kind(value) {
        Ok(Kind::Undefined) => "undefined".into(),
        Ok(Kind::Null) => "null".into(),
        Ok(Kind::Boolean) => format!("type boolean ({})", cx.as_bool(value).ok().flatten().unwrap_or(false)),
        Ok(Kind::Number) => {
            let n = cx.as_number(value).ok().flatten().unwrap_or(f64::NAN);
            if n == 0.0 && n.is_sign_negative() {
                return "type number (-0)".into();
            }
            format!("type number ({})", vela_vm::number_text(n))
        }
        Ok(Kind::String) => {
            let units: Vec<u16> = cx
                .as_string(value)
                .ok()
                .flatten()
                .and_then(|s| cx.units(s).ok().map(|units| units.to_vec()))
                .unwrap_or_default();
            // Longer than 28 code units: the first 25 and "...".
            let text = if units.len() > 28 {
                String::from_utf16_lossy(&units[..25]) + "..."
            } else {
                String::from_utf16_lossy(&units)
            };
            if text.contains('\'') {
                format!("type string ({})", json_quote(&text))
            } else {
                format!("type string ('{text}')")
            }
        }
        Ok(Kind::Symbol) => {
            let description = cx.symbol_description(value).ok().flatten().unwrap_or_default();
            format!("type symbol (Symbol({description}))")
        }
        Ok(Kind::BigInt) => {
            let n = cx.as_bigint(value).ok().flatten().unwrap_or_default();
            format!("type bigint ({n}n)")
        }
        Ok(Kind::Function) => format!("function {}", own_name(cx, value).unwrap_or_default()),
        Ok(Kind::Array | Kind::Object) => {
            let constructor = cx.get(value, "constructor").ok().filter(|&constructor| matches!(cx.kind(constructor), Ok(Kind::Function | Kind::Object)));
            match constructor.and_then(|constructor| own_name(cx, constructor)) {
                Some(name) => format!("an instance of {name}"),
                None => {
                    let empty = cx.as_object(value).ok().flatten().is_none_or(|object| cx.keys(object).is_ok_and(|keys| keys.is_empty()));
                    if empty { "[Object: null prototype] {}".into() } else { "[Object: null prototype]".into() }
                }
            }
        }
        Err(_) => "a stale handle".into(),
    }
}

/// A function's `name`, when it is a string (and not behind a getter).
fn own_name(cx: &mut Cx<'_>, function: JsValue) -> Option<String> {
    let name = cx.get(function, "name").ok()?;
    let name = cx.as_string(name).ok().flatten()?;
    cx.to_rust_string(name).ok()
}

/// `text` as `JSON.stringify` writes a string.
fn json_quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The error for `value` where `expected` was wanted.
pub fn expected(cx: &mut Cx<'_>, expected: &str, value: JsValue) -> Throw {
    let received = describe(cx, value);
    Throw::type_error(format!("must be {expected}. Received {received}"))
}

/// Where a conversion failed, to say so in its error.
pub enum At {
    /// A function's argument: `arg0`.
    Argument(String),
    /// An object's property.
    Property(String),
    /// An array's element.
    Index(usize),
}

impl At {
    fn path(&self) -> String {
        match self {
            At::Argument(name) | At::Property(name) => name.clone(),
            At::Index(index) => format!("[{index}]"),
        }
    }
}

/// `thrown`, said of where it happened, as Node says it: `The "arg0" argument must be of
/// type number`, `The "arg0.items[0].price" property must be ...`.
pub fn located(thrown: Throw, at: At) -> Throw {
    let Throw::Error { kind, message } = thrown else {
        return thrown;
    };
    let message = if message.starts_with("must be") {
        match &at {
            At::Argument(name) => format!("The \"{name}\" argument {message}"),
            at => format!("The \"{}\" property {message}", at.path()),
        }
    } else if let Some(rest) = message.strip_prefix("The \"")
        && let Some((inner, tail)) = rest.split_once("\" property ")
    {
        let joiner = if inner.starts_with('[') { "" } else { "." };
        format!("The \"{}{joiner}{inner}\" property {tail}", at.path())
    } else {
        format!("{}: {message}", at.path())
    };
    Throw::Error { kind, message }
}

impl FromJs for JsValue {
    fn from_js(_: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw> {
        Ok(value)
    }
    fn ts_type(_: &mut Declarations) -> String {
        "unknown".into()
    }
}

impl IntoJs for JsValue {
    fn into_js(self, _: &mut Cx<'_>) -> Result<JsValue, Throw> {
        Ok(self)
    }
    fn ts_type(_: &mut Declarations) -> String {
        "unknown".into()
    }
}

macro_rules! handle_conversions {
    ($($ty:ident, $as:ident, $expected:literal, $ts:literal;)*) => {$(
        impl FromJs for $ty {
            fn from_js(cx: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw> {
                match cx.$as(value)? {
                    Some(handle) => Ok(handle),
                    None => Err(expected(cx, $expected, value)),
                }
            }
            fn ts_type(_: &mut Declarations) -> String {
                $ts.into()
            }
        }

        impl IntoJs for $ty {
            fn into_js(self, _: &mut Cx<'_>) -> Result<JsValue, Throw> {
                Ok(self.into())
            }
            fn ts_type(_: &mut Declarations) -> String {
                $ts.into()
            }
        }
    )*};
}

handle_conversions! {
    Object, as_object, "of type object", "object";
    Array, as_array, "an instance of Array", "unknown[]";
    Function, as_function, "of type function", "(...args: any[]) => unknown";
    JsString, as_string, "of type string", "string";
}

/// Whatever it is, it is ignored: the result of a callback that returns nothing.
impl FromJs for () {
    fn from_js(_: &mut Cx<'_>, _: JsValue) -> Result<Self, Throw> {
        Ok(())
    }
    fn ts_type(_: &mut Declarations) -> String {
        "void".into()
    }
}

impl IntoJs for () {
    fn into_js(self, cx: &mut Cx<'_>) -> Result<JsValue, Throw> {
        Ok(cx.undefined())
    }
    fn ts_type(_: &mut Declarations) -> String {
        "void".into()
    }
}

impl FromJs for bool {
    fn from_js(cx: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw> {
        match cx.as_bool(value)? {
            Some(b) => Ok(b),
            None => Err(expected(cx, "of type boolean", value)),
        }
    }
    fn ts_type(_: &mut Declarations) -> String {
        "boolean".into()
    }
}

impl IntoJs for bool {
    fn into_js(self, cx: &mut Cx<'_>) -> Result<JsValue, Throw> {
        Ok(cx.boolean(self))
    }
    fn ts_type(_: &mut Declarations) -> String {
        "boolean".into()
    }
}

impl FromJs for f64 {
    fn from_js(cx: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw> {
        match cx.as_number(value)? {
            Some(n) => Ok(n),
            None => Err(expected(cx, "of type number", value)),
        }
    }
    fn ts_type(_: &mut Declarations) -> String {
        "number".into()
    }
}

impl IntoJs for f64 {
    fn into_js(self, cx: &mut Cx<'_>) -> Result<JsValue, Throw> {
        Ok(cx.number(self))
    }
    fn ts_type(_: &mut Declarations) -> String {
        "number".into()
    }
}

impl FromJs for f32 {
    fn from_js(cx: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw> {
        f64::from_js(cx, value).map(|n| n as f32)
    }
    fn ts_type(_: &mut Declarations) -> String {
        "number".into()
    }
}

impl IntoJs for f32 {
    fn into_js(self, cx: &mut Cx<'_>) -> Result<JsValue, Throw> {
        Ok(cx.number(self.into()))
    }
    fn ts_type(_: &mut Declarations) -> String {
        "number".into()
    }
}

/// The largest integer a double holds exactly (`Number.MAX_SAFE_INTEGER`).
const SAFE: f64 = 9_007_199_254_740_991.0;

macro_rules! integers {
    ($($ty:ty),*) => {$(
        impl FromJs for $ty {
            fn from_js(cx: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw> {
                let n = f64::from_js(cx, value)?;
                let (min, max) = ((<$ty>::MIN as f64).max(-SAFE), (<$ty>::MAX as f64).min(SAFE));
                if n.fract() == 0.0 && n >= min && n <= max {
                    Ok(n as $ty)
                } else {
                    Err(Throw::range_error(format!(
                        "must be an integer >= {min} and <= {max}. Received {}",
                        vela_vm::number_text(n)
                    )))
                }
            }
            fn ts_type(_: &mut Declarations) -> String {
                "number".into()
            }
        }

        impl IntoJs for $ty {
            fn into_js(self, cx: &mut Cx<'_>) -> Result<JsValue, Throw> {
                let n = self as f64;
                if n.abs() > SAFE {
                    return Err(Throw::range_error(format!("{self} is past Number.MAX_SAFE_INTEGER")));
                }
                Ok(cx.number(n))
            }
            fn ts_type(_: &mut Declarations) -> String {
                "number".into()
            }
        }
    )*};
}

integers!(i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);

impl FromJs for String {
    fn from_js(cx: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw> {
        match cx.as_string(value)? {
            Some(s) => cx.to_rust_string(s),
            None => Err(expected(cx, "of type string", value)),
        }
    }
    fn ts_type(_: &mut Declarations) -> String {
        "string".into()
    }
}

/// A BigInt, both ways (`bigint`). Numbers are not BigInts: JavaScript passes `10n`.
impl FromJs for vela_vm::BigInt {
    fn from_js(cx: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw> {
        match cx.as_bigint(value)? {
            Some(n) => Ok(n),
            None => Err(expected(cx, "of type bigint", value)),
        }
    }
    fn ts_type(_: &mut Declarations) -> String {
        "bigint".into()
    }
}

impl IntoJs for vela_vm::BigInt {
    fn into_js(self, cx: &mut Cx<'_>) -> Result<JsValue, Throw> {
        Ok(cx.bigint(self))
    }
    fn ts_type(_: &mut Declarations) -> String {
        "bigint".into()
    }
}

impl IntoJs for String {
    fn into_js(self, cx: &mut Cx<'_>) -> Result<JsValue, Throw> {
        self.as_str().into_js(cx)
    }
    fn ts_type(_: &mut Declarations) -> String {
        "string".into()
    }
}

impl IntoJs for &str {
    fn into_js(self, cx: &mut Cx<'_>) -> Result<JsValue, Throw> {
        Ok(cx.string(self)?.into())
    }
    fn ts_type(_: &mut Declarations) -> String {
        "string".into()
    }
}

/// A boxed value crosses as the value (recursive types need the box).
impl<T: FromJs> FromJs for Box<T> {
    fn from_js(cx: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw> {
        T::from_js(cx, value).map(Box::new)
    }
    fn ts_type(declarations: &mut Declarations) -> String {
        T::ts_type(declarations)
    }
}

impl<T: IntoJs> IntoJs for Box<T> {
    fn into_js(self, cx: &mut Cx<'_>) -> Result<JsValue, Throw> {
        (*self).into_js(cx)
    }
    fn ts_type(declarations: &mut Declarations) -> String {
        T::ts_type(declarations)
    }
}

/// `undefined` or `null` is `None`; `None` is `undefined`.
impl<T: FromJs> FromJs for Option<T> {
    fn from_js(cx: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw> {
        match cx.kind(value)? {
            Kind::Undefined | Kind::Null => Ok(None),
            _ => T::from_js(cx, value).map(Some),
        }
    }
    fn ts_type(declarations: &mut Declarations) -> String {
        format!("{} | undefined | null", member_type(T::ts_type(declarations)))
    }
}

impl<T: IntoJs> IntoJs for Option<T> {
    fn into_js(self, cx: &mut Cx<'_>) -> Result<JsValue, Throw> {
        match self {
            Some(value) => value.into_js(cx),
            None => Ok(cx.undefined()),
        }
    }
    fn ts_type(declarations: &mut Declarations) -> String {
        format!("{} | undefined", member_type(T::ts_type(declarations)))
    }
}

/// Throws the error: a JavaScript `Error` with its message, unless it is a [Throw].
impl<T: IntoJs, E: Into<HostError>> IntoJs for Result<T, E> {
    fn into_js(self, cx: &mut Cx<'_>) -> Result<JsValue, Throw> {
        match self {
            Ok(value) => value.into_js(cx),
            Err(error) => Err(error.into().0),
        }
    }
    fn ts_type(declarations: &mut Declarations) -> String {
        T::ts_type(declarations)
    }
}

/// What an `Err` from a host function throws: a [Throw] as it is, anything else that
/// displays as an `Error` with that message.
pub struct HostError(pub Throw);

impl<E: std::fmt::Display + 'static> From<E> for HostError {
    fn from(error: E) -> Self {
        let mut error = Some(error);
        if let Some(thrown) = (&mut error as &mut dyn std::any::Any).downcast_mut::<Option<Throw>>() {
            return HostError(thrown.take().expect("just made"));
        }
        HostError(Throw::error(error.expect("just made").to_string()))
    }
}

/// `ts` as a member of a union: what follows a function type would belong to its result.
fn member_type(ts: String) -> String {
    if ts.contains(" => ") { format!("({ts})") } else { ts }
}

fn wrap_type(ts: String) -> String {
    if ts.contains(' ') { format!("({ts})") } else { ts }
}

/// A typed array of `T`s, used in place: `cx.slice(array)` reads its elements without
/// copying them. Another kind of typed array is refused.
impl<T: Element> FromJs for TypedArray<T> {
    fn from_js(cx: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw> {
        match cx.as_typed_array::<T>(value)? {
            Some(array) => Ok(array),
            None => Err(expected(cx, &format!("an instance of {}", T::KIND.name()), value)),
        }
    }
    fn ts_type(_: &mut Declarations) -> String {
        T::KIND.name().into()
    }
}

impl<T: Element> IntoJs for TypedArray<T> {
    fn into_js(self, _: &mut Cx<'_>) -> Result<JsValue, Throw> {
        Ok(self.value())
    }
    fn ts_type(_: &mut Declarations) -> String {
        T::KIND.name().into()
    }
}

/// An `ArrayBuffer`, used in place: `cx.bytes(buffer)`.
impl FromJs for ArrayBuffer {
    fn from_js(cx: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw> {
        match cx.as_array_buffer(value)? {
            Some(buffer) => Ok(buffer),
            None => Err(expected(cx, "an instance of ArrayBuffer", value)),
        }
    }
    fn ts_type(_: &mut Declarations) -> String {
        "ArrayBuffer".into()
    }
}

impl IntoJs for ArrayBuffer {
    fn into_js(self, _: &mut Cx<'_>) -> Result<JsValue, Throw> {
        Ok(self.value())
    }
    fn ts_type(_: &mut Declarations) -> String {
        "ArrayBuffer".into()
    }
}

/// The elements of a typed array, copied: `Typed<f32>` comes from a `Float32Array` and
/// goes back as a new one. To read or write in place, take a [TypedArray] instead.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Typed<T>(pub Vec<T>);

impl<T> std::ops::Deref for Typed<T> {
    type Target = Vec<T>;
    fn deref(&self) -> &Vec<T> {
        &self.0
    }
}

impl<T> std::ops::DerefMut for Typed<T> {
    fn deref_mut(&mut self) -> &mut Vec<T> {
        &mut self.0
    }
}

impl<T> From<Vec<T>> for Typed<T> {
    fn from(items: Vec<T>) -> Typed<T> {
        Typed(items)
    }
}

impl<T: Element> FromJs for Typed<T> {
    fn from_js(cx: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw> {
        let array = TypedArray::<T>::from_js(cx, value)?;
        Ok(Typed(cx.slice(array)?.to_vec()))
    }
    fn ts_type(_: &mut Declarations) -> String {
        T::KIND.name().into()
    }
}

impl<T: Element> IntoJs for Typed<T> {
    fn into_js(self, cx: &mut Cx<'_>) -> Result<JsValue, Throw> {
        Ok(cx.new_typed_array(&self.0)?.value())
    }
    fn ts_type(_: &mut Declarations) -> String {
        T::KIND.name().into()
    }
}

impl<T: FromJs> FromJs for Vec<T> {
    fn from_js(cx: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw> {
        let Some(array) = cx.as_array(value)? else {
            return Err(expected(cx, "an instance of Array", value));
        };
        let len = cx.len(array)?;
        let mut items = Vec::with_capacity(len);
        for i in 0..len {
            let item = cx.index(array, i)?;
            items.push(T::from_js(cx, item).map_err(|thrown| located(thrown, At::Index(i)))?);
        }
        Ok(items)
    }
    fn ts_type(declarations: &mut Declarations) -> String {
        format!("{}[]", wrap_type(T::ts_type(declarations)))
    }
}

impl<T: IntoJs> IntoJs for Vec<T> {
    fn into_js(self, cx: &mut Cx<'_>) -> Result<JsValue, Throw> {
        let mut values = Vec::with_capacity(self.len());
        for item in self {
            values.push(item.into_js(cx)?);
        }
        Ok(cx.array_of(&values)?.into())
    }
    fn ts_type(declarations: &mut Declarations) -> String {
        format!("{}[]", wrap_type(T::ts_type(declarations)))
    }
}

macro_rules! maps {
    ($($map:ident),*) => {$(
        impl<T: FromJs> FromJs for $map<String, T> {
            fn from_js(cx: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw> {
                let Some(object) = cx.as_object(value)? else {
                    return Err(expected(cx, "of type object", value));
                };
                let mut map = $map::new();
                for (key, item) in cx.entries(object)? {
                    let item = T::from_js(cx, item).map_err(|thrown| located(thrown, At::Property(key.clone())))?;
                    map.insert(key, item);
                }
                Ok(map)
            }
            fn ts_type(declarations: &mut Declarations) -> String {
                format!("Record<string, {}>", T::ts_type(declarations))
            }
        }

        impl<T: IntoJs> IntoJs for $map<String, T> {
            fn into_js(self, cx: &mut Cx<'_>) -> Result<JsValue, Throw> {
                let object = cx.new_object()?;
                for (key, item) in self {
                    let item = item.into_js(cx)?;
                    cx.set(object, &key, item)?;
                }
                Ok(object.into())
            }
            fn ts_type(declarations: &mut Declarations) -> String {
                format!("Record<string, {}>", T::ts_type(declarations))
            }
        }
    )*};
}

maps!(HashMap, BTreeMap);

macro_rules! tuples {
    ($(($($name:ident $index:tt),*);)*) => {$(
        impl<$($name: FromJs),*> FromJs for ($($name,)*) {
            fn from_js(cx: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw> {
                let Some(array) = cx.as_array(value)? else {
                    return Err(expected(cx, "an instance of Array", value));
                };
                Ok(($({
                    let item = cx.index(array, $index)?;
                    $name::from_js(cx, item).map_err(|thrown| located(thrown, At::Index($index)))?
                },)*))
            }
            fn ts_type(declarations: &mut Declarations) -> String {
                let items: Vec<String> = vec![$($name::ts_type(declarations)),*];
                format!("[{}]", items.join(", "))
            }
        }

        impl<$($name: IntoJs),*> IntoJs for ($($name,)*) {
            fn into_js(self, cx: &mut Cx<'_>) -> Result<JsValue, Throw> {
                let values = [$(self.$index.into_js(cx)?),*];
                Ok(cx.array_of(&values)?.into())
            }
            fn ts_type(declarations: &mut Declarations) -> String {
                let items: Vec<String> = vec![$($name::ts_type(declarations)),*];
                format!("[{}]", items.join(", "))
            }
        }
    )*};
}

tuples! {
    (A 0, B 1);
    (A 0, B 1, C 2);
    (A 0, B 1, C 2, D 3);
    (A 0, B 1, C 2, D 3, E 4);
    (A 0, B 1, C 2, D 3, E 4, F 5);
    (A 0, B 1, C 2, D 3, E 4, F 5, G 6);
    (A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7);
}

/// A deep copy, as before handles: objects' own properties and arrays' elements.
impl FromJs for Value {
    fn from_js(cx: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw> {
        copy_out(cx, value, 0)
    }
    fn ts_type(_: &mut Declarations) -> String {
        "unknown".into()
    }
}

impl IntoJs for Value {
    fn into_js(self, cx: &mut Cx<'_>) -> Result<JsValue, Throw> {
        copy_in(cx, &self, 0)
    }
    fn ts_type(_: &mut Declarations) -> String {
        "unknown".into()
    }
}

const MAX_DEPTH: usize = 64;

fn copy_out(cx: &mut Cx<'_>, value: JsValue, depth: usize) -> Result<Value, Throw> {
    if depth > MAX_DEPTH {
        return Err(Throw::range_error("object nested too deeply or cyclic"));
    }
    Ok(match cx.kind(value)? {
        Kind::Undefined => Value::Undefined,
        Kind::Null => Value::Null,
        Kind::Boolean => Value::Boolean(cx.as_bool(value)?.unwrap_or(false)),
        Kind::Number => Value::Number(cx.as_number(value)?.unwrap_or(f64::NAN)),
        Kind::String => {
            let s = cx.as_string(value)?.expect("a string");
            Value::String(cx.units(s)?[..].into())
        }
        Kind::Function => Value::Function,
        Kind::Symbol => return Err(Throw::type_error("a symbol cannot be copied to the host")),
        Kind::BigInt => Value::BigInt(cx.as_bigint(value)?.unwrap_or_default()),
        Kind::Array => {
            let array = cx.as_array(value)?.expect("an array");
            let mut items = Vec::new();
            for i in 0..cx.len(array)? {
                let item = cx.index(array, i)?;
                items.push(copy_out(cx, item, depth + 1)?);
            }
            Value::Array(items)
        }
        Kind::Object => {
            let object = cx.as_object(value)?.expect("an object");
            let mut properties = Vec::new();
            for (key, item) in cx.entries(object)? {
                properties.push((key.encode_utf16().collect(), copy_out(cx, item, depth + 1)?));
            }
            Value::Object(properties)
        }
    })
}

fn copy_in(cx: &mut Cx<'_>, value: &Value, depth: usize) -> Result<JsValue, Throw> {
    if depth > MAX_DEPTH {
        return Err(Throw::range_error("object nested too deeply"));
    }
    Ok(match value {
        Value::Undefined => cx.undefined(),
        Value::Null => cx.null(),
        Value::Boolean(b) => cx.boolean(*b),
        Value::Number(n) => cx.number(*n),
        Value::BigInt(n) => cx.bigint(n.clone()),
        Value::String(units) => cx.string_from_units(units)?.into(),
        Value::Function => return Err(Throw::type_error("function values cannot cross executions")),
        Value::Array(items) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                values.push(copy_in(cx, item, depth + 1)?);
            }
            cx.array_of(&values)?.into()
        }
        Value::Object(properties) => {
            let object = cx.new_object()?;
            for (name, item) in properties {
                let item = copy_in(cx, item, depth + 1)?;
                cx.set(object, &String::from_utf16_lossy(name), item)?;
            }
            object.into()
        }
    })
}

thread_local! {
    /// Roots whose [Persistent] was dropped, for their runtime to free on its next turn.
    static DROPPED: RefCell<Vec<Root>> = const { RefCell::new(Vec::new()) };
}

/// The roots dropped on this thread that belong to the VM `vm` (see [Root::vm]).
pub fn take_dropped(vm: u32) -> Vec<Root> {
    DROPPED.with(|dropped| {
        let mut dropped = dropped.borrow_mut();
        let (mine, others) = dropped.drain(..).partition(|root: &Root| root.vm() == vm);
        *dropped = others;
        mine
    })
}

/// A value kept alive across turns, for as long as this lives: a callback to call when
/// an event fires, a cache. Made from an argument (`|f: Persistent<Function>|`) or with
/// [Persistent::new]; [Persistent::get] gives a handle in a later scope. It stays on the
/// thread of its runtime; dropping it frees the root at the runtime's next turn.
pub struct Persistent<T> {
    root: Root,
    kind: PhantomData<(T, *const ())>,
}

impl<T: FromJs + Into<JsValue>> Persistent<T> {
    pub fn new(cx: &mut Cx<'_>, value: T) -> Result<Self, Throw> {
        Ok(Persistent {
            root: cx.root(value)?,
            kind: PhantomData,
        })
    }

    /// The value, as a handle for `cx`'s scope.
    pub fn get(&self, cx: &mut Cx<'_>) -> Result<T, Throw> {
        let value = cx.rooted(self.root)?;
        T::from_js(cx, value)
    }
}

impl<T> Drop for Persistent<T> {
    fn drop(&mut self) {
        let root = self.root;
        // During thread teardown the queue may be gone, and so is the runtime.
        let _ = DROPPED.try_with(|dropped| dropped.borrow_mut().push(root));
    }
}

impl<T: FromJs + Into<JsValue>> FromJs for Persistent<T> {
    fn from_js(cx: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw> {
        let value = T::from_js(cx, value)?;
        Persistent::new(cx, value)
    }
    fn ts_type(declarations: &mut Declarations) -> String {
        T::ts_type(declarations)
    }
}

impl<T: FromJs + Into<JsValue>> IntoJs for &Persistent<T> {
    fn into_js(self, cx: &mut Cx<'_>) -> Result<JsValue, Throw> {
        cx.rooted(self.root)
    }
    fn ts_type(declarations: &mut Declarations) -> String {
        T::ts_type(declarations)
    }
}

/// A JavaScript function with its types: `Callback<fn(item: String, index: u32) -> bool>` is
/// `(item: string, index: number) => boolean`. It can be called any number of times, and
/// kept, as a [Persistent] is.
pub struct Callback<F> {
    function: Persistent<Function>,
    kind: PhantomData<F>,
}

/// The `fn` types a [Callback] takes.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not the type of a callback",
    note = "write `Callback<fn(A, B) -> R>`: up to eight parameters that are `IntoJs` and own what they hold (`String`, not `&str`), and a result that is `FromJs`"
)]
pub trait CallbackFn: 'static {
    type Args: IntoArgs;
    type Result: FromJs;
    /// The parameters' TypeScript types and the result's.
    #[doc(hidden)]
    fn types(declarations: &mut Declarations) -> (Vec<String>, String);
}

macro_rules! callback_types {
    ($(($($arg:ident),*);)*) => {$(
        impl<R: FromJs + 'static, $($arg: IntoJs + 'static),*> CallbackFn for fn($($arg),*) -> R {
            type Args = ($($arg,)*);
            type Result = R;
            fn types(declarations: &mut Declarations) -> (Vec<String>, String) {
                (vec![$($arg::ts_type(declarations)),*], R::ts_type(declarations))
            }
        }
    )*};
}

callback_types! {
    ();
    (A);
    (A, B);
    (A, B, C);
    (A, B, C, D);
    (A, B, C, D, E);
    (A, B, C, D, E, G);
    (A, B, C, D, E, G, H);
    (A, B, C, D, E, G, H, I);
}

impl<F: CallbackFn> Callback<F> {
    /// A function whose body is `body`, for JavaScript to call: as an arrow function, it is no
    /// constructor. Its arguments come as a tuple, converted as those of a host function are.
    pub fn new(
        cx: &mut Cx<'_>,
        body: impl Fn(&mut Cx<'_>, F::Args) -> Result<F::Result, Throw> + 'static,
    ) -> Result<Self, Throw>
    where
        F::Args: FromArgs,
        F::Result: IntoJs,
    {
        let function = cx.new_method("", F::Args::COUNT, move |cx, call| {
            let mut args = [cx.undefined(); 8];
            for (index, arg) in args.iter_mut().enumerate().take(F::Args::COUNT as usize) {
                *arg = cx.argument(call.args, index)?;
            }
            let args = F::Args::from_args(cx, &args)?;
            body(cx, args)?.into_js(cx)
        })?;
        Ok(Callback { function: Persistent::new(cx, function)?, kind: PhantomData })
    }

    /// Calls it with `args`, a tuple. What it throws is the error, and so is a result of
    /// another type. As with [Cx::call], handles made before are spent.
    pub fn call(&self, cx: &mut Cx<'_>, args: F::Args) -> Result<F::Result, Throw> {
        let args = args.into_args(cx)?;
        let (function, this) = (self.function.get(cx)?, cx.undefined());
        let result = cx.call(function, this, &args)?;
        F::Result::from_js(cx, result).map_err(|thrown| match thrown {
            Throw::Error { kind, message } if message.starts_with("must be") => {
                Throw::Error { kind, message: format!("The value the callback returned {message}") }
            }
            thrown => thrown,
        })
    }

    fn ts_type(declarations: &mut Declarations) -> String {
        let own = declarations.callbacks.iter().position(|(ty, _)| *ty == std::any::TypeId::of::<F>());
        let names = own.map_or(&[][..], |at| declarations.callbacks.remove(at).1);
        let (params, result) = F::types(declarations);
        let params: Vec<String> = params
            .iter()
            .enumerate()
            .map(|(index, ty)| match names.get(index) {
                Some(name) if !name.is_empty() => format!("{name}: {ty}"),
                _ => format!("arg{index}: {ty}"),
            })
            .collect();
        format!("({}) => {result}", params.join(", "))
    }
}

impl<F: CallbackFn> FromJs for Callback<F> {
    fn from_js(cx: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw> {
        Ok(Callback { function: Persistent::from_js(cx, value)?, kind: PhantomData })
    }
    fn ts_type(declarations: &mut Declarations) -> String {
        Self::ts_type(declarations)
    }
}

/// The function itself.
impl<F: CallbackFn> IntoJs for &Callback<F> {
    fn into_js(self, cx: &mut Cx<'_>) -> Result<JsValue, Throw> {
        (&self.function).into_js(cx)
    }
    fn ts_type(declarations: &mut Declarations) -> String {
        Callback::<F>::ts_type(declarations)
    }
}

impl<F: CallbackFn> IntoJs for Callback<F> {
    fn into_js(self, cx: &mut Cx<'_>) -> Result<JsValue, Throw> {
        (&self).into_js(cx)
    }
    fn ts_type(declarations: &mut Declarations) -> String {
        Self::ts_type(declarations)
    }
}

/// Typed property access on objects (and any value with properties):
/// `user.get::<f64>(cx, "id")?`.
pub trait ObjectExt: Into<JsValue> + Copy {
    /// `self[name]`, converted.
    fn get<T: FromJs>(self, cx: &mut Cx<'_>, name: &str) -> Result<T, Throw> {
        let value = cx.get(self, name)?;
        T::from_js(cx, value).map_err(|thrown| located(thrown, At::Property(name.to_string())))
    }

    /// `self[name] = value`.
    fn set<V: IntoJs>(self, cx: &mut Cx<'_>, name: &str, value: V) -> Result<(), Throw> {
        let value = value.into_js(cx)?;
        cx.set(self, name, value)
    }
}

impl ObjectExt for Object {}
impl ObjectExt for JsValue {}
impl ObjectExt for Array {}
impl ObjectExt for Function {}

/// Typed element access on arrays: `rows.get::<Row>(cx, 0)?`, `rows.iter::<Row>(cx)`.
pub trait ArrayExt: Copy {
    fn len(self, cx: &mut Cx<'_>) -> Result<usize, Throw>;
    /// `self[index]`, converted.
    fn at<T: FromJs>(self, cx: &mut Cx<'_>, index: usize) -> Result<T, Throw>;
    fn push<V: IntoJs>(self, cx: &mut Cx<'_>, value: V) -> Result<(), Throw>;
    /// The elements as handles, for a loop whose body needs the `cx`: nothing behind
    /// them is copied.
    fn values(self, cx: &mut Cx<'_>) -> Result<Vec<JsValue>, Throw>;
    /// The elements, converted one by one as the iterator goes: none is copied before
    /// it is reached.
    fn iter<'c, 'cx, T: FromJs>(self, cx: &'c mut Cx<'cx>) -> Elements<'c, 'cx, T>;
}

impl ArrayExt for Array {
    fn len(self, cx: &mut Cx<'_>) -> Result<usize, Throw> {
        cx.len(self)
    }

    fn at<T: FromJs>(self, cx: &mut Cx<'_>, index: usize) -> Result<T, Throw> {
        let value = cx.index(self, index)?;
        T::from_js(cx, value).map_err(|thrown| located(thrown, At::Index(index)))
    }

    fn push<V: IntoJs>(self, cx: &mut Cx<'_>, value: V) -> Result<(), Throw> {
        let value = value.into_js(cx)?;
        cx.push(self, value)
    }

    fn values(self, cx: &mut Cx<'_>) -> Result<Vec<JsValue>, Throw> {
        (0..cx.len(self)?).map(|index| cx.index(self, index)).collect()
    }

    fn iter<'c, 'cx, T: FromJs>(self, cx: &'c mut Cx<'cx>) -> Elements<'c, 'cx, T> {
        Elements {
            cx,
            array: self,
            next: 0,
            kind: PhantomData,
        }
    }
}

/// See [ArrayExt::iter].
pub struct Elements<'c, 'cx, T> {
    cx: &'c mut Cx<'cx>,
    array: Array,
    next: usize,
    kind: PhantomData<fn() -> T>,
}

impl<T: FromJs> Iterator for Elements<'_, '_, T> {
    type Item = Result<T, Throw>;

    fn next(&mut self) -> Option<Self::Item> {
        // The length is read each time: a conversion runs no JavaScript, but stays honest.
        match self.cx.len(self.array) {
            Ok(len) if self.next >= len => None,
            Ok(_) => {
                let index = self.next;
                self.next += 1;
                Some(self.array.at(self.cx, index))
            }
            Err(thrown) => {
                self.next = usize::MAX;
                Some(Err(thrown))
            }
        }
    }
}

type HostCall = dyn Fn(&mut Cx<'_>, &[JsValue]) -> Result<JsValue, Throw>;
type AsyncCallback = dyn for<'r> Fn(&mut Cx<'_>, &[JsValue], RawResolver<'r>) -> Result<(), Throw>;

enum Call {
    Sync(Box<HostCall>),
    Async(Box<AsyncCallback>),
}

/// A host function ready to register (see [Module::functions]): what `#[vela::function]`
/// makes, or [Export::new].
pub struct Export {
    name: String,
    call: Call,
    /// The parameters' names, for the declaration and errors; `arg0`, ... when empty.
    names: &'static [&'static str],
    doc: &'static str,
    signature: Signature,
    /// Left out of the declaration: a class's members, which its class declares.
    hidden: bool,
    /// The last parameter may be left out, or takes the arguments that remain.
    optional: bool,
    rest: bool,
}

/// What makes an export's types: its parameters' and its result's.
#[derive(Clone, Copy)]
struct Signature {
    types: fn(&mut Declarations) -> (Vec<String>, String),
    /// The parameter names of the [Callback]s among them.
    callbacks: fn() -> Vec<CallbackNames>,
}

impl Signature {
    fn types(self, declarations: &mut Declarations) -> (Vec<String>, String) {
        declarations.with_callbacks((self.callbacks)(), self.types)
    }
}

/// An export once registered, its types known.
struct Registered {
    call: Call,
    names: &'static [&'static str],
    doc: &'static str,
    /// The parameters' TypeScript types and the result's: for an async export, what its
    /// promise settles with.
    params: Vec<String>,
    result: String,
    /// What made them, run again for the declaration: a class registered after this
    /// export may name a type it mentions (`Module::class_as`).
    signature: Signature,
    hidden: bool,
    optional: bool,
    rest: bool,
}

/// A constant of a module: made by a hidden export, once, when the module is first run.
struct Constant {
    name: String,
    export: String,
    doc: &'static str,
    signature: Signature,
}

/// `args` with those from `fixed` on in an array.
fn gather(cx: &mut Cx<'_>, args: &[JsValue], fixed: usize) -> Result<Vec<JsValue>, Throw> {
    let rest = cx.array_of(args.get(fixed..).unwrap_or_default())?;
    let mut out: Vec<JsValue> = args.iter().take(fixed).copied().collect();
    while out.len() < fixed {
        out.push(cx.undefined());
    }
    out.push(rest.into());
    Ok(out)
}

impl Export {
    /// `callback` (see [HostFn]) as export `name`.
    pub fn new<M, F: HostFn<M>>(name: impl Into<String>, callback: F) -> Export {
        let call: Box<HostCall> = Box::new(move |cx, args| callback.call(cx, args));
        Export {
            name: name.into(),
            call: Call::Sync(call),
            names: &[],
            doc: "",
            signature: Signature { types: F::signature, callbacks: Vec::new },
            hidden: false,
            optional: false,
            rest: false,
        }
    }

    /// An async export (see [AsyncHostFn]).
    pub fn new_async<M, F: AsyncHostFn<M>>(name: impl Into<String>, callback: F) -> Export {
        let call: Box<AsyncCallback> = Box::new(move |cx, args, resolver| callback.call(cx, args, resolver));
        Export {
            name: name.into(),
            call: Call::Async(call),
            names: &[],
            doc: "",
            signature: Signature { types: F::signature, callbacks: Vec::new },
            hidden: false,
            optional: false,
            rest: false,
        }
    }

    /// Names the parameters, for the declaration and for errors.
    pub fn params(mut self, names: &'static [&'static str]) -> Export {
        self.names = names;
        self
    }

    /// A doc comment for the declaration.
    pub fn doc(mut self, doc: &'static str) -> Export {
        self.doc = doc;
        self
    }

    #[doc(hidden)]
    pub fn callbacks(mut self, names: fn() -> Vec<CallbackNames>) -> Export {
        self.signature.callbacks = names;
        self
    }

    #[doc(hidden)]
    pub fn last_parameter(mut self, optional: bool, rest: bool) -> Export {
        self.optional = optional;
        self.rest = rest;
        self
    }

    fn hidden(mut self) -> Export {
        self.hidden = true;
        self
    }
}

/// `thrown`, with argument `argN` called by its name.
fn rename_argument(thrown: Throw, names: &[&str]) -> Throw {
    let Throw::Error { kind, message } = thrown else {
        return thrown;
    };
    let message = match message.strip_prefix("The \"arg") {
        Some(rest) => {
            let digits = rest.chars().take_while(char::is_ascii_digit).count();
            match rest[..digits].parse::<usize>().ok().and_then(|index| names.get(index)) {
                Some(name) => format!("The \"{name}{}", &rest[digits..]),
                None => message,
            }
        }
        None => message,
    };
    Throw::Error { kind, message }
}

/// Makes a promise's settlement in the heap, on the loop's thread.
pub type Settler = Box<dyn FnOnce(&mut Cx<'_>) -> Result<JsValue, Throw> + Send>;

/// Work for the worker pool: runs off the loop's thread, and gives what settles a promise.
pub type Task = Box<dyn FnOnce() -> Settler + Send>;

/// What a [Resolver] sends the loop's thread, for the run it was made in.
pub enum Completion {
    /// Settle the promise in `slot`.
    Settle(Slot, Settler),
    /// Run a task on the worker threads, then settle the promise in `slot` with its result.
    Spawn(Slot, Threads, Task),
    /// Poll the future in this slot of the futures ([Registry::poll_future]).
    Poll(Slot),
    /// Resume an I/O operation on its owning loop.
    Resume(Slot, Box<dyn FnOnce() + Send>),
}

/// A host promise: its slot in the heap's table, in the run that made it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub run: u32,
    pub index: u32,
}

/// What the loop's thread shares with resolvers and interrupters, on other threads too.
/// Nothing locks: completions go through a channel the loop only ever drains with
/// `try_recv` (std's unbounded channel is a lock-free list then), and the loop sleeps
/// in `vela_sys::poller`, woken by its `Waker`.
struct Shared {
    sender: Sender<Completion>,
    /// The thread that made the registry, which runs its loop: the registry holds
    /// callbacks that are not `Send`, so it stays there.
    waker: LoopWaker,
    interrupt: AtomicBool,
    pools: Pools,
    /// Resolvers' work goes to `pools` at once: see [Registry::run_work].
    runs_work: AtomicBool,
}

pub struct Registry {
    modules: BTreeMap<String, BTreeMap<String, u32>>,
    exports: Vec<Registered>,
    /// Each module's classes.
    classes: BTreeMap<String, Vec<ClassInfo>>,
    /// Each module's constants, in the order they were given.
    constants: BTreeMap<String, Vec<Constant>>,
    /// The interfaces the exports' types name.
    declarations: Declarations,
    shared: Shared,
    interrupt_check: Option<Box<dyn Fn() -> bool>>,
    receiver: Receiver<Completion>,
    /// Futures of async host functions.
    futures: RefCell<Futures>,
    /// Counts runs, so that a completion from an earlier one is told apart.
    run: std::cell::Cell<u32>,
    /// Modules given as source text ([Registry::add_source]), by name.
    texts: BTreeMap<String, (Cow<'static, str>, SourceFacts)>,
}

impl Default for Registry {
    fn default() -> Self {
        let (sender, receiver) = channel();
        Self {
            modules: BTreeMap::new(),
            exports: Vec::new(),
            classes: BTreeMap::new(),
            constants: BTreeMap::new(),
            declarations: Declarations::default(),
            shared: Shared {
                sender,
                waker: LoopWaker::current(),
                interrupt: AtomicBool::new(false),
                pools: Pools::default(),
                runs_work: AtomicBool::new(false),
            },
            interrupt_check: None,
            receiver,
            futures: RefCell::default(),
            run: std::cell::Cell::new(0),
            texts: BTreeMap::new(),
        }
    }
}

/// A resolver before it knows what its promise settles with.
pub struct RawResolver<'a> {
    shared: &'a Shared,
    slot: Slot,
    futures: &'a RefCell<Futures>,
}

impl RawResolver<'_> {
    /// Settles the promise with what `future` gives, polling it on the loop's thread.
    pub fn spawn_local(self, future: impl Future<Output = LocalSettler> + 'static) {
        let mut futures = self.futures.borrow_mut();
        let index = match futures.free.pop() {
            Some(index) => index,
            None => {
                futures.items.push(None);
                (futures.items.len() - 1) as u32
            }
        };
        let waker = Waker::from(Arc::new(FutureWaker {
            future: Slot {
                run: self.slot.run,
                index,
            },
            sender: self.shared.sender.clone(),
            loop_waker: self.shared.waker.clone(),
        }));
        futures.items[index as usize] = Some(Pending {
            promise: self.slot,
            future: Box::pin(future),
            waker: waker.clone(),
        });
        // Its first poll, at the loop's next poll phase.
        waker.wake();
    }
}

/// What settles a host promise on the loop's thread.
pub type LocalSettler = Box<dyn FnOnce(&mut Cx<'_>) -> Result<JsValue, Throw>>;

/// The futures of async host functions, polled on the loop's thread.
#[derive(Default)]
pub struct Futures {
    items: Vec<Option<Pending>>,
    free: Vec<u32>,
}

/// A future and the promise it settles.
struct Pending {
    promise: Slot,
    future: Pin<Box<dyn Future<Output = LocalSettler>>>,
    waker: Waker,
}

/// Wakes a future: asks the loop's thread to poll it. The only shared ownership in the
/// runtime: wakers are `Arc`s by the standard library's design, and can be woken from
/// any thread.
struct FutureWaker {
    /// The future's slot in [Futures], in its run.
    future: Slot,
    sender: Sender<Completion>,
    loop_waker: LoopWaker,
}

impl Wake for FutureWaker {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let _ = self.sender.send(Completion::Poll(self.future));
        self.loop_waker.wake();
    }
}

/// Settles the promise an async host function returned, once, with an `R`. `Send`: it
/// can move to a thread that borrows the runtime (a scoped one). Dropping it unsettled
/// rejects the promise, so that nothing waits for it forever.
pub struct Resolver<'a, R> {
    shared: &'a Shared,
    slot: Slot,
    settled: bool,
    result: PhantomData<fn(R)>,
}

impl<'a, R: IntoJs + Send + 'static> Resolver<'a, R> {
    pub fn resolve(self, value: R) {
        self.settle(Ok::<R, Throw>(value));
    }

    /// Rejects the promise with an `Error` of `message`.
    pub fn reject(self, message: impl Into<String>) {
        let message = message.into();
        self.send_settler(Box::new(move |_| Err(Throw::error(message))));
    }

    /// Fulfils the promise with the value, or rejects it with the error (as an `Err`
    /// result of a host function throws).
    pub fn settle<E: Into<HostError> + Send + 'static>(self, outcome: Result<R, E>) {
        self.send_settler(settler(outcome));
    }

    /// Runs `work`, which may wait as long as it likes, on a thread of the pool, and settles
    /// the promise with what it returns.
    pub fn spawn_blocking<E: Into<HostError> + Send + 'static>(
        self,
        work: impl FnOnce() -> Result<R, E> + Send + 'static,
    ) {
        self.spawn(Threads::Many, Box::new(move || settler(work())));
    }

    /// [Self::spawn_blocking] for work that ends by itself, as reading a file does: on the few
    /// threads that libuv has for it ([uv_threads]).
    pub fn spawn_work<E: Into<HostError> + Send + 'static>(self, work: impl FnOnce() -> Result<R, E> + Send + 'static) {
        self.spawn(Threads::Few, Box::new(move || settler(work())));
    }

    fn spawn(mut self, threads: Threads, task: Task) {
        if self.shared.runs_work.load(Ordering::Relaxed) {
            // At once, as libuv does: the threads work while the program goes on.
            self.shared.pools.submit(threads, self.background_task(task));
        } else {
            self.send(Completion::Spawn(self.slot, threads, task));
        }
    }

    /// Run blocking work on the pool and transfer its result to the loop before
    /// assigning thread-local handles or converting the result to JavaScript.
    pub fn spawn_blocking_map<T: Send + 'static>(
        self,
        threads: Threads,
        work: impl FnOnce() -> T + Send + 'static,
        finish: impl FnOnce(T) -> R + Send + 'static,
    ) {
        let task: Task = Box::new(move || {
            let result = work();
            Box::new(move |cx| finish(result).into_js(cx))
        });
        self.spawn(threads, task);
    }

    /// Detaches this resolver from the current turn's lifetime so an I/O reactor or
    /// callback thread can settle the promise later without occupying a worker thread.
    pub fn detached(mut self) -> DetachedResolver<R> {
        self.settled = true;
        DetachedResolver {
            sender: self.shared.sender.clone(),
            waker: self.shared.waker.clone(),
            slot: self.slot,
            settled: false,
            result: PhantomData,
        }
    }

    fn send_settler(mut self, settle: Settler) {
        self.send(Completion::Settle(self.slot, settle));
    }
}

/// An owned [Resolver] that outlives the host call and settles its promise from any thread.
pub struct DetachedResolver<R> {
    sender: Sender<Completion>,
    waker: LoopWaker,
    slot: Slot,
    settled: bool,
    result: PhantomData<fn(R)>,
}

impl<R: IntoJs + Send + 'static> DetachedResolver<R> {
    /// A one-shot notification for a reactor. Only the loop may run the continuation,
    /// and only while the run that owns this promise is current.
    pub fn on_ready(self, resume: impl FnOnce(Self) + Send + 'static) -> Box<dyn FnOnce() + Send> {
        Box::new(move || {
            let sender = self.sender.clone();
            let waker = self.waker.clone();
            let ready = Completion::Resume(self.slot, Box::new(move || resume(self)));
            if sender.send(ready).is_ok() {
                waker.wake();
            }
        })
    }

    pub fn resolve(self, value: R) {
        self.settle(Ok::<R, Throw>(value));
    }

    pub fn reject(self, message: impl Into<String>) {
        let message = message.into();
        self.send_settler(Box::new(move |_| Err(Throw::error(message))));
    }

    pub fn settle<E: Into<HostError> + Send + 'static>(self, outcome: Result<R, E>) {
        self.send_settler(settler(outcome));
    }

    fn send_settler(mut self, settle: Settler) {
        self.settled = true;
        if self.sender.send(Completion::Settle(self.slot, settle)).is_ok() {
            self.waker.wake();
        }
    }
}

impl<R> Drop for DetachedResolver<R> {
    fn drop(&mut self) {
        if !self.settled {
            let settle: Settler =
                Box::new(|_| Err(Throw::error("the host dropped the promise's resolver without settling it")));
            if self.sender.send(Completion::Settle(self.slot, settle)).is_ok() {
                self.waker.wake();
            }
        }
    }
}

impl<R> Resolver<'_, R> {
    fn send(&mut self, completion: Completion) {
        self.settled = true;
        // The receiver lives in the registry, which outlives every resolver.
        let _ = self.shared.sender.send(completion);
        self.shared.waker.wake();
    }
}

fn settler<R: IntoJs + Send + 'static, E: Into<HostError> + Send + 'static>(outcome: Result<R, E>) -> Settler {
    Box::new(move |cx| match outcome {
        Ok(value) => value.into_js(cx),
        Err(error) => Err(error.into().0),
    })
}

impl<R> Drop for Resolver<'_, R> {
    fn drop(&mut self) {
        if !self.settled {
            let settle: Settler =
                Box::new(|_| Err(Throw::error("the host dropped the promise's resolver without settling it")));
            self.send(Completion::Settle(self.slot, settle));
        }
    }
}

impl<R> Resolver<'_, R> {
    /// A task that can outlive the current turn (or the interactive session).
    /// Keep only the completion channel, never a borrow of the runtime.
    pub fn background_task(mut self, task: Task) -> Work {
        let sender = self.shared.sender.clone();
        let waker = self.shared.waker.clone();
        let slot = self.slot;
        self.settled = true;
        Box::new(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(task))
                .unwrap_or_else(|_| Box::new(|_| Err(Throw::error("background task panicked"))));
            if sender.send(Completion::Settle(slot, result)).is_ok() {
                waker.wake();
            }
        })
    }
}

/// A finished pool task: settles its promise.
pub fn settle_task(resolver: Resolver<'_, ()>, settle: Settler) {
    let mut resolver = resolver;
    resolver.send(Completion::Settle(resolver.slot, settle));
}

/// Stops a run from another thread: see [Registry::interrupter].
#[derive(Clone, Copy)]
pub struct Interrupter<'a> {
    shared: &'a Shared,
}

impl Interrupter<'_> {
    /// Asks the run to stop. Running JavaScript notices within a few thousand steps, a
    /// loop waiting for a timer or the host at once; the run fails with
    /// `RunError::Interrupted`.
    pub fn interrupt(&self) {
        self.shared.interrupt.store(true, Ordering::Relaxed);
        self.shared.waker.wake();
    }
}

pub struct Module<'a> {
    names: &'a mut BTreeMap<String, u32>,
    exports: &'a mut Vec<Registered>,
    declarations: &'a mut Declarations,
    classes: &'a mut Vec<ClassInfo>,
    constants: &'a mut Vec<Constant>,
}

#[derive(Debug)]
pub struct RegistrationError(String);

impl std::fmt::Display for RegistrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RegistrationError {}

impl Registry {
    pub fn module(&mut self, name: impl Into<String>) -> Module<'_> {
        let name = name.into();
        Module {
            names: self.modules.entry(name.clone()).or_default(),
            exports: &mut self.exports,
            declarations: &mut self.declarations,
            classes: self.classes.entry(name.clone()).or_default(),
            constants: self.constants.entry(name).or_default(),
        }
    }

    /// A handle that stops the run in progress, from any thread borrowing the registry.
    pub fn interrupter(&self) -> Interrupter<'_> {
        Interrupter { shared: &self.shared }
    }

    /// An optional nonblocking check on the VM thread at instruction budget
    /// checkpoints. The callback must not reenter JavaScript.
    pub fn set_interrupt_check(&mut self, check: impl Fn() -> bool + 'static) {
        self.interrupt_check = Some(Box::new(check));
    }

    /// The module of export `id`.
    pub fn module_of(&self, id: u32) -> Option<&str> {
        self.modules.iter().find(|(_, exports)| exports.values().any(|export| *export == id)).map(|(name, _)| name.as_str())
    }

    /// Whether an interrupt was asked for since [Registry::clear_interrupt].
    pub fn interrupt_requested(&self) -> bool {
        self.shared.interrupt.load(Ordering::Relaxed) || STOPPED.load(Ordering::Relaxed)
    }

    pub fn clear_interrupt(&self) {
        self.shared.interrupt.store(false, Ordering::Relaxed);
    }

    /// Whether threads of the registry's own do the work of its resolvers, from when it is
    /// asked for; else [Completion::Spawn] gives it to who runs the loop. Without them, what
    /// is not begun is dropped. What it was before.
    pub fn run_work(&self, own: bool) -> bool {
        if !own {
            self.shared.pools.abandon();
        }
        self.shared.runs_work.swap(own, Ordering::Relaxed)
    }

    /// Has the registry's threads do `work`.
    pub fn submit(&self, threads: Threads, work: Work) {
        self.shared.pools.submit(threads, work);
    }

    /// The next completion a resolver sent, without waiting.
    pub fn try_completion(&self) -> Option<Completion> {
        self.receiver.try_recv().ok()
    }

    /// Starts a new run: completions for earlier ones are no longer current, and their
    /// futures are dropped.
    pub fn next_run(&self) {
        self.run.set(self.run.get().wrapping_add(1));
        let futures = std::mem::take(&mut *self.futures.borrow_mut());
        drop(futures);
    }

    /// Polls the future in slot `index` of the futures: what settles its promise, and
    /// which, once it is done.
    pub fn poll_future(&self, index: u32) -> Option<(Slot, LocalSettler)> {
        // Taken out while it runs: polling may start other futures.
        let mut pending = self.futures.borrow_mut().items.get_mut(index as usize)?.take()?;
        let mut context = Context::from_waker(&pending.waker);
        match pending.future.as_mut().poll(&mut context) {
            std::task::Poll::Ready(settle) => {
                self.futures.borrow_mut().free.push(index);
                Some((pending.promise, settle))
            }
            std::task::Poll::Pending => {
                self.futures.borrow_mut().items[index as usize] = Some(pending);
                None
            }
        }
    }

    /// Whether `completion` is for the current run.
    pub fn is_current(&self, completion: &Completion) -> bool {
        let (Completion::Settle(slot, _) | Completion::Spawn(slot, ..) | Completion::Poll(slot)
            | Completion::Resume(slot, _)) = completion;
        slot.run == self.run.get()
    }

    /// A resolver for the promise in `slot`, for a pool task's result.
    pub fn resolver(&self, slot: Slot) -> Resolver<'_, ()> {
        Resolver {
            shared: &self.shared,
            slot,
            settled: false,
            result: PhantomData,
        }
    }

    /// The names of the registered modules.
    pub fn names(&self) -> Vec<String> {
        self.modules.keys().cloned().collect()
    }

    /// Each module's exports by name, sorted, without the hidden ones (a class's members):
    /// what its namespace object (`import * as m`, `import("m")`) holds.
    pub fn exports(&self) -> std::collections::BTreeMap<String, Vec<String>> {
        self.modules
            .iter()
            .map(|(name, exports)| {
                let shown = exports
                    .iter()
                    .filter(|&(_, &id)| !self.exports[id as usize].hidden)
                    .map(|(export, _)| export.clone())
                    .collect();
                (name.clone(), shown)
            })
            .collect()
    }

    /// The modules an importer needs the prelude for: those with async functions (their
    /// promises are the prelude's) or whose types name `ArrayBuffer` or a typed array.
    pub fn prelude_modules(&self) -> BTreeSet<String> {
        let mut modules: BTreeSet<String> = self
            .modules
            .iter()
            .filter(|(_, exports)| {
                exports.values().any(|&id| {
                    let export = &self.exports[id as usize];
                    matches!(export.call, Call::Async(_))
                        || export.params.iter().chain([&export.result]).any(|ts| mentions_buffers(ts))
                })
            })
            .map(|(name, _)| name.clone())
            .collect();
        // A class's members are hidden exports of its module, covered above; its source
        // may name the types too. A module's class source replaces its text.
        for (name, (_, facts)) in &self.texts {
            if facts.buffers && !self.is_written(name) {
                modules.insert(name.clone());
            }
        }
        for name in self.classes.keys() {
            if self.is_written(name) && mentions_buffers(&self.written_source(name)) {
                modules.insert(name.clone());
            }
        }
        modules
    }

    /// Whether module `name` is TypeScript source over its host functions: one with classes
    /// or constants, which that source declares.
    fn is_written(&self, name: &str) -> bool {
        self.classes.get(name).is_some_and(|classes| !classes.is_empty())
            || self.constants.get(name).is_some_and(|constants| !constants.is_empty())
    }

    /// The modules that are TypeScript source, by name: those given as text, and those of
    /// [is_written](Self::is_written).
    /// Each with the fingerprint of its text. Built-in sources are borrowed (`&'static str`),
    /// so this copies no text.
    pub fn sources(&self) -> BTreeMap<String, (Cow<'static, str>, u64)> {
        let given = self.texts.iter().map(|(name, (text, facts))| (name.clone(), (text.clone(), facts.fingerprint)));
        let mut sources: BTreeMap<_, _> = given.collect();
        for name in self.classes.keys().filter(|name| self.is_written(name)) {
            let text = self.written_source(name);
            let fingerprint = SourceFacts::of(&text).fingerprint;
            sources.insert(name.clone(), (Cow::Owned(text), fingerprint));
        }
        sources
    }

    /// The source of module `name`: its exports, and its classes and constants declared
    /// over their hidden exports.
    fn written_source(&self, name: &str) -> String {
        let exports = &self.modules[name];
        let classes = self.classes.get(name).map(Vec::as_slice).unwrap_or_default();
        let mut hidden = Vec::new();
        let mut public = Vec::new();
        for (export, &id) in exports {
            if self.exports[id as usize].hidden {
                hidden.push(export.as_str());
            } else if is_identifier(export) {
                public.push(export.as_str());
            }
        }
        let mut source = String::new();
        writeln!(source, "import {{ {} }} from {};", hidden.join(", "), quote(name)).unwrap();
        if !public.is_empty() {
            writeln!(source, "export {{ {} }} from {};", public.join(", "), quote(name)).unwrap();
        }
        classes::bases(&mut source, classes);
        for class in classes {
            class.source(&mut source);
        }
        // After the classes: a constant may be an object of one.
        for constant in self.constants.get(name).into_iter().flatten() {
            writeln!(source, "export const {} = {}();", constant.name, constant.export).unwrap();
        }
        source
    }

    /// Module `name` as TypeScript (or JavaScript) source: compiled with the program that
    /// imports or requires it. It may import host modules, and other source modules by
    /// name. Node's built-in modules (`node:path`, ...) are given this way.
    pub fn add_source(&mut self, name: impl Into<String>, text: impl Into<Cow<'static, str>>) {
        let text = text.into();
        let facts = SourceFacts::of(&text);
        self.add_known_source(name, text, facts);
    }

    /// [add_source](Self::add_source) of a text whose `facts` are known, which is not read.
    pub fn add_known_source(&mut self, name: impl Into<String>, text: impl Into<Cow<'static, str>>, facts: SourceFacts) {
        self.texts.insert(name.into(), (text.into(), facts));
    }

    pub fn declaration(&self, name: &str) -> Option<String> {
        let exports = self.modules.get(name)?;
        // Types are named again now that every class has its registered name; what
        // they declare was added when they were registered.
        let mut scratch = Declarations {
            items: BTreeMap::new(),
            classes: self.declarations.classes.clone(),
            callbacks: Vec::new(),
        };
        let mut output = format!("declare module {} {{\n", quote(name));
        for text in self.declarations.items.values() {
            for line in text.lines() {
                let export = if line.starts_with("interface ") || line.starts_with("type ") { "export " } else { "" };
                writeln!(output, "  {export}{line}").unwrap();
            }
        }
        let classes = self.classes.get(name).map(Vec::as_slice).unwrap_or_default();
        classes::contracts(&mut output, classes, &mut scratch);
        for class in classes {
            class.declare(&mut output, &mut scratch);
        }
        for constant in self.constants.get(name).into_iter().flatten() {
            write_doc(&mut output, constant.doc, "  ");
            let (_, ty) = constant.signature.types(&mut scratch);
            writeln!(output, "  export const {}: {ty};", constant.name).unwrap();
        }
        for (index, (name, &id)) in exports.iter().enumerate() {
            let export = &self.exports[id as usize];
            if export.hidden {
                continue;
            }
            let (types, result) = export.signature.types(&mut scratch);
            let params: Vec<String> = types
                .iter()
                .enumerate()
                .map(|(i, ty)| {
                    let last = i + 1 == types.len();
                    let dots = if last && export.rest { "..." } else { "" };
                    let optional = if last && export.optional { "?" } else { "" };
                    match export.names.get(i) {
                        Some(name) => format!("{dots}{name}{optional}: {ty}"),
                        None => format!("{dots}arg{i}{optional}: {ty}"),
                    }
                })
                .collect();
            write_doc(&mut output, export.doc, "  ");
            let result = match export.call {
                Call::Sync(_) => result,
                Call::Async(_) => format!("Promise<{result}>"),
            };
            let params = params.join(", ");
            if classes::validate_binding(name).is_ok() {
                writeln!(output, "  export function {name}({params}): {result};").unwrap();
            } else {
                // No name for a declaration: `delete`, `a-b`.
                writeln!(output, "  function __vela_{index}({params}): {result};").unwrap();
                writeln!(output, "  export {{ __vela_{index} as {} }};", quote(name)).unwrap();
            }
        }
        output.push_str("}\n");
        Some(output)
    }
}

/// `doc` as a TSDoc comment, each line after `indent`.
fn write_doc(output: &mut String, doc: &str, indent: &str) {
    if doc.is_empty() {
        return;
    }
    let lines: Vec<&str> = doc.lines().map(str::trim).collect();
    match lines.as_slice() {
        [line] => writeln!(output, "{indent}/** {line} */").unwrap(),
        lines => {
            writeln!(output, "{indent}/**").unwrap();
            for line in lines {
                writeln!(output, "{indent} * {line}").unwrap();
            }
            writeln!(output, "{indent} */").unwrap();
        }
    }
}

/// Whether `text` is a plain JavaScript identifier.
fn is_identifier(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

fn quote(text: &str) -> String {
    let mut output = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' | '\\' => {
                output.push('\\');
                output.push(ch);
            }
            ch if ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}') => {
                write!(output, "\\u{:04x}", ch as u32).unwrap()
            }
            ch => output.push(ch),
        }
    }
    output.push('"');
    output
}

/// Argument `index` of `args`, converted: `undefined` when it was not passed.
pub fn argument<T: FromJs>(cx: &mut Cx<'_>, args: &[JsValue], index: usize) -> Result<T, Throw> {
    let value = args.get(index).copied().unwrap_or_else(|| cx.undefined());
    T::from_js(cx, value).map_err(|thrown| located(thrown, At::Argument(format!("arg{index}"))))
}

/// Argument `index` as `&str` for `f`, decoded on the stack when short.
pub fn with_str_argument<R>(
    cx: &mut Cx<'_>,
    args: &[JsValue],
    index: usize,
    f: impl FnOnce(&str) -> R,
) -> Result<R, Throw> {
    let value = args.get(index).copied().unwrap_or_else(|| cx.undefined());
    let Some(string) = cx.as_string(value)? else {
        return Err(located(expected(cx, "of type string", value), At::Argument(format!("arg{index}"))));
    };
    cx.with_str(string, f)?.ok_or_else(|| {
        Throw::type_error(format!("The \"arg{index}\" argument must be a string without lone surrogates"))
    })
}

/// A Rust function JavaScript can call: `Fn(A, B, ...) -> R` with up to eight arguments
/// that are [FromJs] and a result that is [IntoJs]; optionally `&mut Cx` first, for
/// handles; or `&str` first, read in place. `M` only tells the forms apart.
pub trait HostFn<M>: 'static {
    fn call(&self, cx: &mut Cx<'_>, args: &[JsValue]) -> Result<JsValue, Throw>;
    /// The parameters' TypeScript types and the result's.
    fn signature(declarations: &mut Declarations) -> (Vec<String>, String);
}

/// An async host function: `Fn(A, B, ..., Resolver<R>)`, which settles the promise its
/// caller gets through the [Resolver] (now, from another thread, or on the pool).
pub trait AsyncHostFn<M>: 'static {
    fn call(&self, cx: &mut Cx<'_>, args: &[JsValue], resolver: RawResolver<'_>) -> Result<(), Throw>;
    fn signature(declarations: &mut Declarations) -> (Vec<String>, String);
}

/// Marks [HostFn]s that take `&mut Cx` first.
pub struct WithCx;
/// Marks [HostFn]s that take `&str` first.
pub struct WithStr;
/// Marks [AsyncHostFn]s that return a future.
pub struct FutureFn;
/// Marks [AsyncHostFn]s that are a pair: what is asked first, which may throw or call
/// JavaScript, and the function, which has its resolver only when nothing was thrown.
pub struct Checked;

/// What settles a promise with `future`'s output, once it is ready.
async fn settled<R: IntoJs + 'static>(future: impl Future<Output = R>) -> LocalSettler {
    let value = future.await;
    Box::new(move |cx| value.into_js(cx))
}

fn typed<'a, R>(raw: RawResolver<'a>) -> Resolver<'a, R> {
    Resolver {
        shared: raw.shared,
        slot: raw.slot,
        settled: false,
        result: PhantomData,
    }
}

macro_rules! host_fns {
    ($(($($arg:ident $index:tt),*);)*) => {$(
        impl<F, R, $($arg),*> HostFn<fn($($arg,)*) -> R> for F
        where
            F: Fn($($arg),*) -> R + 'static,
            R: IntoJs,
            $($arg: FromJs,)*
        {
            #[allow(unused_variables, non_snake_case)]
            fn call(&self, cx: &mut Cx<'_>, args: &[JsValue]) -> Result<JsValue, Throw> {
                $(let $arg = argument::<$arg>(cx, args, $index)?;)*
                self($($arg),*).into_js(cx)
            }
            #[allow(unused_variables)]
            fn signature(declarations: &mut Declarations) -> (Vec<String>, String) {
                (vec![$($arg::ts_type(declarations)),*], R::ts_type(declarations))
            }
        }

        impl<F, R, $($arg),*> HostFn<(WithCx, fn($($arg,)*) -> R)> for F
        where
            F: Fn(&mut Cx<'_>, $($arg),*) -> R + 'static,
            R: IntoJs,
            $($arg: FromJs,)*
        {
            #[allow(unused_variables, non_snake_case)]
            fn call(&self, cx: &mut Cx<'_>, args: &[JsValue]) -> Result<JsValue, Throw> {
                $(let $arg = argument::<$arg>(cx, args, $index)?;)*
                self(cx, $($arg),*).into_js(cx)
            }
            #[allow(unused_variables)]
            fn signature(declarations: &mut Declarations) -> (Vec<String>, String) {
                (vec![$($arg::ts_type(declarations)),*], R::ts_type(declarations))
            }
        }

        impl<F, R, $($arg),*> HostFn<(WithStr, fn($($arg,)*) -> R)> for F
        where
            F: Fn(&str, $($arg),*) -> R + 'static,
            R: IntoJs,
            $($arg: FromJs,)*
        {
            #[allow(non_snake_case)]
            fn call(&self, cx: &mut Cx<'_>, args: &[JsValue]) -> Result<JsValue, Throw> {
                $(let $arg = argument::<$arg>(cx, args, $index + 1)?;)*
                let result = with_str_argument(cx, args, 0, |text| self(text, $($arg),*))?;
                result.into_js(cx)
            }
            fn signature(declarations: &mut Declarations) -> (Vec<String>, String) {
                (vec!["string".to_string(), $($arg::ts_type(declarations)),*], R::ts_type(declarations))
            }
        }

        impl<F, R, $($arg),*> AsyncHostFn<fn($($arg,)*) -> R> for F
        where
            F: for<'r> Fn($($arg,)* Resolver<'r, R>) + 'static,
            R: IntoJs + Send + 'static,
            $($arg: FromJs,)*
        {
            #[allow(unused_variables, non_snake_case)]
            fn call(&self, cx: &mut Cx<'_>, args: &[JsValue], resolver: RawResolver<'_>) -> Result<(), Throw> {
                $(let $arg = argument::<$arg>(cx, args, $index)?;)*
                self($($arg,)* typed(resolver));
                Ok(())
            }
            #[allow(unused_variables)]
            fn signature(declarations: &mut Declarations) -> (Vec<String>, String) {
                (vec![$($arg::ts_type(declarations)),*], R::ts_type(declarations))
            }
        }

        impl<K, F, R, $($arg),*> AsyncHostFn<(Checked, fn($($arg,)*) -> R)> for (K, F)
        where
            K: Fn(&mut Cx<'_>, $(&$arg),*) -> Result<(), Throw> + 'static,
            F: for<'r> Fn($($arg,)* Resolver<'r, R>) + 'static,
            R: IntoJs + Send + 'static,
            $($arg: FromJs,)*
        {
            #[allow(unused_variables, non_snake_case)]
            fn call(&self, cx: &mut Cx<'_>, args: &[JsValue], resolver: RawResolver<'_>) -> Result<(), Throw> {
                $(let $arg = argument::<$arg>(cx, args, $index)?;)*
                (self.0)(cx, $(&$arg),*)?;
                (self.1)($($arg,)* typed(resolver));
                Ok(())
            }
            #[allow(unused_variables)]
            fn signature(declarations: &mut Declarations) -> (Vec<String>, String) {
                (vec![$($arg::ts_type(declarations)),*], R::ts_type(declarations))
            }
        }

        impl<F, Fut, R, $($arg),*> AsyncHostFn<(FutureFn, fn($($arg,)*) -> Fut)> for F
        where
            F: Fn($($arg),*) -> Fut + 'static,
            Fut: Future<Output = R> + 'static,
            R: IntoJs + 'static,
            $($arg: FromJs,)*
        {
            #[allow(unused_variables, non_snake_case)]
            fn call(&self, cx: &mut Cx<'_>, args: &[JsValue], resolver: RawResolver<'_>) -> Result<(), Throw> {
                $(let $arg = argument::<$arg>(cx, args, $index)?;)*
                resolver.spawn_local(settled(self($($arg),*)));
                Ok(())
            }
            #[allow(unused_variables)]
            fn signature(declarations: &mut Declarations) -> (Vec<String>, String) {
                (vec![$($arg::ts_type(declarations)),*], R::ts_type(declarations))
            }
        }

        impl<F, Fut, R, $($arg),*> AsyncHostFn<(FutureFn, WithCx, fn($($arg,)*) -> Fut)> for F
        where
            F: Fn(&mut Cx<'_>, $($arg),*) -> Fut + 'static,
            Fut: Future<Output = R> + 'static,
            R: IntoJs + 'static,
            $($arg: FromJs,)*
        {
            #[allow(unused_variables, non_snake_case)]
            fn call(&self, cx: &mut Cx<'_>, args: &[JsValue], resolver: RawResolver<'_>) -> Result<(), Throw> {
                $(let $arg = argument::<$arg>(cx, args, $index)?;)*
                resolver.spawn_local(settled(self(cx, $($arg),*)));
                Ok(())
            }
            #[allow(unused_variables)]
            fn signature(declarations: &mut Declarations) -> (Vec<String>, String) {
                (vec![$($arg::ts_type(declarations)),*], R::ts_type(declarations))
            }
        }

        impl<F, R, $($arg),*> AsyncHostFn<(WithCx, fn($($arg,)*) -> R)> for F
        where
            F: for<'r> Fn(&mut Cx<'_>, $($arg,)* Resolver<'r, R>) -> Result<(), Throw> + 'static,
            R: IntoJs + Send + 'static,
            $($arg: FromJs,)*
        {
            #[allow(unused_variables, non_snake_case)]
            fn call(&self, cx: &mut Cx<'_>, args: &[JsValue], resolver: RawResolver<'_>) -> Result<(), Throw> {
                $(let $arg = argument::<$arg>(cx, args, $index)?;)*
                self(cx, $($arg,)* typed(resolver))
            }
            #[allow(unused_variables)]
            fn signature(declarations: &mut Declarations) -> (Vec<String>, String) {
                (vec![$($arg::ts_type(declarations)),*], R::ts_type(declarations))
            }
        }

        impl<F, R, $($arg),*> AsyncHostFn<(WithStr, fn($($arg,)*) -> R)> for F
        where
            F: for<'r> Fn(&str, $($arg,)* Resolver<'r, R>) + 'static,
            R: IntoJs + Send + 'static,
            $($arg: FromJs,)*
        {
            #[allow(non_snake_case)]
            fn call(&self, cx: &mut Cx<'_>, args: &[JsValue], resolver: RawResolver<'_>) -> Result<(), Throw> {
                $(let $arg = argument::<$arg>(cx, args, $index + 1)?;)*
                let resolver = typed(resolver);
                with_str_argument(cx, args, 0, move |text| self(text, $($arg,)* resolver))
            }
            fn signature(declarations: &mut Declarations) -> (Vec<String>, String) {
                (vec!["string".to_string(), $($arg::ts_type(declarations)),*], R::ts_type(declarations))
            }
        }
    )*};
}

host_fns! {
    ();
    (A 0);
    (A 0, B 1);
    (A 0, B 1, C 2);
    (A 0, B 1, C 2, D 3);
    (A 0, B 1, C 2, D 3, E 4);
    (A 0, B 1, C 2, D 3, E 4, G 5);
    (A 0, B 1, C 2, D 3, E 4, G 5, H 6);
    (A 0, B 1, C 2, D 3, E 4, G 5, H 6, I 7);
}

/// Arguments for a call into JavaScript: a tuple of [IntoJs] values, `()` for none.
pub trait IntoArgs {
    fn into_args(self, cx: &mut Cx<'_>) -> Result<Vec<JsValue>, Throw>;
}

/// The arguments of a call from JavaScript: a tuple of [FromJs] types.
pub trait FromArgs: Sized {
    const COUNT: u32;
    fn from_args(cx: &mut Cx<'_>, args: &[JsValue]) -> Result<Self, Throw>;
}

macro_rules! into_args {
    ($(($($arg:ident $index:tt),*);)*) => {$(
        impl<$($arg: FromJs),*> FromArgs for ($($arg,)*) {
            const COUNT: u32 = 0 $(+ { let _ = $index; 1 })*;
            #[allow(unused_variables, clippy::unused_unit)]
            fn from_args(cx: &mut Cx<'_>, args: &[JsValue]) -> Result<Self, Throw> {
                Ok(($(argument::<$arg>(cx, args, $index)?,)*))
            }
        }

        impl<$($arg: IntoJs),*> IntoArgs for ($($arg,)*) {
            #[allow(unused_variables)]
            fn into_args(self, cx: &mut Cx<'_>) -> Result<Vec<JsValue>, Throw> {
                Ok(vec![$(self.$index.into_js(cx)?),*])
            }
        }
    )*};
}

into_args! {
    ();
    (A 0);
    (A 0, B 1);
    (A 0, B 1, C 2);
    (A 0, B 1, C 2, D 3);
    (A 0, B 1, C 2, D 3, E 4);
    (A 0, B 1, C 2, D 3, E 4, G 5);
    (A 0, B 1, C 2, D 3, E 4, G 5, H 6);
    (A 0, B 1, C 2, D 3, E 4, G 5, H 6, I 7);
}

impl Module<'_> {
    /// Registers `callback` as export `name`: see [HostFn] for the functions it takes.
    /// Its arguments convert as their types say (a wrong one throws a `TypeError` naming
    /// it), missing ones are `undefined`, extra ones are ignored, and an `Err` result
    /// throws.
    pub fn function<M>(&mut self, name: impl Into<String>, callback: impl HostFn<M>) -> Result<&mut Self, RegistrationError> {
        self.add(Export::new(name, callback))
    }

    /// Registers an async export: its caller gets a promise, which `callback` settles
    /// through the [Resolver] it gets last, now or later. The promise keeps the event loop
    /// running until it is settled.
    pub fn async_function<M>(
        &mut self,
        name: impl Into<String>,
        callback: impl AsyncHostFn<M>,
    ) -> Result<&mut Self, RegistrationError> {
        self.add(Export::new_async(name, callback))
    }

    /// Registers exports: `#[vela::function]`s listed with `vela::functions![a, b]`.
    pub fn functions(&mut self, exports: impl IntoIterator<Item = Export>) -> Result<&mut Self, RegistrationError> {
        for export in exports {
            self.add(export)?;
        }
        Ok(self)
    }

    /// Registers a constant: `export` takes nothing, and is called once, when the module
    /// is first run, for the value of `export const`.
    pub fn constant(&mut self, export: Export) -> Result<&mut Self, RegistrationError> {
        let name = export.name.clone();
        classes::validate_binding(&name)?;
        if self.names.contains_key(&name) || self.classes.iter().any(|class| class.declares(&name)) {
            return Err(RegistrationError(format!("host export {name} already registered")));
        }
        let constant = Constant {
            export: format!("${name}$const"),
            doc: export.doc,
            signature: export.signature,
            name,
        };
        self.add(Export { name: constant.export.clone(), ..export }.hidden())?;
        self.constants.push(constant);
        Ok(self)
    }

    /// Registers one export.
    pub fn add(&mut self, export: Export) -> Result<&mut Self, RegistrationError> {
        if self.constants.iter().any(|constant| constant.name == export.name) {
            return Err(RegistrationError(format!("host constant {} already registered", export.name)));
        }
        let (params, result) = export.signature.types(self.declarations);
        let names = export.names;
        let fixed = params.len().saturating_sub(1);
        let call = match export.call {
            Call::Sync(call) if export.rest => Call::Sync(Box::new(move |cx, args| {
                let args = gather(cx, args, fixed)?;
                call(cx, &args)
            })),
            Call::Async(call) if export.rest => Call::Async(Box::new(move |cx, args, resolver| {
                let args = gather(cx, args, fixed)?;
                call(cx, &args, resolver)
            })),
            call => call,
        };
        let call = match call {
            Call::Sync(call) if !names.is_empty() => {
                let call: Box<HostCall> = Box::new(move |cx, args| call(cx, args).map_err(|thrown| rename_argument(thrown, names)));
                Call::Sync(call)
            }
            Call::Async(call) if !names.is_empty() => {
                let call: Box<AsyncCallback> =
                    Box::new(move |cx, args, resolver| call(cx, args, resolver).map_err(|thrown| rename_argument(thrown, names)));
                Call::Async(call)
            }
            call => call,
        };
        let registered = Registered {
            call,
            names,
            doc: export.doc,
            params,
            result,
            signature: export.signature,
            hidden: export.hidden,
            optional: export.optional,
            rest: export.rest,
        };
        match self.names.entry(export.name) {
            std::collections::btree_map::Entry::Occupied(entry) => Err(RegistrationError(format!(
                "host export {} already registered",
                entry.key()
            ))),
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(self.exports.len() as u32);
                self.exports.push(registered);
                Ok(self)
            }
        }
    }
}

/// A Rust type whose values JavaScript holds as objects of a class: what
/// `#[vela::class]` implements. Each object carries its value; the value is dropped when
/// the object is collected.
pub trait HostClass: Any + Sized {
    /// The class's name in JavaScript.
    const NAME: &'static str;
    /// Its doc comment, for the declaration.
    const DOC: &'static str = "";
    #[doc(hidden)]
    fn fields() -> Vec<Member> { Vec::new() }
}

/// A class's constructor, methods and accessors: what `#[vela::methods]` implements.
pub trait Methods: HostClass {
    fn members() -> Vec<Member>;
    #[doc(hidden)]
    fn contracts() -> Vec<__class::Contract> { Vec::new() }
}

mod classes;
mod facts;
mod pool;
pub use classes::{Member, MemberKind};
pub use pool::{Pool, Pools, Threads, Work, set_uv_threads, uv_threads};
use classes::ClassInfo;
pub use facts::SourceFacts;
use facts::mentions_buffers;

/// Support for the code `#[vela::class]` and `#[vela::methods]` generate.
#[doc(hidden)]
pub mod __class {
    pub use super::classes::{Contract, ContractMethod};
    use super::*;

    /// Takes out the `T` that `value` (`this`, or an argument) carries.
    pub fn take<T: HostClass>(cx: &mut Cx<'_>, value: JsValue) -> Result<Box<T>, Throw> {
        cx.take_hosted::<T>(value).map_err(|unhosted| match unhosted {
            Unhosted::Missing => Throw::type_error("Illegal invocation"),
            Unhosted::InUse => Throw::type_error(format!(
                "this {} is already in use by the call: pass another one",
                T::NAME
            )),
        })
    }

    pub fn put<T: HostClass>(cx: &mut Cx<'_>, value: JsValue, hosted: Box<T>) {
        cx.put_hosted(value, hosted);
    }

    /// Makes the new object (`this` in the constructor) carry `value`.
    pub fn construct<T: HostClass, C: Constructed<T>>(cx: &mut Cx<'_>, this: JsValue, value: C) -> Result<(), Throw> {
        let value = value.constructed()?;
        cx.attach(this, value)
    }

    /// What a constructor may return: the value, or a result of it.
    pub trait Constructed<T> {
        fn constructed(self) -> Result<T, Throw>;
    }

    impl<T: HostClass> Constructed<T> for T {
        fn constructed(self) -> Result<T, Throw> {
            Ok(self)
        }
    }

    impl<T: HostClass, E: Into<HostError>> Constructed<T> for Result<T, E> {
        fn constructed(self) -> Result<T, Throw> {
            self.map_err(|error| error.into().0)
        }
    }

    /// An argument that must be an object of class `T`, borrowed for the call.
    pub struct Instance<T>(pub JsValue, PhantomData<fn() -> T>);

    impl<T: HostClass> FromJs for Instance<T> {
        fn from_js(cx: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw> {
            if cx.hosts::<T>(value) {
                Ok(Instance(value, PhantomData))
            } else {
                Err(expected(cx, &format!("an instance of {}", T::NAME), value))
            }
        }
        fn ts_type(declarations: &mut Declarations) -> String {
            declarations.class_name::<T>()
        }
    }

    /// The TypeScript name of class `T`: what it was registered as.
    pub fn ts_name<T: HostClass>(declarations: &mut Declarations) -> String {
        declarations.class_name::<T>()
    }

    /// A class's object made for a `T` a host function returns.
    pub fn into_js<T: HostClass>(value: T, cx: &mut Cx<'_>) -> Result<JsValue, Throw> {
        Ok(cx.new_hosted(value)?.value())
    }
}

impl Host for Registry {
    fn resolve(&self, module: &str, export: &str) -> Option<u32> {
        self.modules.get(module)?.get(export).copied()
    }

    fn call(&self, id: u32, cx: &mut Cx<'_>, args: &[JsValue]) -> Result<JsValue, Throw> {
        match &self.exports[id as usize].call {
            Call::Sync(call) => call(cx, args),
            Call::Async(_) => Err(Throw::error("an async export called synchronously")),
        }
    }

    fn is_async(&self, id: u32) -> bool {
        matches!(self.exports[id as usize].call, Call::Async(_))
    }

    fn call_async(&self, id: u32, cx: &mut Cx<'_>, args: &[JsValue], slot: u32) -> Result<(), Throw> {
        match &self.exports[id as usize].call {
            Call::Async(call) => call(
                cx,
                args,
                RawResolver {
                    shared: &self.shared,
                    slot: Slot {
                        run: self.run.get(),
                        index: slot,
                    },
                    futures: &self.futures,
                },
            ),
            Call::Sync(_) => Err(Throw::error("not an async export")),
        }
    }

    fn interrupted(&self) -> bool {
        self.interrupt_requested() || WATCH.get().stops() || self.interrupt_check.as_ref().is_some_and(|check| check())
    }

    fn asked(&self) -> bool {
        REQUESTS.get().is_some_and(|requests| (requests.asked)())
    }

    fn attend(&self, cx: &mut Cx<'_>) -> Result<(), vela_vm::RunError> {
        REQUESTS.get().map_or(Ok(()), |requests| (requests.attend)(self, cx))
    }
}
