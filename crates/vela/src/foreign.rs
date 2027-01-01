//! C functions as JavaScript ones: `load` of `vela:foreign`, which the modules that `vela build` makes of
//! a `.d.ts` call. The arguments are checked and made C's here; the call is machine code of its own
//! ([vela_jit::Functions]).

use std::cell::OnceCell;
use std::ffi::{CStr, CString};
use std::rc::Rc;
use vela_host::{At, coded_error, expected, located};
use vela_host::{Cx, ElementKind, ErrorKind, FromJs, Invocation, JsValue, Object, Registry, Throw};
use vela_ir::ffi::{Element, Signature, Type};
use crate::linked_marker;
use vela_jit::{Archive, Functions};
use vela_sys::library::in_process;
use vela_vm::{BigInt, Quick};

/// Where the code made ahead of time is once the runtime has it.
pub(crate) type Calls = Rc<OnceCell<Rc<Archive>>>;

/// What JavaScript has of a C pointer: an object that carries it.
struct Pointer {
    address: u64,
    /// The type it points to, the same one for all functions of a module: another module's type of that
    /// name is another library's.
    to: Rc<str>,
}

/// A parameter or a result as it is converted.
enum Passed {
    /// Anything but a pointer.
    Plain(Type),
    Pointer { to: Rc<str>, nullable: bool },
}

struct Converted {
    parameters: Vec<(String, Passed)>,
    result: Passed,
}

/// The pointer types of a module.
#[derive(Default)]
struct Names(Vec<Rc<str>>);

impl Names {
    fn passed(&mut self, of: Type) -> Passed {
        let Type::Pointer { to, nullable } = of else { return Passed::Plain(of) };
        let known = self.0.iter().find(|name| ***name == *to).cloned();
        let to = known.unwrap_or_else(|| {
            let name: Rc<str> = to.into();
            self.0.push(name.clone());
            name
        });
        Passed::Pointer { to, nullable }
    }
}

fn kind(of: Element) -> ElementKind {
    match of {
        Element::I8 => ElementKind::Int8,
        Element::U8 => ElementKind::Uint8,
        Element::U8Clamped => ElementKind::Uint8Clamped,
        Element::I16 => ElementKind::Int16,
        Element::U16 => ElementKind::Uint16,
        Element::I32 => ElementKind::Int32,
        Element::U32 => ElementKind::Uint32,
        Element::I64 => ElementKind::BigInt64,
        Element::U64 => ElementKind::BigUint64,
        Element::F32 => ElementKind::Float32,
        Element::F64 => ElementKind::Float64,
    }
}

fn is_null(cx: &Cx<'_>, value: JsValue) -> Result<bool, Throw> {
    Ok(cx.kind(value)? == vela_host::Kind::Null)
}

/// `value` as a 64-bit integer that is a `bigint` in JavaScript.
fn wide<T: TryFrom<BigInt> + std::fmt::Display>(cx: &mut Cx<'_>, value: JsValue, least: T, most: T) -> Result<T, Throw> {
    let given = BigInt::from_js(cx, value)?;
    T::try_from(given.clone()).map_err(|_| Throw::range_error(format!("must be >= {least}n and <= {most}n. Received {given}n")))
}

