//! Native modules: Rust functions JavaScript imports, with their TypeScript declarations.
//!
//! A host function is a plain Rust function or closure. Its arguments convert from
//! JavaScript with [FromJs] and its result to JavaScript with [IntoJs], which also name
//! the TypeScript types for the module's declaration. An `Err` result throws (see
//! [IntoJs] for `Result`). Big values need not be copied: take a handle ([Object],
//! [Array], [Function], [JsString]) and read what you need through the [Cx], or keep a
//! value across turns with [Persistent].

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::Thread;
pub use vela_vm::api::ErrorKind;
pub use vela_vm::{Array, Cx, Function, JsString, JsValue, Kind, Object, Root, Throw, Value};
use vela_vm::{Host, with_utf8};

/// Named TypeScript declarations a module's types need (interfaces, from `#[derive(Js)]`),
/// by name.
#[derive(Default)]
pub struct Declarations {
    items: BTreeMap<String, String>,
}

impl Declarations {
    /// Adds the declaration of `name` once: `declare` makes it when it is not there yet.
    pub fn add(&mut self, name: &str, declare: impl FnOnce(&mut Declarations) -> String) {
        if !self.items.contains_key(name) {
            // Placed first, so that a recursive type does not declare itself again.
            self.items.insert(name.to_string(), String::new());
            let text = declare(self);
            self.items.insert(name.to_string(), text);
        }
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

/// How a value is shown in a conversion error, as Node shows it.
pub fn describe(cx: &mut Cx<'_>, value: JsValue) -> String {
    match cx.kind(value) {
        Ok(Kind::Undefined) => "undefined".into(),
        Ok(Kind::Null) => "null".into(),
        Ok(Kind::Boolean) => format!("type boolean ({})", cx.as_bool(value).ok().flatten().unwrap_or(false)),
        Ok(Kind::Number) => {
            let n = cx.as_number(value).ok().flatten().unwrap_or(f64::NAN);
            format!("type number ({})", vela_vm::number_text(n))
        }
        Ok(Kind::String) => {
            let text = cx
                .as_string(value)
                .ok()
                .flatten()
                .and_then(|s| cx.to_rust_string(s).ok())
                .unwrap_or_default();
            let shown: String = text.chars().take(25).collect();
            let more = if shown.len() < text.len() { "..." } else { "" };
            format!("type string ('{shown}'{more})")
        }
        Ok(Kind::Symbol) => "type symbol".into(),
        Ok(Kind::Array) => "an instance of Array".into(),
        Ok(Kind::Function) => "function".into(),
        Ok(Kind::Object) => "an instance of Object".into(),
        Err(_) => "a stale handle".into(),
    }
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

/// `undefined` or `null` is `None`; `None` is `undefined`.
impl<T: FromJs> FromJs for Option<T> {
    fn from_js(cx: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw> {
        match cx.kind(value)? {
            Kind::Undefined | Kind::Null => Ok(None),
            _ => T::from_js(cx, value).map(Some),
        }
    }
    fn ts_type(declarations: &mut Declarations) -> String {
        format!("{} | undefined | null", T::ts_type(declarations))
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
        format!("{} | undefined", T::ts_type(declarations))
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

fn wrap_type(ts: String) -> String {
    if ts.contains(' ') { format!("({ts})") } else { ts }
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
            Value::String(cx.units(s)?.into())
        }
        Kind::Function => Value::Function,
        Kind::Symbol => return Err(Throw::type_error("a symbol cannot be copied to the host")),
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

type Callback = dyn Fn(&mut Cx<'_>, &[JsValue]) -> Result<JsValue, Throw>;
type AsyncCallback = dyn for<'r> Fn(&mut Cx<'_>, &[JsValue], RawResolver<'r>) -> Result<(), Throw>;

enum Call {
    Sync(Box<Callback>),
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
    signature: fn(&mut Declarations) -> (Vec<String>, String),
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
}

impl Export {
    /// `callback` (see [HostFn]) as export `name`.
    pub fn new<M, F: HostFn<M>>(name: impl Into<String>, callback: F) -> Export {
        let call: Box<Callback> = Box::new(move |cx, args| callback.call(cx, args));
        Export {
            name: name.into(),
            call: Call::Sync(call),
            names: &[],
            doc: "",
            signature: F::signature,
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
            signature: F::signature,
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
    /// Run a task on the worker pool, then settle the promise in `slot` with its result.
    Spawn(Slot, Task),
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
/// with `park`, woken by `unpark`.
struct Shared {
    sender: Sender<Completion>,
    /// The thread that made the registry, which runs its loop: the registry holds
    /// callbacks that are not `Send`, so it stays there.
    waker: Thread,
    interrupt: AtomicBool,
}

pub struct Registry {
    modules: BTreeMap<String, BTreeMap<String, u32>>,
    exports: Vec<Registered>,
    /// The interfaces the exports' types name.
    declarations: Declarations,
    shared: Shared,
    receiver: Receiver<Completion>,
    /// Counts runs, so that a completion from an earlier one is told apart.
    run: std::cell::Cell<u32>,
}

impl Default for Registry {
    fn default() -> Self {
        let (sender, receiver) = channel();
        Self {
            modules: BTreeMap::new(),
            exports: Vec::new(),
            declarations: Declarations::default(),
            shared: Shared {
                sender,
                waker: std::thread::current(),
                interrupt: AtomicBool::new(false),
            },
            receiver,
            run: std::cell::Cell::new(0),
        }
    }
}

/// A resolver before it knows what its promise settles with.
pub struct RawResolver<'a> {
    shared: &'a Shared,
    slot: Slot,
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

    /// Runs `work` on the worker pool and settles the promise with what it returns.
    pub fn spawn_blocking<E: Into<HostError> + Send + 'static>(
        mut self,
        work: impl FnOnce() -> Result<R, E> + Send + 'static,
    ) {
        let task: Task = Box::new(move || settler(work()));
        self.send(Completion::Spawn(self.slot, task));
    }

    fn send_settler(mut self, settle: Settler) {
        self.send(Completion::Settle(self.slot, settle));
    }
}

impl<R> Resolver<'_, R> {
    fn send(&mut self, completion: Completion) {
        self.settled = true;
        // The receiver lives in the registry, which outlives every resolver.
        let _ = self.shared.sender.send(completion);
        self.shared.waker.unpark();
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
        self.shared.waker.unpark();
    }
}

pub struct Module<'a> {
    names: &'a mut BTreeMap<String, u32>,
    exports: &'a mut Vec<Registered>,
    declarations: &'a mut Declarations,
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
        Module {
            names: self.modules.entry(name.into()).or_default(),
            exports: &mut self.exports,
            declarations: &mut self.declarations,
        }
    }

    /// A handle that stops the run in progress, from any thread borrowing the registry.
    pub fn interrupter(&self) -> Interrupter<'_> {
        Interrupter { shared: &self.shared }
    }

    /// Whether an interrupt was asked for since [Registry::clear_interrupt].
    pub fn interrupt_requested(&self) -> bool {
        self.shared.interrupt.load(Ordering::Relaxed)
    }

    pub fn clear_interrupt(&self) {
        self.shared.interrupt.store(false, Ordering::Relaxed);
    }

    /// The next completion a resolver sent, without waiting.
    pub fn try_completion(&self) -> Option<Completion> {
        self.receiver.try_recv().ok()
    }

    /// Starts a new run: completions for earlier ones are no longer current.
    pub fn next_run(&self) {
        self.run.set(self.run.get().wrapping_add(1));
    }

    /// Whether `completion` is for the current run.
    pub fn is_current(&self, completion: &Completion) -> bool {
        let (Completion::Settle(slot, _) | Completion::Spawn(slot, _)) = completion;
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

    pub fn declaration(&self, name: &str) -> Option<String> {
        let exports = self.modules.get(name)?;
        let mut output = format!("declare module {} {{\n", quote(name));
        for text in self.declarations.items.values() {
            for line in text.lines() {
                writeln!(output, "  {line}").unwrap();
            }
        }
        for (index, (name, &id)) in exports.iter().enumerate() {
            let export = &self.exports[id as usize];
            let params: Vec<String> = export
                .params
                .iter()
                .enumerate()
                .map(|(i, ty)| match export.names.get(i) {
                    Some(name) => format!("{name}: {ty}"),
                    None => format!("arg{i}: {ty}"),
                })
                .collect();
            if !export.doc.is_empty() {
                let lines: Vec<&str> = export.doc.lines().map(str::trim).collect();
                match lines.as_slice() {
                    [line] => writeln!(output, "  /** {line} */").unwrap(),
                    lines => {
                        writeln!(output, "  /**").unwrap();
                        for line in lines {
                            writeln!(output, "   * {line}").unwrap();
                        }
                        writeln!(output, "   */").unwrap();
                    }
                }
            }
            let result = match export.call {
                Call::Sync(_) => export.result.clone(),
                Call::Async(_) => format!("Promise<{}>", export.result),
            };
            writeln!(output, "  function __vela_{index}({}): {result};", params.join(", ")).unwrap();
            writeln!(output, "  export {{ __vela_{index} as {} }};", quote(name)).unwrap();
        }
        output.push_str("}\n");
        Some(output)
    }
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
    let units = cx.units(string)?;
    with_utf8(units, f).ok_or_else(|| {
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

macro_rules! into_args {
    ($(($($arg:ident $index:tt),*);)*) => {$(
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

    /// Registers one export.
    pub fn add(&mut self, export: Export) -> Result<&mut Self, RegistrationError> {
        let (params, result) = (export.signature)(self.declarations);
        let names = export.names;
        let call = match export.call {
            Call::Sync(call) if !names.is_empty() => {
                let call: Box<Callback> = Box::new(move |cx, args| call(cx, args).map_err(|thrown| rename_argument(thrown, names)));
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
                },
            ),
            Call::Sync(_) => Err(Throw::error("not an async export")),
        }
    }

    fn interrupted(&self) -> bool {
        self.interrupt_requested()
    }
}