/// `value` as the word that C gets, but for a typed array, whose place is asked for last. A text is kept
/// in `texts`.
fn word(cx: &mut Cx<'_>, of: &Passed, value: JsValue, texts: &mut Vec<CString>) -> Result<u64, Throw> {
    let of = match of {
        Passed::Plain(of) => of,
        Passed::Pointer { to, nullable } => {
            if *nullable && is_null(cx, value)? {
                return Ok(0);
            }
            return match cx.hosted::<Pointer>(value) {
                Some(pointer) if Rc::ptr_eq(&pointer.to, to) => Ok(pointer.address),
                _ => Err(expected(cx, &format!("a Ptr<'{to}'>{}", or_null(*nullable)), value)),
            };
        }
    };
    Ok(match of {
        Type::Void => 0,
        Type::Bool => bool::from_js(cx, value)?.into(),
        Type::I8 => i8::from_js(cx, value)? as u64,
        Type::U8 => u8::from_js(cx, value)?.into(),
        Type::I16 => i16::from_js(cx, value)? as u64,
        Type::U16 => u16::from_js(cx, value)?.into(),
        Type::I32 => i32::from_js(cx, value)? as u64,
        Type::U32 => u32::from_js(cx, value)?.into(),
        Type::I64 => wide(cx, value, i64::MIN, i64::MAX)? as u64,
        Type::U64 => wide(cx, value, u64::MIN, u64::MAX)?,
        Type::Isize => isize::from_js(cx, value)? as u64,
        Type::Usize => usize::from_js(cx, value)? as u64,
        Type::F32 => (f64::from_js(cx, value)? as f32).to_bits().into(),
        Type::F64 => f64::from_js(cx, value)?.to_bits(),
        Type::Text { nullable } => {
            if *nullable && is_null(cx, value)? {
                return Ok(0);
            }
            let Some(text) = cx.as_string(value)? else {
                return Err(expected(cx, if *nullable { "of type string or null" } else { "of type string" }, value));
            };
            let text = CString::new(cx.to_rust_string(text)?).map_err(|_| Throw::type_error("must be a string without null bytes"))?;
            // Its bytes stay where they are when `texts` grows.
            let start = text.as_ptr() as u64;
            texts.push(text);
            start
        }
        Type::View { element, nullable } => {
            if *nullable && is_null(cx, value)? {
                return Ok(0);
            }
            let kind = kind(*element);
            if cx.as_view(value)?.and_then(|view| view.kind) != Some(kind) {
                return Err(expected(cx, &format!("an instance of {}{}", kind.name(), or_null(*nullable)), value));
            }
            0
        }
        Type::Pointer { .. } => unreachable!("`Names::passed` takes them out"),
    })
}

fn or_null(nullable: bool) -> &'static str {
    if nullable { " or null" } else { "" }
}

/// Where the elements of typed array `value` are; 0 for what is none, which `word` let through as null.
fn place(cx: &mut Cx<'_>, value: JsValue) -> Result<u64, Throw> {
    let Some(view) = cx.as_view(value)? else { return Ok(0) };
    let bytes = cx.bytes_mut(view.buffer)?;
    Ok(bytes.get_mut(view.offset..).map_or(0, |bytes| bytes.as_mut_ptr() as u64))
}

/// An integer that C gave as a number, unless a number may not have it exactly.
fn safe(cx: &mut Cx<'_>, whole: f64) -> Result<JsValue, Throw> {
    const SAFE: f64 = 9_007_199_254_740_991.0;
    if whole.abs() > SAFE { Err(Throw::range_error(Quick::SAID_TOO_LARGE)) } else { Ok(cx.number(whole)) }
}

/// What C gave, as JavaScript has it.
///
/// # Safety
///
/// `word` is the result of a function whose result is `of`: a text ends with a zero.
unsafe fn result(cx: &mut Cx<'_>, of: &Passed, word: u64, name: &str) -> Result<JsValue, Throw> {
    let null = |cx: &mut Cx<'_>, nullable: bool| {
        if nullable { Ok(cx.null()) } else { Err(Throw::type_error(format!("{name} returned a null pointer, which its type does not say"))) }
    };
    let of = match of {
        Passed::Plain(of) => of,
        Passed::Pointer { nullable, .. } if word == 0 => return null(cx, *nullable),
        Passed::Pointer { to, .. } => return Ok(cx.new_hosted(Pointer { address: word, to: to.clone() })?.value()),
    };
    match of {
        Type::Void | Type::View { .. } => Ok(cx.undefined()),
        // C's own is one byte, 0 or 1.
        Type::Bool => Ok(cx.boolean(word != 0)),
        Type::I8 | Type::I16 | Type::I32 | Type::Isize => safe(cx, word as i64 as f64),
        Type::U8 | Type::U16 | Type::U32 | Type::Usize => safe(cx, word as f64),
        Type::I64 => Ok(cx.bigint_from(word as i64)),
        Type::U64 => Ok(cx.bigint(word.into())),
        Type::F32 => Ok(cx.number(f32::from_bits(word as u32).into())),
        Type::F64 => Ok(cx.number(f64::from_bits(word))),
        Type::Text { nullable } if word == 0 => null(cx, *nullable),
        Type::Text { .. } => {
            // SAFETY: the caller's.
            let text = unsafe { CStr::from_ptr(word as *const std::ffi::c_char) };
            Ok(cx.string(&text.to_string_lossy())?.value())
        }
        Type::Pointer { .. } => unreachable!("`Names::passed` takes them out"),
    }
}

/// Function `at` of `functions`, called from JavaScript.
fn call(cx: &mut Cx<'_>, functions: &Functions, at: usize, name: &str, converted: &Converted, call: &Invocation) -> Result<JsValue, Throw> {
    /// Most functions have no more parameters, and need no memory for them.
    const FEW: usize = 8;
    let (mut few, mut many) = ([0; FEW], Vec::new());
    let count = converted.parameters.len();
    let words = if count <= FEW {
        &mut few[..count]
    } else {
        many.resize(count, 0);
        &mut many[..]
    };
    let mut texts = Vec::new();
    let given = |cx: &Cx<'_>, index: usize| call.args.get(index).map_or_else(|| Ok(cx.undefined()), |handle| cx.handle_at(handle));
    for (index, (name, of)) in converted.parameters.iter().enumerate() {
        let value = given(cx, index)?;
        words[index] = word(cx, of, value, &mut texts).map_err(|thrown| located(thrown, At::Argument(name.clone())))?;
    }
    // Nothing is made in the heap from here on, so that they stay in place.
    for (index, (_, of)) in converted.parameters.iter().enumerate() {
        if let Passed::Plain(Type::View { .. }) = of {
            let value = given(cx, index)?;
            words[index] = place(cx, value)?;
        }
    }
    // SAFETY: the words are of the parameters' types, and what they point to is there until the call
    // is over. That the function is what its signature says, `load` was told.
    let word = unsafe { functions.call(at, words) };
    // SAFETY: as above. The result may point into a text that was passed, so they go after it is read.
    let result = unsafe { result(cx, &converted.result, word, name) };
    drop(texts);
    result
}

/// An object with the functions of a C library, whose `signatures` are JSON: from this
/// executable if the one called `name` is linked into it, else from the file at `path`.
fn load(cx: &mut Cx<'_>, path: &str, signatures: &str, name: Option<&str>, archive: Option<&Archive>) -> Result<Object, Throw> {
    #[cfg(feature = "node")]
    {
        let nothing = cx.undefined();
        vela_node::permission::check_addon(cx, nothing)?;
    }
    let signatures: Vec<Signature> = serde_json::from_str(signatures).map_err(|error| Throw::type_error(format!("not C signatures: {error}")))?;
    // SAFETY: `vela build` had the C compiler check the signatures against the library's header.
    let functions = unsafe {
        if name.is_some_and(|name| in_process(&linked_marker(name)).is_some()) { Functions::linked(&signatures, archive) } else { Functions::load(path, &signatures, archive) }
    }
    .map_err(|why| coded_error(cx, ErrorKind::Error, &why, "ERR_DLOPEN_FAILED"))?;
    let functions = Rc::new(functions);
    let class = cx.new_object()?;
    cx.set_class::<Pointer>(class)?;
    let exports = cx.new_object()?;
    let mut names = Names::default();
    for (at, signature) in signatures.into_iter().enumerate() {
        let Signature { name, parameters, result, .. } = signature;
        let converted = Converted {
            parameters: parameters.into_iter().map(|parameter| (parameter.name, names.passed(parameter.of))).collect(),
            result: names.passed(result),
        };
        let (functions, own) = (functions.clone(), name.clone());
        let length = converted.parameters.len() as u32;
        // SAFETY: the body keeps `functions`. A C function has no way to call JavaScript: none is given one.
        let quick = unsafe { functions.quick(at) };
        let function = cx.new_quick_method(&name, length, quick, move |cx, invocation| call(cx, &functions, at, &own, &converted, &invocation))?;
        cx.set(exports, &name, function)?;
    }
    Ok(exports)
}

/// Adds `vela:foreign`.
pub(crate) fn register(host: &mut Registry, calls: Calls) {
    host.module("vela:foreign")
        .function("load", move |cx: &mut Cx, path: String, signatures: String, name: Option<String>| load(cx, &path, &signatures, name.as_deref(), calls.get().map(|archive| &**archive)).map(|exports| exports.value()))
        .expect("vela:foreign registers once");
}
