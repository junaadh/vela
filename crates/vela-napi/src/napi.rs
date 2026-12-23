//! The Node-API functions, as `node_api.h` and `js_native_api.h` declare them, grouped as
//! Node's documentation groups them.

use crate::*;
use num_bigint::{BigInt, Sign};
use std::borrow::Cow;
use std::ffi::{CStr, c_char, c_void};
use vela_sys::region::Region;
use vela_vm::{ArrayBuffer, ElementKind, ViewInfo};

/// `NAPI_AUTO_LENGTH`: a NUL-terminated string.
const AUTO_LENGTH: usize = usize::MAX;

/// The bytes of a C string argument: `length` of them, or up to the NUL.
fn c_bytes<'a>(text: *const c_char, length: usize) -> Result<&'a [u8]> {
    if text.is_null() {
        return if length == 0 || length == AUTO_LENGTH { Ok(&[]) } else { Err(Fail::Status(NAPI_INVALID_ARG)) };
    }
    if length == AUTO_LENGTH {
        // SAFETY: the addon passes a NUL-terminated string.
        return Ok(unsafe { CStr::from_ptr(text) }.to_bytes());
    }
    if length > i32::MAX as usize {
        return Err(Fail::Status(NAPI_INVALID_ARG));
    }
    // SAFETY: the addon passes `length` readable bytes.
    Ok(unsafe { std::slice::from_raw_parts(text.cast::<u8>(), length) })
}

/// A UTF-8 C string argument, invalid sequences replaced as V8 does.
fn c_text<'a>(text: *const c_char, length: usize) -> Result<Cow<'a, str>> {
    Ok(vela_vm::utf8_text(c_bytes(text, length)?))
}

/// A NUL-terminated name, or `""` for none.
fn c_name(name: *const c_char) -> String {
    if name.is_null() {
        return String::new();
    }
    // SAFETY: the addon passes a NUL-terminated string.
    unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned()
}

fn status(status: napi_status) -> Fail {
    Fail::Status(status)
}

/// The value behind `value`, which must be an object (or array or function).
fn object_of(cx: &Cx<'_>, value: napi_value) -> Result<JsValue> {
    let value = from_napi(cx, value)?;
    match cx.kind(value)? {
        Kind::Object | Kind::Array | Kind::Function => Ok(value),
        _ => Err(status(NAPI_OBJECT_EXPECTED)),
    }
}

/// `object` as a property access takes it, Node's CHECK_TO_OBJECT: a primitive's wrapper,
/// and for `undefined` and `null` both V8's exception and a status that is not "pending".
#[inline]
pub(crate) fn object_in(env: &Env, cx: &mut Cx<'_>, object: napi_value) -> Result<Handle> {
    let object = handle_of(object)?;
    match to_object(env, cx, object) {
        Err(Fail::Thrown(thrown)) => {
            env.throw(cx, thrown);
            Err(status(NAPI_OBJECT_EXPECTED))
        }
        made => made,
    }
}

fn is_function(cx: &Cx<'_>, value: JsValue) -> Result<bool> {
    Ok(cx.kind(value)? == Kind::Function)
}

/// Writes a handle as a `napi_value` (no new handle).
fn write_handle(out: *mut napi_value, handle: Handle) -> Result<()> {
    write(out, (handle.0 as usize + 1) as napi_value)
}

fn new_string(cx: &mut Cx<'_>, text: &str, out: *mut napi_value) -> Result<()> {
    let string = cx.string(text)?;
    write(out, to_napi(cx, string)?)
}

// Errors.

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_last_error_info(env: napi_env, result: *mut *const napi_extended_error_info) -> napi_status {
    // SAFETY: a `napi_env` is an `Env` this crate made.
    let Some(env) = (unsafe { env.as_ref() }) else {
        return NAPI_INVALID_ARG;
    };
    match write(result, env.last_error()) {
        Ok(()) => NAPI_OK,
        Err(_) => NAPI_INVALID_ARG,
    }
}

fn make_error(env: &Env, cx: &mut Cx<'_>, class: Builtin, code: napi_value, msg: napi_value, result: *mut napi_value) -> Result<()> {
    let message = from_napi(cx, msg)?;
    if cx.kind(message)? != Kind::String {
        return Err(status(NAPI_STRING_EXPECTED));
    }
    if !code.is_null() {
        let code = from_napi(cx, code)?;
        if cx.kind(code)? != Kind::String {
            return Err(status(NAPI_STRING_EXPECTED));
        }
    }
    let msg = handle_of(msg)?;
    let error = construct_builtin(env, cx, class, &[msg])?;
    if !code.is_null() {
        let code = from_napi(cx, code)?;
        let error = cx.handle_at(error)?;
        cx.set(error, "code", code)?;
    }
    write_handle(result, error)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_error(env: napi_env, code: napi_value, msg: napi_value, result: *mut napi_value) -> napi_status {
    run(env, |env, cx| make_error(env, cx, Builtin::Error, code, msg, result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_type_error(env: napi_env, code: napi_value, msg: napi_value, result: *mut napi_value) -> napi_status {
    run(env, |env, cx| make_error(env, cx, Builtin::TypeError, code, msg, result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_range_error(env: napi_env, code: napi_value, msg: napi_value, result: *mut napi_value) -> napi_status {
    run(env, |env, cx| make_error(env, cx, Builtin::RangeError, code, msg, result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn node_api_create_syntax_error(env: napi_env, code: napi_value, msg: napi_value, result: *mut napi_value) -> napi_status {
    run(env, |env, cx| make_error(env, cx, Builtin::SyntaxError, code, msg, result))
}

/// Makes the error `class(msg)` with `code` the pending exception.
fn throw_new(env: &Env, cx: &mut Cx<'_>, class: Builtin, code: *const c_char, msg: *const c_char) -> Result<()> {
    if msg.is_null() {
        return Err(status(NAPI_INVALID_ARG));
    }
    let message = cx.string(&c_name(msg))?;
    let message = to_napi(cx, message)?;
    let code = if code.is_null() {
        std::ptr::null_mut()
    } else {
        let code = cx.string(&c_name(code))?;
        to_napi(cx, code)?
    };
    let mut error: napi_value = std::ptr::null_mut();
    make_error(env, cx, class, code, message, &mut error)?;
    let error = from_napi(cx, error)?;
    env.throw(cx, Throw::Value(error));
    Ok(())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_throw(env: napi_env, error: napi_value) -> napi_status {
    run(env, |env, cx| {
        let error = from_napi(cx, error)?;
        env.throw(cx, Throw::Value(error));
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_throw_error(env: napi_env, code: *const c_char, msg: *const c_char) -> napi_status {
    run(env, |env, cx| throw_new(env, cx, Builtin::Error, code, msg))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_throw_type_error(env: napi_env, code: *const c_char, msg: *const c_char) -> napi_status {
    run(env, |env, cx| throw_new(env, cx, Builtin::TypeError, code, msg))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_throw_range_error(env: napi_env, code: *const c_char, msg: *const c_char) -> napi_status {
    run(env, |env, cx| throw_new(env, cx, Builtin::RangeError, code, msg))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn node_api_throw_syntax_error(env: napi_env, code: *const c_char, msg: *const c_char) -> napi_status {
    run(env, |env, cx| throw_new(env, cx, Builtin::SyntaxError, code, msg))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_is_error(env: napi_env, value: napi_value, result: *mut bool) -> napi_status {
    run(env, |env, cx| {
        let value = handle_of(value)?;
        let class = builtin(env, cx, Builtin::Error)?;
        let (value, class) = (cx.handle_at(value)?, cx.handle_at(class)?);
        let is = matches!(cx.kind(value)?, Kind::Object | Kind::Array | Kind::Function) && cx.instance_of(value, class)?;
        write(result, is)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_is_exception_pending(env: napi_env, result: *mut bool) -> napi_status {
    run(env, |env, _| write(result, env.has_pending()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_and_clear_last_exception(env: napi_env, result: *mut napi_value) -> napi_status {
    run(env, |env, cx| {
        let value = match env.take_pending(cx)? {
            Some(value) => value,
            None => cx.undefined(),
        };
        write(result, to_napi(cx, value)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_fatal_error(location: *const c_char, location_len: usize, message: *const c_char, message_len: usize) -> ! {
    let location = c_text(location, location_len).unwrap_or_default();
    let message = c_text(message, message_len).unwrap_or_default();
    eprintln!("FATAL ERROR: {location} {message}");
    std::process::abort()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_fatal_exception(env: napi_env, error: napi_value) -> napi_status {
    // Node hands it to `uncaughtException`; Vela has none, so it is thrown where the addon
    // returns.
    run(env, |env, cx| {
        let error = from_napi(cx, error)?;
        env.throw(cx, Throw::Value(error));
        Ok(())
    })
}

// Object lifetime.

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_open_handle_scope(env: napi_env, result: *mut napi_handle_scope) -> napi_status {
    run(env, |_, cx| write(result, (cx.handles_len() + 1) as napi_handle_scope))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_close_handle_scope(env: napi_env, scope: napi_handle_scope) -> napi_status {
    run(env, |_, cx| {
        let start = (scope as usize).checked_sub(1).ok_or(status(NAPI_INVALID_ARG))?;
        if start > cx.handles_len() {
            return Err(status(NAPI_HANDLE_SCOPE_MISMATCH));
        }
        cx.close_handles(start);
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_open_escapable_handle_scope(env: napi_env, result: *mut napi_escapable_handle_scope) -> napi_status {
    // The scope's first slot is where an escaping value goes: below the scope.
    run(env, |_, cx| {
        let undefined = cx.undefined();
        let slot = cx.push_handle(undefined)?;
        write(result, (slot.0 as usize + 1) as napi_escapable_handle_scope)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_close_escapable_handle_scope(env: napi_env, scope: napi_escapable_handle_scope) -> napi_status {
    run(env, |env, cx| {
        let slot = (scope as usize).checked_sub(1).ok_or(status(NAPI_INVALID_ARG))?;
        if slot >= cx.handles_len() {
            return Err(status(NAPI_HANDLE_SCOPE_MISMATCH));
        }
        env.escaped.borrow_mut().remove(&(slot as u32));
        cx.close_handles(slot + 1);
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_escape_handle(
    env: napi_env,
    scope: napi_escapable_handle_scope,
    escapee: napi_value,
    result: *mut napi_value,
) -> napi_status {
    run(env, |env, cx| {
        let slot = (scope as usize).checked_sub(1).ok_or(status(NAPI_INVALID_ARG))? as u32;
        if !env.escaped.borrow_mut().insert(slot) {
            return Err(status(NAPI_ESCAPE_CALLED_TWICE));
        }
        let value = from_napi(cx, escapee)?;
        cx.set_handle(Handle(slot), value)?;
        write_handle(result, Handle(slot))
    })
}

// Values.

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_array(env: napi_env, result: *mut napi_value) -> napi_status {
    run(env, |_, cx| {
        let array = cx.new_array()?;
        write(result, to_napi(cx, array)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_array_with_length(env: napi_env, length: usize, result: *mut napi_value) -> napi_status {
    run_js(env, |env, cx| {
        let length = cx.number(length as f64);
        let length = cx.push_handle(length)?;
        let array = call_builtin(env, cx, Builtin::Array, &[length])?;
        write_handle(result, array)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn node_api_create_object_with_properties(
    env: napi_env,
    prototype_or_null: napi_value,
    property_names: *const napi_value,
    property_values: *const napi_value,
    property_count: usize,
    result: *mut napi_value,
) -> napi_status {
    run(env, |env, cx| {
        if result.is_null() {
            return Err(status(NAPI_INVALID_ARG));
        }
        let prototype = if prototype_or_null.is_null() { cx.push_handle(cx.null())? } else { handle_of(prototype_or_null)? };
        let names = values_at(property_count, property_names)?;
        let values = values_at(property_count, property_values)?;
        for &name in names {
            let name = from_napi(cx, name)?;
            if !matches!(cx.kind(name)?, Kind::String | Kind::Symbol) {
                return Err(status(NAPI_NAME_EXPECTED));
            }
        }
        // Without a prototype there is no setter for a property to meet.
        let null = cx.push_handle(cx.null())?;
        let object = call_builtin(env, cx, Builtin::ObjectCreate, &[null])?;
        for (&name, &value) in names.iter().zip(values) {
            set_property(env, cx, object, handle_of(name)?, handle_of(value)?)?;
        }
        call_builtin(env, cx, Builtin::ReflectSetPrototypeOf, &[object, prototype])?;
        write_handle(result, object)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_object(env: napi_env, result: *mut napi_value) -> napi_status {
    run(env, |_, cx| {
        let object = cx.new_object()?;
        write(result, to_napi(cx, object)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_double(env: napi_env, value: f64, result: *mut napi_value) -> napi_status {
    run(env, |_, cx| write(result, to_napi(cx, cx.number(value))?))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_int32(env: napi_env, value: i32, result: *mut napi_value) -> napi_status {
    run(env, |_, cx| write(result, to_napi(cx, cx.number(f64::from(value)))?))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_uint32(env: napi_env, value: u32, result: *mut napi_value) -> napi_status {
    run(env, |_, cx| write(result, to_napi(cx, cx.number(f64::from(value)))?))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_int64(env: napi_env, value: i64, result: *mut napi_value) -> napi_status {
    run(env, |_, cx| write(result, to_napi(cx, cx.number(value as f64))?))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_bigint_int64(env: napi_env, value: i64, result: *mut napi_value) -> napi_status {
    run(env, |_, cx| {
        let value = cx.bigint(BigInt::from(value));
        write(result, to_napi(cx, value)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_bigint_uint64(env: napi_env, value: u64, result: *mut napi_value) -> napi_status {
    run(env, |_, cx| {
        let value = cx.bigint(BigInt::from(value));
        write(result, to_napi(cx, value)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_bigint_words(
    env: napi_env,
    sign_bit: c_int,
    word_count: usize,
    words: *const u64,
    result: *mut napi_value,
) -> napi_status {
    run_js(env, |_, cx| {
        if word_count > i32::MAX as usize || (word_count > 0 && words.is_null()) {
            return Err(status(NAPI_INVALID_ARG));
        }
        let words: &[u64] = if word_count == 0 {
            &[]
        } else {
            // SAFETY: the addon passes `word_count` words.
            unsafe { std::slice::from_raw_parts(words, word_count) }
        };
        let magnitude = num_bigint::BigUint::from_slice(
            &words.iter().flat_map(|&word| [word as u32, (word >> 32) as u32]).collect::<Vec<u32>>(),
        );
        let sign = if sign_bit != 0 { Sign::Minus } else { Sign::Plus };
        let value = cx.bigint(BigInt::from_biguint(sign, magnitude));
        write(result, to_napi(cx, value)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_string_latin1(env: napi_env, text: *const c_char, length: usize, result: *mut napi_value) -> napi_status {
    run(env, |_, cx| {
        let string = cx.string_from_latin1(c_bytes(text, length)?)?;
        write(result, to_napi(cx, string)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_string_utf8(env: napi_env, text: *const c_char, length: usize, result: *mut napi_value) -> napi_status {
    run(env, |_, cx| new_string(cx, &c_text(text, length)?, result))
}

/// The UTF-16 units of a C string argument: `length` of them, or up to a 0.
fn c_units<'a>(text: *const u16, length: usize) -> Result<&'a [u16]> {
    if text.is_null() {
        return if length == 0 || length == AUTO_LENGTH { Ok(&[]) } else { Err(status(NAPI_INVALID_ARG)) };
    }
    let length = if length == AUTO_LENGTH {
        let mut len = 0;
        // SAFETY: the addon passes a 0-terminated string.
        while unsafe { *text.add(len) } != 0 {
            len += 1;
        }
        len
    } else if length > i32::MAX as usize {
        return Err(status(NAPI_INVALID_ARG));
    } else {
        length
    };
    // SAFETY: `length` readable units.
    Ok(unsafe { std::slice::from_raw_parts(text, length) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_string_utf16(env: napi_env, text: *const u16, length: usize, result: *mut napi_value) -> napi_status {
    run(env, |_, cx| {
        let string = cx.string_from_units(c_units(text, length)?)?;
        write(result, to_napi(cx, string)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn node_api_create_property_key_latin1(env: napi_env, text: *const c_char, length: usize, result: *mut napi_value) -> napi_status {
    unsafe { napi_create_string_latin1(env, text, length, result) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn node_api_create_property_key_utf8(env: napi_env, text: *const c_char, length: usize, result: *mut napi_value) -> napi_status {
    unsafe { napi_create_string_utf8(env, text, length, result) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn node_api_create_property_key_utf16(env: napi_env, text: *const u16, length: usize, result: *mut napi_value) -> napi_status {
    unsafe { napi_create_string_utf16(env, text, length, result) }
}

/// An external string: copied, so its finalizer runs now and `copied` says so.
fn external_string(
    env: napi_env,
    finalize: napi_finalize,
    data: *mut c_void,
    hint: *mut c_void,
    copied: *mut bool,
    make: impl FnOnce() -> napi_status,
) -> napi_status {
    let made = make();
    if made == NAPI_OK {
        if !copied.is_null() {
            // SAFETY: the addon's out parameter.
            unsafe { copied.write(true) };
        }
        if let Some(finalize) = finalize {
            // SAFETY: the addon's finalizer for the string it gave.
            unsafe { finalize(env, data, hint) };
        }
    }
    made
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn node_api_create_external_string_latin1(
    env: napi_env,
    text: *mut c_char,
    length: usize,
    finalize: napi_finalize,
    hint: *mut c_void,
    result: *mut napi_value,
    copied: *mut bool,
) -> napi_status {
    external_string(env, finalize, text.cast(), hint, copied, || unsafe { napi_create_string_latin1(env, text, length, result) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn node_api_create_external_string_utf16(
    env: napi_env,
    text: *mut u16,
    length: usize,
    finalize: napi_finalize,
    hint: *mut c_void,
    result: *mut napi_value,
    copied: *mut bool,
) -> napi_status {
    external_string(env, finalize, text.cast(), hint, copied, || unsafe { napi_create_string_utf16(env, text, length, result) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_symbol(env: napi_env, description: napi_value, result: *mut napi_value) -> napi_status {
    run_js(env, |env, cx| {
        let args = if description.is_null() {
            Vec::new()
        } else {
            let value = from_napi(cx, description)?;
            if cx.kind(value)? != Kind::String {
                return Err(status(NAPI_STRING_EXPECTED));
            }
            vec![handle_of(description)?]
        };
        let symbol = call_builtin(env, cx, Builtin::Symbol, &args)?;
        write_handle(result, symbol)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn node_api_symbol_for(env: napi_env, description: *const c_char, length: usize, result: *mut napi_value) -> napi_status {
    run_js(env, |env, cx| {
        let text = cx.string(&c_text(description, length)?)?;
        let text = cx.push_handle(text)?;
        let symbol = call_builtin(env, cx, Builtin::SymbolFor, &[text])?;
        write_handle(result, symbol)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_date(env: napi_env, time: f64, result: *mut napi_value) -> napi_status {
    run_js(env, |env, cx| {
        let time = cx.push_handle(cx.number(time))?;
        let made = construct_builtin(env, cx, Builtin::Date, &[time])?;
        write_handle(result, made)
    })
}

/// Whether `value` is an instance of the class `which`.
fn instance_of_builtin(env: &Env, cx: &mut Cx<'_>, value: napi_value, which: Builtin) -> Result<bool> {
    let value = handle_of(value)?;
    let class = builtin(env, cx, which)?;
    let (value, class) = (cx.handle_at(value)?, cx.handle_at(class)?);
    if !matches!(cx.kind(value)?, Kind::Object | Kind::Array | Kind::Function) {
        return Ok(false);
    }
    Ok(cx.instance_of(value, class)?)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_is_date(env: napi_env, value: napi_value, result: *mut bool) -> napi_status {
    run(env, |env, cx| {
        let is = instance_of_builtin(env, cx, value, Builtin::Date)?;
        write(result, is)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_date_value(env: napi_env, value: napi_value, result: *mut f64) -> napi_status {
    run_js(env, |env, cx| {
        if !instance_of_builtin(env, cx, value, Builtin::Date)? {
            return Err(status(NAPI_DATE_EXPECTED));
        }
        let time = {
            // Its receiver is the argument when it is from `primordials`.
            let value_of = builtin(env, cx, Builtin::DatePrototypeValueOf)?;
            let value = handle_of(value)?;
            call(cx, value_of, Some(value), &[value])?
        };
        let time = cx.handle_at(time)?;
        write(result, cx.as_number(time)?.unwrap_or(f64::NAN))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_external(
    env: napi_env,
    data: *mut c_void,
    finalize: napi_finalize,
    hint: *mut c_void,
    result: *mut napi_value,
) -> napi_status {
    run(env, |env, cx| {
        let object = cx.new_object()?;
        let finalizer = env.on_drop(finalize, data, hint);
        cx.attach(
            object,
            Native {
                external: Some((data, finalizer)),
                ..Native::default()
            },
        )?;
        write(result, to_napi(cx, object)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_value_external(env: napi_env, value: napi_value, result: *mut *mut c_void) -> napi_status {
    run(env, |_, cx| {
        let value = from_napi(cx, value)?;
        let data = with_native(cx, value, |native| native.external.as_ref().map(|(data, _)| *data))?;
        write(result, data.ok_or(status(NAPI_INVALID_ARG))?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_boolean(env: napi_env, value: bool, result: *mut napi_value) -> napi_status {
    run(env, |_, cx| write(result, to_napi(cx, cx.boolean(value))?))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_global(env: napi_env, result: *mut napi_value) -> napi_status {
    run(env, |env, cx| {
        let global = cx.rooted(env.global)?;
        write(result, to_napi(cx, global)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_null(env: napi_env, result: *mut napi_value) -> napi_status {
    run(env, |_, cx| write(result, to_napi(cx, cx.null())?))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_undefined(env: napi_env, result: *mut napi_value) -> napi_status {
    run(env, |_, cx| write(result, to_napi(cx, cx.undefined())?))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_array_length(env: napi_env, value: napi_value, result: *mut u32) -> napi_status {
    run(env, |_, cx| {
        let value = from_napi(cx, value)?;
        let array = cx.as_array(value)?.ok_or(status(NAPI_ARRAY_EXPECTED))?;
        write(result, cx.len(array)? as u32)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_prototype(env: napi_env, object: napi_value, result: *mut napi_value) -> napi_status {
    run_js(env, |env, cx| {
        let target = object_in(env, cx, object)?;
        let proto = call_builtin(env, cx, Builtin::ReflectGetPrototypeOf, &[target])?;
        write_handle(result, proto)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn node_api_set_prototype(env: napi_env, object: napi_value, value: napi_value) -> napi_status {
    run_js(env, |env, cx| {
        let object = object_in(env, cx, object)?;
        call_builtin(env, cx, Builtin::ObjectSetPrototypeOf, &[object, handle_of(value)?])?;
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_value_bigint_int64(env: napi_env, value: napi_value, result: *mut i64, lossless: *mut bool) -> napi_status {
    run(env, |_, cx| {
        let value = from_napi(cx, value)?;
        let big = cx.as_bigint(value)?.ok_or(status(NAPI_BIGINT_EXPECTED))?;
        let wrapped = low_word(&big) as i64;
        write(result, wrapped)?;
        write(lossless, BigInt::from(wrapped) == big)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_value_bigint_uint64(env: napi_env, value: napi_value, result: *mut u64, lossless: *mut bool) -> napi_status {
    run(env, |_, cx| {
        let value = from_napi(cx, value)?;
        let big = cx.as_bigint(value)?.ok_or(status(NAPI_BIGINT_EXPECTED))?;
        let wrapped = low_word(&big);
        write(result, wrapped)?;
        write(lossless, BigInt::from(wrapped) == big)
    })
}

/// The low 64 bits of `big` in two's complement, as `BigInt.asUintN(64, big)`.
fn low_word(big: &BigInt) -> u64 {
    let magnitude = big.magnitude().iter_u64_digits().next().unwrap_or(0);
    if big.sign() == Sign::Minus { magnitude.wrapping_neg() } else { magnitude }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_value_bigint_words(
    env: napi_env,
    value: napi_value,
    sign_bit: *mut c_int,
    word_count: *mut usize,
    words: *mut u64,
) -> napi_status {
    run(env, |_, cx| {
        let value = from_napi(cx, value)?;
        let big = cx.as_bigint(value)?.ok_or(status(NAPI_BIGINT_EXPECTED))?;
        let digits: Vec<u64> = big.magnitude().iter_u64_digits().collect();
        if word_count.is_null() {
            return Err(status(NAPI_INVALID_ARG));
        }
        if words.is_null() {
            return write(word_count, digits.len());
        }
        // SAFETY: the addon's count of the words it has room for.
        let room = unsafe { *word_count };
        let count = room.min(digits.len());
        // SAFETY: room for `room` words, `count` written.
        unsafe { std::ptr::copy_nonoverlapping(digits.as_ptr(), words, count) };
        if !sign_bit.is_null() {
            write(sign_bit, c_int::from(big.sign() == Sign::Minus))?;
        }
        write(word_count, count)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_value_bool(env: napi_env, value: napi_value, result: *mut bool) -> napi_status {
    run(env, |_, cx| {
        let value = from_napi(cx, value)?;
        write(result, cx.as_bool(value)?.ok_or(status(NAPI_BOOLEAN_EXPECTED))?)
    })
}

fn number_of(cx: &Cx<'_>, value: napi_value) -> Result<f64> {
    let value = from_napi(cx, value)?;
    cx.as_number(value)?.ok_or(status(NAPI_NUMBER_EXPECTED))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_value_double(env: napi_env, value: napi_value, result: *mut f64) -> napi_status {
    run(env, |_, cx| write(result, number_of(cx, value)?))
}

/// ToInt32's bits: the number's integer part modulo 2^32; 0 for NaN and infinities.
fn int32_bits(n: f64) -> u32 {
    if !n.is_finite() {
        return 0;
    }
    n.trunc().rem_euclid(4_294_967_296.0) as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_value_int32(env: napi_env, value: napi_value, result: *mut i32) -> napi_status {
    run(env, |_, cx| write(result, int32_bits(number_of(cx, value)?) as i32))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_value_uint32(env: napi_env, value: napi_value, result: *mut u32) -> napi_status {
    run(env, |_, cx| write(result, int32_bits(number_of(cx, value)?)))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_value_int64(env: napi_env, value: napi_value, result: *mut i64) -> napi_status {
    run(env, |_, cx| {
        let n = number_of(cx, value)?;
        write(result, if n.is_finite() { n as i64 } else { 0 })
    })
}

/// A string argument's UTF-16 units, copied.
fn string_units(cx: &Cx<'_>, value: napi_value) -> Result<Vec<u16>> {
    let value = from_napi(cx, value)?;
    let string = cx.as_string(value)?.ok_or(status(NAPI_STRING_EXPECTED))?;
    Ok(cx.units(string)?.to_vec())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_value_string_latin1(
    env: napi_env,
    value: napi_value,
    buf: *mut c_char,
    bufsize: usize,
    result: *mut usize,
) -> napi_status {
    run(env, |_, cx| {
        let units = string_units(cx, value)?;
        if buf.is_null() {
            return write(result, units.len());
        }
        if bufsize == 0 {
            return if result.is_null() { Ok(()) } else { write(result, 0) };
        }
        let count = units.len().min(bufsize - 1);
        for (i, &unit) in units[..count].iter().enumerate() {
            // SAFETY: room for `bufsize` bytes.
            unsafe { *buf.add(i) = unit as u8 as c_char };
        }
        // SAFETY: `count < bufsize`.
        unsafe { *buf.add(count) = 0 };
        if result.is_null() { Ok(()) } else { write(result, count) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_value_string_utf8(
    env: napi_env,
    value: napi_value,
    buf: *mut c_char,
    bufsize: usize,
    result: *mut usize,
) -> napi_status {
    run(env, |_, cx| {
        let value = from_napi(cx, value)?;
        let string = cx.as_string(value)?.ok_or(status(NAPI_STRING_EXPECTED))?;
        if buf.is_null() {
            return write(result, cx.utf8_len(string)?);
        }
        let mut count = 0;
        if bufsize > 0 {
            // Whole characters only, as many as fit before the NUL.
            // SAFETY: the addon's room for `bufsize` bytes.
            let room = unsafe { std::slice::from_raw_parts_mut(buf.cast::<u8>(), bufsize) };
            count = cx.write_utf8(string, &mut room[..bufsize - 1])?;
            room[count] = 0;
        }
        if result.is_null() { Ok(()) } else { write(result, count) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_value_string_utf16(
    env: napi_env,
    value: napi_value,
    buf: *mut u16,
    bufsize: usize,
    result: *mut usize,
) -> napi_status {
    run(env, |_, cx| {
        let units = string_units(cx, value)?;
        if buf.is_null() {
            return write(result, units.len());
        }
        if bufsize == 0 {
            return if result.is_null() { Ok(()) } else { write(result, 0) };
        }
        let count = units.len().min(bufsize - 1);
        // SAFETY: room for `bufsize` units; `count < bufsize`.
        unsafe {
            std::ptr::copy_nonoverlapping(units.as_ptr(), buf, count);
            *buf.add(count) = 0;
        }
        if result.is_null() { Ok(()) } else { write(result, count) }
    })
}

// Abstract operations.

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_coerce_to_bool(env: napi_env, value: napi_value, result: *mut napi_value) -> napi_status {
    run_js(env, |env, cx| {
        let coerced = call_builtin(env, cx, Builtin::Boolean, &[handle_of(value)?])?;
        write_handle(result, coerced)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_coerce_to_number(env: napi_env, value: napi_value, result: *mut napi_value) -> napi_status {
    run_js(env, |env, cx| {
        let original = from_napi(cx, value)?;
        if cx.kind(original)? == Kind::BigInt {
            return Err(Fail::Thrown(Throw::type_error("Cannot convert a BigInt value to a number")));
        }
        let coerced = call_builtin(env, cx, Builtin::Number, &[handle_of(value)?])?;
        write_handle(result, coerced)
    })
}

/// ToObject: `value` itself if it is an object, else its wrapper.
#[inline]
fn to_object(env: &Env, cx: &mut Cx<'_>, value: Handle) -> Result<Handle> {
    let original = cx.handle_at(value)?;
    match cx.kind(original)? {
        Kind::Object | Kind::Array | Kind::Function => Ok(value),
        Kind::Undefined | Kind::Null => Err(Fail::Thrown(Throw::type_error("Cannot convert undefined or null to object"))),
        _ => call_builtin(env, cx, Builtin::Object, &[value]),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_coerce_to_object(env: napi_env, value: napi_value, result: *mut napi_value) -> napi_status {
    run_js(env, |env, cx| {
        let coerced = to_object(env, cx, handle_of(value)?)?;
        write_handle(result, coerced)
    })
}

/// ToString: `value` itself if it is a string.
fn to_string(env: &Env, cx: &mut Cx<'_>, value: Handle) -> Result<Handle> {
    match cx.kind(cx.handle_at(value)?)? {
        Kind::String => Ok(value),
        Kind::Symbol => Err(Fail::Thrown(Throw::type_error("Cannot convert a Symbol value to a string"))),
        _ => call_builtin(env, cx, Builtin::String, &[value]),
    }
}

/// Node's CHECK_TO_STRING: like [object_in], an exception and a status that is not "pending".
pub(crate) fn string_in(env: &Env, cx: &mut Cx<'_>, value: napi_value) -> Result<Handle> {
    match to_string(env, cx, handle_of(value)?) {
        Err(Fail::Thrown(thrown)) => {
            env.throw(cx, thrown);
            Err(status(NAPI_STRING_EXPECTED))
        }
        made => made,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_coerce_to_string(env: napi_env, value: napi_value, result: *mut napi_value) -> napi_status {
    run_js(env, |env, cx| {
        let coerced = to_string(env, cx, handle_of(value)?)?;
        write_handle(result, coerced)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_typeof(env: napi_env, value: napi_value, result: *mut c_int) -> napi_status {
    run(env, |_, cx| {
        let value = from_napi(cx, value)?;
        let kind = match cx.kind(value)? {
            Kind::Undefined => 0,
            Kind::Null => 1,
            Kind::Boolean => 2,
            Kind::Number => 3,
            Kind::String => 4,
            Kind::Symbol => 5,
            Kind::Object | Kind::Array => {
                if with_native(cx, value, |native| native.external.is_some()).unwrap_or(false) {
                    8
                } else {
                    6
                }
            }
            Kind::Function => 7,
            Kind::BigInt => 9,
        };
        write(result, kind)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_instanceof(env: napi_env, object: napi_value, constructor: napi_value, result: *mut bool) -> napi_status {
    run_js(env, |env, cx| {
        let class = object_in(env, cx, constructor)?;
        let class = cx.handle_at(class)?;
        if !is_function(cx, class)? {
            let error = coded_error(cx, ErrorKind::TypeError, "Constructor must be a function", "ERR_NAPI_CONS_FUNCTION");
            env.throw(cx, error);
            return Err(status(NAPI_FUNCTION_EXPECTED));
        }
        let value = from_napi(cx, object)?;
        write(result, cx.instance_of(value, class)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_is_array(env: napi_env, value: napi_value, result: *mut bool) -> napi_status {
    run(env, |_, cx| {
        let value = from_napi(cx, value)?;
        write(result, cx.kind(value)? == Kind::Array)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_strict_equals(env: napi_env, lhs: napi_value, rhs: napi_value, result: *mut bool) -> napi_status {
    run(env, |_, cx| {
        let (a, b) = (from_napi(cx, lhs)?, from_napi(cx, rhs)?);
        write(result, cx.strict_equals(a, b)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_object_freeze(env: napi_env, object: napi_value) -> napi_status {
    run_js(env, |env, cx| {
        let object = object_in(env, cx, object)?;
        call_builtin(env, cx, Builtin::ObjectFreeze, &[object])?;
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_object_seal(env: napi_env, object: napi_value) -> napi_status {
    run_js(env, |env, cx| {
        let object = object_in(env, cx, object)?;
        call_builtin(env, cx, Builtin::ObjectSeal, &[object])?;
        Ok(())
    })
}

// Properties.

/// A property key argument: a string or symbol, else `napi_name_expected`.
fn name_of(cx: &Cx<'_>, key: napi_value) -> Result<Handle> {
    let value = from_napi(cx, key)?;
    match cx.kind(value)? {
        Kind::String | Kind::Symbol => handle_of(key),
        _ => Err(status(NAPI_NAME_EXPECTED)),
    }
}

/// `object[key]`, with `key` any value (an object converted as JavaScript does).
fn get_property(env: &Env, cx: &mut Cx<'_>, object: Handle, key: Handle) -> Result<Handle> {
    let key_value = cx.handle_at(key)?;
    if matches!(cx.kind(key_value)?, Kind::Object | Kind::Array | Kind::Function) {
        let target = to_object(env, cx, object)?;
        return call_builtin(env, cx, Builtin::ReflectGet, &[target, key]);
    }
    let target = cx.handle_at(object)?;
    let value = cx.get_value(target, key_value)?;
    Ok(cx.push_handle(value)?)
}

fn set_property(env: &Env, cx: &mut Cx<'_>, object: Handle, key: Handle, value: Handle) -> Result<()> {
    let key_value = cx.handle_at(key)?;
    if matches!(cx.kind(key_value)?, Kind::Object | Kind::Array | Kind::Function) {
        call_builtin(env, cx, Builtin::ReflectSet, &[object, key, value])?;
        return Ok(());
    }
    let (target, value) = (cx.handle_at(object)?, cx.handle_at(value)?);
    Ok(cx.set_value(target, key_value, value)?)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_set_property(env: napi_env, object: napi_value, key: napi_value, value: napi_value) -> napi_status {
    run_js(env, |env, cx| {
        let object = object_in(env, cx, object)?;
        set_property(env, cx, object, handle_of(key)?, handle_of(value)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_property(env: napi_env, object: napi_value, key: napi_value, result: *mut napi_value) -> napi_status {
    run_js(env, |env, cx| {
        let object = object_in(env, cx, object)?;
        let value = get_property(env, cx, object, handle_of(key)?)?;
        write_handle(result, value)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_has_property(env: napi_env, object: napi_value, key: napi_value, result: *mut bool) -> napi_status {
    run_js(env, |env, cx| {
        let target = object_in(env, cx, object)?;
        let key_value = from_napi(cx, key)?;
        if !matches!(cx.kind(key_value)?, Kind::Object | Kind::Array | Kind::Function) {
            let target = cx.handle_at(target)?;
            return write(result, cx.has_value(target, key_value)?);
        }
        let has = call_builtin(env, cx, Builtin::ReflectHas, &[target, handle_of(key)?])?;
        let has = cx.handle_at(has)?;
        write(result, cx.as_bool(has)?.unwrap_or(false))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_delete_property(env: napi_env, object: napi_value, key: napi_value, result: *mut bool) -> napi_status {
    run_js(env, |env, cx| {
        let target = object_in(env, cx, object)?;
        let deleted = call_builtin(env, cx, Builtin::ReflectDeleteProperty, &[target, handle_of(key)?])?;
        let deleted = cx.handle_at(deleted)?;
        if !result.is_null() {
            write(result, cx.as_bool(deleted)?.unwrap_or(false))?;
        }
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_has_own_property(env: napi_env, object: napi_value, key: napi_value, result: *mut bool) -> napi_status {
    run_js(env, |env, cx| {
        let object = object_in(env, cx, object)?;
        let key = name_of(cx, key)?;
        let has = call_builtin(env, cx, Builtin::ObjectHasOwn, &[object, key])?;
        let has = cx.handle_at(has)?;
        write(result, cx.as_bool(has)?.unwrap_or(false))
    })
}

/// A key from a NUL-terminated UTF-8 name.
fn key_named(cx: &mut Cx<'_>, name: *const c_char) -> Result<JsValue> {
    if name.is_null() {
        return Err(status(NAPI_INVALID_ARG));
    }
    Ok(cx.string(&c_name(name))?.value())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_set_named_property(env: napi_env, object: napi_value, name: *const c_char, value: napi_value) -> napi_status {
    run_js(env, |env, cx| {
        let object = object_in(env, cx, object)?;
        let key = key_named(cx, name)?;
        let key = cx.push_handle(key)?;
        set_property(env, cx, object, key, handle_of(value)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_has_named_property(env: napi_env, object: napi_value, name: *const c_char, result: *mut bool) -> napi_status {
    run_js(env, |env, cx| {
        let target = object_in(env, cx, object)?;
        let key = key_named(cx, name)?;
        let target = cx.handle_at(target)?;
        write(result, cx.has_value(target, key)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_named_property(env: napi_env, object: napi_value, name: *const c_char, result: *mut napi_value) -> napi_status {
    run_js(env, |env, cx| {
        let object = object_in(env, cx, object)?;
        let key = key_named(cx, name)?;
        let key = cx.push_handle(key)?;
        let value = get_property(env, cx, object, key)?;
        write_handle(result, value)
    })
}

fn index_key(cx: &mut Cx<'_>, index: u32) -> Result<Handle> {
    let key = cx.number(f64::from(index));
    Ok(cx.push_handle(key)?)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_set_element(env: napi_env, object: napi_value, index: u32, value: napi_value) -> napi_status {
    run_js(env, |env, cx| {
        let object = object_in(env, cx, object)?;
        let key = index_key(cx, index)?;
        set_property(env, cx, object, key, handle_of(value)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_has_element(env: napi_env, object: napi_value, index: u32, result: *mut bool) -> napi_status {
    run_js(env, |env, cx| {
        let object = object_in(env, cx, object)?;
        let key = index_key(cx, index)?;
        let (object, key) = (cx.handle_at(object)?, cx.handle_at(key)?);
        write(result, cx.has_value(object, key)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_element(env: napi_env, object: napi_value, index: u32, result: *mut napi_value) -> napi_status {
    run_js(env, |env, cx| {
        let object = object_in(env, cx, object)?;
        let key = index_key(cx, index)?;
        let value = get_property(env, cx, object, key)?;
        write_handle(result, value)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_delete_element(env: napi_env, object: napi_value, index: u32, result: *mut bool) -> napi_status {
    run_js(env, |env, cx| {
        let object = object_in(env, cx, object)?;
        let key = index_key(cx, index)?;
        let deleted = call_builtin(env, cx, Builtin::ReflectDeleteProperty, &[object, key])?;
        let deleted = cx.handle_at(deleted)?;
        if !result.is_null() {
            write(result, cx.as_bool(deleted)?.unwrap_or(false))?;
        }
        Ok(())
    })
}

/// The keys of `object` that `filter` keeps (`napi_key_filter`), its prototypes' too with
/// `prototypes`, array indices as numbers with `numbers`: in a new array.
fn property_names(env: &Env, cx: &mut Cx<'_>, object: Handle, prototypes: bool, filter: c_int, numbers: bool) -> Result<Handle> {
    const WRITABLE_ONLY: c_int = 1;
    const ENUMERABLE_ONLY: c_int = 1 << 1;
    const CONFIGURABLE_ONLY: c_int = 1 << 2;
    const SKIP_STRINGS: c_int = 1 << 3;
    const SKIP_SYMBOLS: c_int = 1 << 4;
    let out = cx.new_array()?;
    let out = cx.push_handle(out)?;
    let mut seen: Vec<Handle> = Vec::new();
    let mut current = object;
    loop {
        let keys = call_builtin(env, cx, Builtin::ReflectOwnKeys, &[current])?;
        let count = {
            let keys = cx.handle_at(keys)?;
            let array = cx.as_array(keys)?.ok_or(status(NAPI_GENERIC_FAILURE))?;
            cx.len(array)?
        };
        for i in 0..count {
            let key = {
                let keys = cx.handle_at(keys)?;
                let array = cx.as_array(keys)?.ok_or(status(NAPI_GENERIC_FAILURE))?;
                let key = cx.index(array, i)?;
                cx.push_handle(key)?
            };
            let key_value = cx.handle_at(key)?;
            let symbol = cx.kind(key_value)? == Kind::Symbol;
            // A key met before (shadowed) is not listed again.
            let mut shadowed = false;
            for &earlier in &seen {
                if cx.strict_equals(cx.handle_at(earlier)?, key_value)? {
                    shadowed = true;
                    break;
                }
            }
            if shadowed {
                continue;
            }
            seen.push(key);
            if (symbol && filter & SKIP_SYMBOLS != 0) || (!symbol && filter & SKIP_STRINGS != 0) {
                continue;
            }
            if filter & (WRITABLE_ONLY | ENUMERABLE_ONLY | CONFIGURABLE_ONLY) != 0 {
                let descriptor = call_builtin(env, cx, Builtin::ReflectGetOwnPropertyDescriptor, &[current, key])?;
                let descriptor = cx.handle_at(descriptor)?;
                let flag = |cx: &mut Cx<'_>, name: &str| -> Result<bool> {
                    let value = cx.get(descriptor, name)?;
                    Ok(cx.as_bool(value)?.unwrap_or(false))
                };
                if (filter & ENUMERABLE_ONLY != 0 && !flag(cx, "enumerable")?)
                    || (filter & CONFIGURABLE_ONLY != 0 && !flag(cx, "configurable")?)
                    || (filter & WRITABLE_ONLY != 0 && !flag(cx, "writable")?)
                {
                    continue;
                }
            }
            let mut listed = cx.handle_at(key)?;
            if numbers
                && !symbol
                && let Some(text) = cx.as_string(listed)?
            {
                let text = cx.to_rust_string(text)?;
                if let Ok(index) = text.parse::<u32>()
                    && index != u32::MAX
                    && index.to_string() == text
                {
                    listed = cx.number(f64::from(index));
                }
            }
            let array = cx.handle_at(out)?;
            let array = cx.as_array(array)?.ok_or(status(NAPI_GENERIC_FAILURE))?;
            cx.push(array, listed)?;
        }
        if !prototypes {
            break;
        }
        let proto = call_builtin(env, cx, Builtin::ReflectGetPrototypeOf, &[current])?;
        if cx.kind(cx.handle_at(proto)?)? == Kind::Null {
            break;
        }
        current = proto;
    }
    Ok(out)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_property_names(env: napi_env, object: napi_value, result: *mut napi_value) -> napi_status {
    run_js(env, |env, cx| {
        let target = object_in(env, cx, object)?;
        // As `for...in`: enumerable string keys, the prototypes' too, all as strings.
        let names = property_names(env, cx, target, true, (1 << 1) | (1 << 4), false)?;
        write_handle(result, names)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_all_property_names(
    env: napi_env,
    object: napi_value,
    key_mode: c_int,
    key_filter: c_int,
    key_conversion: c_int,
    result: *mut napi_value,
) -> napi_status {
    run_js(env, |env, cx| {
        let target = object_in(env, cx, object)?;
        let names = property_names(env, cx, target, key_mode == 0, key_filter, key_conversion == 0)?;
        write_handle(result, names)
    })
}

/// Defines `descriptors` on the object at `target`.
fn define(env: &Env, cx: &mut Cx<'_>, target: Handle, descriptors: &[napi_property_descriptor]) -> Result<()> {
    define_on(env, cx, target, descriptors, None)
}

/// [define], for the prototype `proto` of a class: its methods have their key for a name and
/// check that their receiver inherits from it, which accessors do not.
fn define_on(
    env: &Env,
    cx: &mut Cx<'_>,
    target: Handle,
    descriptors: &[napi_property_descriptor],
    proto: Option<Handle>,
) -> Result<()> {
    for property in descriptors {
        let key = if property.utf8name.is_null() {
            name_of(cx, property.name)?
        } else {
            let key = key_named(cx, property.utf8name)?;
            cx.push_handle(key)?
        };
        // Node names none of the other functions it makes for properties.
        let name = match cx.as_string(cx.handle_at(key)?)? {
            Some(key) if proto.is_some() => cx.to_rust_string(key)?,
            _ => String::new(),
        };
        let descriptor = cx.new_object()?;
        let flag = |cx: &mut Cx<'_>, name: &str, on: bool| -> Result<()> {
            let value = cx.boolean(on);
            Ok(cx.set(descriptor, name, value)?)
        };
        flag(cx, "enumerable", property.attributes & ENUMERABLE != 0)?;
        flag(cx, "configurable", property.attributes & CONFIGURABLE != 0)?;
        if property.getter.is_some() || property.setter.is_some() {
            if property.getter.is_some() {
                let getter = native_function(env, cx, "", property.getter, property.data)?;
                cx.set(descriptor, "get", getter)?;
            }
            if property.setter.is_some() {
                let setter = native_function(env, cx, "", property.setter, property.data)?;
                cx.set(descriptor, "set", setter)?;
            }
        } else {
            let value = if property.method.is_some() {
                method(env, cx, &name, property.method, property.data, proto)?
            } else {
                from_napi(cx, property.value)?
            };
            cx.set(descriptor, "value", value)?;
            flag(cx, "writable", property.attributes & WRITABLE != 0)?;
        }
        let descriptor = cx.push_handle(descriptor)?;
        call_builtin(env, cx, Builtin::ObjectDefineProperty, &[target, key, descriptor])?;
    }
    Ok(())
}

/// The descriptors an addon passes.
fn descriptors<'a>(count: usize, properties: *const napi_property_descriptor) -> Result<&'a [napi_property_descriptor]> {
    if count == 0 {
        return Ok(&[]);
    }
    if properties.is_null() {
        return Err(status(NAPI_INVALID_ARG));
    }
    // SAFETY: the addon passes `count` descriptors.
    Ok(unsafe { std::slice::from_raw_parts(properties, count) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_define_properties(
    env: napi_env,
    object: napi_value,
    property_count: usize,
    properties: *const napi_property_descriptor,
) -> napi_status {
    run_js(env, |env, cx| {
        let object = object_in(env, cx, object)?;
        define(env, cx, object, descriptors(property_count, properties)?)
    })
}

// Functions.

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_function(
    env: napi_env,
    utf8name: *const c_char,
    length: usize,
    cb: napi_callback,
    data: *mut c_void,
    result: *mut napi_value,
) -> napi_status {
    run(env, |env, cx| {
        let name = if utf8name.is_null() { Cow::Borrowed("") } else { c_text(utf8name, length)? };
        let function = native_function(env, cx, &name, cb, data)?;
        write(result, to_napi(cx, function)?)
    })
}

/// The receiver a native function sees, as a sloppy function does: the global object for
/// `undefined` and `null`, else ToObject.
#[inline]
fn receiver(env: &Env, cx: &mut Cx<'_>, this: Handle) -> Result<Handle> {
    let value = cx.handle_at(this)?;
    match cx.kind(value)? {
        Kind::Object | Kind::Array | Kind::Function => Ok(this),
        Kind::Undefined | Kind::Null => {
            let global = cx.rooted(env.global)?;
            Ok(cx.push_handle(global)?)
        }
        _ => to_object(env, cx, this),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_cb_info(
    env: napi_env,
    cbinfo: napi_callback_info,
    argc: *mut usize,
    argv: *mut napi_value,
    this_arg: *mut napi_value,
    data: *mut *mut c_void,
) -> napi_status {
    run(env, |env, cx| {
        // SAFETY: the callback information this crate passed the addon.
        let info = unsafe { cbinfo.as_ref() }.ok_or(status(NAPI_INVALID_ARG))?;
        if !argv.is_null() {
            if argc.is_null() {
                return Err(status(NAPI_INVALID_ARG));
            }
            // SAFETY: the addon's room for `*argc` values.
            let room = unsafe { *argc };
            let given = room.min(info.args.len());
            for i in 0..given {
                // They follow the receiver on the handle stack.
                // SAFETY: `i < room`.
                unsafe { *argv.add(i) = (info.args.this().0 as usize + 2 + i) as napi_value };
            }
            if room > given {
                let undefined = to_napi(cx, cx.undefined())?;
                for i in given..room {
                    // SAFETY: `i < room`.
                    unsafe { *argv.add(i) = undefined };
                }
            }
        }
        if !argc.is_null() {
            write(argc, info.args.len())?;
        }
        if !this_arg.is_null() {
            write_handle(this_arg, receiver(env, cx, info.args.this())?)?;
        }
        if !data.is_null() {
            write(data, info.data)?;
        }
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_new_target(env: napi_env, cbinfo: napi_callback_info, result: *mut napi_value) -> napi_status {
    run(env, |_, _| {
        // SAFETY: as in `napi_get_cb_info`.
        let info = unsafe { cbinfo.as_ref() }.ok_or(status(NAPI_INVALID_ARG))?;
        match info.new_target {
            Some(handle) => write_handle(result, handle),
            None => write(result, std::ptr::null_mut()),
        }
    })
}

/// The `count` values at `values`, an addon's.
fn values_at<'a>(count: usize, values: *const napi_value) -> Result<&'a [napi_value]> {
    if count == 0 {
        return Ok(&[]);
    }
    if values.is_null() {
        return Err(status(NAPI_INVALID_ARG));
    }
    // SAFETY: the addon passes `count` values, good until it is returned to.
    Ok(unsafe { std::slice::from_raw_parts(values, count) })
}

/// Puts the arguments an addon passes in place for the call made next.
#[inline]
pub(crate) fn pass(cx: &mut Cx<'_>, argc: usize, argv: *const napi_value) -> Result<()> {
    for (index, &value) in values_at(argc, argv)?.iter().enumerate() {
        cx.pass(index, from_napi(cx, value)?)?;
    }
    Ok(())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_call_function(
    env: napi_env,
    recv: napi_value,
    func: napi_value,
    argc: usize,
    argv: *const napi_value,
    result: *mut napi_value,
) -> napi_status {
    run_js(env, |_, cx| {
        let function = from_napi(cx, func)?;
        if !is_function(cx, function)? {
            return Err(status(NAPI_INVALID_ARG));
        }
        let this = from_napi(cx, recv)?;
        pass(cx, argc, argv)?;
        let returned = cx.call_passed(function, this, argc)?;
        if !result.is_null() {
            write(result, to_napi(cx, returned)?)?;
        }
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_new_instance(
    env: napi_env,
    constructor: napi_value,
    argc: usize,
    argv: *const napi_value,
    result: *mut napi_value,
) -> napi_status {
    run_js(env, |_, cx| {
        let class = from_napi(cx, constructor)?;
        if !is_function(cx, class)? {
            return Err(status(NAPI_INVALID_ARG));
        }
        pass(cx, argc, argv)?;
        let made = cx.construct_passed(class, argc)?;
        write(result, to_napi(cx, made)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_define_class(
    env: napi_env,
    utf8name: *const c_char,
    length: usize,
    constructor: napi_callback,
    data: *mut c_void,
    property_count: usize,
    properties: *const napi_property_descriptor,
    result: *mut napi_value,
) -> napi_status {
    run_js(env, |env, cx| {
        let name = c_text(utf8name, length)?;
        let properties = descriptors(property_count, properties)?;
        let class = native_function(env, cx, &name, constructor, data)?;
        let class = cx.push_handle(class)?;
        let proto = {
            let class = cx.handle_at(class)?;
            let proto = cx.get(class, "prototype")?;
            cx.push_handle(proto)?
        };
        let (statics, members): (Vec<_>, Vec<_>) = properties.iter().partition(|property| property.attributes & STATIC != 0);
        let copy = |list: Vec<&napi_property_descriptor>| -> Vec<napi_property_descriptor> {
            list.into_iter()
                .map(|property| napi_property_descriptor { ..*property })
                .collect()
        };
        // V8 adds `constructor` to the prototype last, unless a member is it.
        let key = cx.string("constructor")?;
        let key = cx.push_handle(key)?;
        call_builtin(env, cx, Builtin::ReflectDeleteProperty, &[proto, key])?;
        define_on(env, cx, proto, &copy(members), Some(proto))?;
        let defined = call_builtin(env, cx, Builtin::ObjectHasOwn, &[proto, key])?;
        if cx.as_bool(cx.handle_at(defined)?)? == Some(false) {
            let (attributes, value) = (WRITABLE | CONFIGURABLE, (class.0 as usize + 1) as napi_value);
            let constructor = napi_property_descriptor {
                utf8name: c"constructor".as_ptr(),
                name: std::ptr::null_mut(),
                method: None,
                getter: None,
                setter: None,
                value,
                attributes,
                data: std::ptr::null_mut(),
            };
            define(env, cx, proto, &[constructor])?;
        }
        define(env, cx, class, &copy(statics))?;
        write_handle(result, class)
    })
}

// Object wrap and native data.

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_type_tag_object(env: napi_env, value: napi_value, type_tag: *const napi_type_tag) -> napi_status {
    run(env, |_, cx| {
        let object = object_of(cx, value)?;
        // SAFETY: the addon's tag.
        let tag = unsafe { type_tag.as_ref() }.copied().ok_or(status(NAPI_INVALID_ARG))?;
        let fresh = with_native(cx, object, |native| native.tag.is_none() && native.tag.replace(tag).is_none())?;
        if fresh { Ok(()) } else { Err(status(NAPI_INVALID_ARG)) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_check_object_type_tag(env: napi_env, value: napi_value, type_tag: *const napi_type_tag, result: *mut bool) -> napi_status {
    run(env, |_, cx| {
        let object = object_of(cx, value)?;
        // SAFETY: the addon's tag.
        let tag = unsafe { type_tag.as_ref() }.copied().ok_or(status(NAPI_INVALID_ARG))?;
        let matches = if cx.hosts::<Native>(object) { with_native(cx, object, |native| native.tag == Some(tag))? } else { false };
        write(result, matches)
    })
}

// Promises.

/// A deferred: the promise's `resolve` and `reject`, rooted.
struct Deferred {
    resolve: Root,
    reject: Root,
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_promise(env: napi_env, deferred: *mut napi_deferred, promise: *mut napi_value) -> napi_status {
    run_js(env, |env, cx| {
        if deferred.is_null() || promise.is_null() {
            return Err(status(NAPI_INVALID_ARG));
        }
        // `new Promise(executor)`, the executor keeping its `resolve` and `reject` (as
        // `Promise.withResolvers` would, which targets before Node 22 do not have).
        let settlers: std::rc::Rc<std::cell::Cell<Option<(Root, Root)>>> = std::rc::Rc::default();
        let keep = settlers.clone();
        let executor = cx.new_function("", 2, move |cx, call| {
            let undefined = cx.undefined();
            let (resolve, reject) = (cx.argument(call.args, 0)?, cx.argument(call.args, 1)?);
            keep.set(Some((cx.root(resolve)?, cx.root(reject)?)));
            Ok(undefined)
        })?;
        let executor = cx.push_handle(executor)?;
        let made = construct_builtin(env, cx, Builtin::Promise, &[executor])?;
        let made = cx.handle_at(made)?;
        let (resolve, reject) = settlers.take().ok_or(status(NAPI_GENERIC_FAILURE))?;
        let parts = Deferred { resolve, reject };
        write(deferred, Box::into_raw(Box::new(parts)).cast())?;
        write(promise, to_napi(cx, made)?)
    })
}

fn settle(env: napi_env, deferred: napi_deferred, value: napi_value, fulfil: bool) -> napi_status {
    run_js(env, |_, cx| {
        if deferred.is_null() {
            return Err(status(NAPI_INVALID_ARG));
        }
        // SAFETY: made by `napi_create_promise`, settled once.
        let parts = unsafe { Box::from_raw(deferred.cast::<Deferred>()) };
        let settle = cx.rooted(if fulfil { parts.resolve } else { parts.reject })?;
        cx.unroot(parts.resolve);
        cx.unroot(parts.reject);
        let settle = cx.push_handle(settle)?;
        call(cx, settle, None, &[handle_of(value)?])?;
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_resolve_deferred(env: napi_env, deferred: napi_deferred, resolution: napi_value) -> napi_status {
    settle(env, deferred, resolution, true)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_reject_deferred(env: napi_env, deferred: napi_deferred, rejection: napi_value) -> napi_status {
    settle(env, deferred, rejection, false)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_is_promise(env: napi_env, value: napi_value, is_promise: *mut bool) -> napi_status {
    run(env, |env, cx| {
        let is = instance_of_builtin(env, cx, value, Builtin::Promise)?;
        write(is_promise, is)
    })
}

// Array buffers, typed arrays, data views and buffers.

/// Makes an `ArrayBuffer` or a `SharedArrayBuffer`, and says where its bytes are.
fn create_buffer(env: napi_env, byte_length: usize, shared: bool, data: *mut *mut c_void, result: *mut napi_value) -> napi_status {
    run_js(env, |_, cx| {
        let buffer = cx.new_buffer(byte_length, shared)?;
        if !data.is_null() {
            write(data, cx.bytes_mut(buffer)?.as_mut_ptr().cast())?;
        }
        write(result, to_napi(cx, buffer)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_arraybuffer(env: napi_env, byte_length: usize, data: *mut *mut c_void, result: *mut napi_value) -> napi_status {
    create_buffer(env, byte_length, false, data, result)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn node_api_create_sharedarraybuffer(env: napi_env, byte_length: usize, data: *mut *mut c_void, result: *mut napi_value) -> napi_status {
    create_buffer(env, byte_length, true, data, result)
}

/// An `ArrayBuffer` on memory of the addon, which `finalize_cb` lets go once nothing uses it.
fn external_buffer(
    env: &Env,
    cx: &mut Cx<'_>,
    data: *mut c_void,
    length: usize,
    finalize_cb: napi_finalize,
    finalize_hint: *mut c_void,
) -> Result<ArrayBuffer> {
    if data.is_null() && length > 0 {
        return Err(status(NAPI_INVALID_ARG));
    }
    let owner = env.outside(finalize_cb, data, finalize_hint);
    // SAFETY: the addon's memory, which it keeps in place until the finalizer, and uses in
    // its own turns.
    match unsafe { Region::new(data.cast(), length, owner) } {
        Some(region) => Ok(cx.new_outside_buffer(region, false)?),
        // As in Node, no memory is a detached buffer, finalized next.
        None => {
            let buffer = cx.new_buffer(0, false)?;
            cx.detach_buffer(buffer)?;
            Ok(buffer)
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_external_arraybuffer(
    env: napi_env,
    external_data: *mut c_void,
    byte_length: usize,
    finalize_cb: napi_finalize,
    finalize_hint: *mut c_void,
    result: *mut napi_value,
) -> napi_status {
    run_js(env, |env, cx| {
        let buffer = external_buffer(env, cx, external_data, byte_length, finalize_cb, finalize_hint)?;
        write(result, to_napi(cx, buffer)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_external_buffer(
    env: napi_env,
    length: usize,
    data: *mut c_void,
    finalize_cb: napi_finalize,
    finalize_hint: *mut c_void,
    result: *mut napi_value,
) -> napi_status {
    run_js(env, |env, cx| {
        let proto = buffer_proto(env, cx)?;
        let buffer = external_buffer(env, cx, data, length, finalize_cb, finalize_hint)?;
        let view = buffer_over(cx, proto, buffer, 0, length)?;
        write(result, to_napi(cx, view)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn node_api_create_external_sharedarraybuffer(
    env: napi_env,
    external_data: *mut c_void,
    byte_length: usize,
    finalize_cb: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    finalize_hint: *mut c_void,
    result: *mut napi_value,
) -> napi_status {
    run_js(env, |env, cx| {
        let buffer = if external_data.is_null() {
            // As V8, which forgets the finalizer then.
            if byte_length > 0 {
                return Err(status(NAPI_INVALID_ARG));
            }
            cx.new_buffer(0, true)?
        } else {
            let owner = env.outside_shared(finalize_cb, external_data, finalize_hint);
            // SAFETY: as in [external_buffer].
            let region = unsafe { Region::new(external_data.cast(), byte_length, owner) };
            cx.new_outside_buffer(region.ok_or(status(NAPI_INVALID_ARG))?, true)?
        };
        write(result, to_napi(cx, buffer)?)
    })
}

/// `value` as an `ArrayBuffer` or a `SharedArrayBuffer`.
fn any_buffer(cx: &Cx<'_>, value: napi_value) -> Result<Option<ArrayBuffer>> {
    let value = from_napi(cx, value)?;
    Ok(cx.as_array_buffer(value)?)
}

/// `value` as an `ArrayBuffer` that is not shared.
fn own_buffer(cx: &Cx<'_>, value: napi_value) -> Result<Option<ArrayBuffer>> {
    Ok(match any_buffer(cx, value)? {
        Some(buffer) if !cx.is_shared(buffer)? => Some(buffer),
        _ => None,
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_arraybuffer_info(env: napi_env, arraybuffer: napi_value, data: *mut *mut c_void, byte_length: *mut usize) -> napi_status {
    run(env, |_, cx| {
        let buffer = any_buffer(cx, arraybuffer)?.ok_or(status(NAPI_INVALID_ARG))?;
        let bytes = cx.bytes_mut(buffer)?;
        let (pointer, len) = (bytes.as_mut_ptr(), bytes.len());
        if !data.is_null() {
            write(data, pointer.cast())?;
        }
        if !byte_length.is_null() {
            write(byte_length, len)?;
        }
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_is_arraybuffer(env: napi_env, value: napi_value, result: *mut bool) -> napi_status {
    run(env, |_, cx| write(result, own_buffer(cx, value)?.is_some()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn node_api_is_sharedarraybuffer(env: napi_env, value: napi_value, result: *mut bool) -> napi_status {
    run(env, |_, cx| {
        let shared = match any_buffer(cx, value)? {
            Some(buffer) => cx.is_shared(buffer)?,
            None => false,
        };
        write(result, shared)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_is_detached_arraybuffer(env: napi_env, value: napi_value, result: *mut bool) -> napi_status {
    run(env, |_, cx| {
        let detached = match own_buffer(cx, value)? {
            Some(buffer) => cx.is_detached(buffer)?,
            None => false,
        };
        write(result, detached)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_detach_arraybuffer(env: napi_env, arraybuffer: napi_value) -> napi_status {
    run(env, |_, cx| {
        let buffer = own_buffer(cx, arraybuffer)?.ok_or(status(NAPI_ARRAYBUFFER_EXPECTED))?;
        if !cx.is_detachable(buffer)? {
            return Err(status(NAPI_DETACHABLE_ARRAYBUFFER_EXPECTED));
        }
        Ok(cx.detach_buffer(buffer)?)
    })
}

/// Node-API's typed array types, in its order.
const TYPED_ARRAYS: [ElementKind; 12] = {
    use ElementKind::*;
    [Int8, Uint8, Uint8Clamped, Int16, Uint16, Int32, Uint32, Float32, Float64, BigInt64, BigUint64, Float16]
};

/// Leaves a `RangeError` with `code` pending.
fn throw_range(env: &Env, cx: &mut Cx<'_>, code: &str, message: &str) {
    let error = coded_error(cx, ErrorKind::RangeError, message, code);
    env.throw(cx, error);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_typedarray(
    env: napi_env,
    kind: c_int,
    length: usize,
    arraybuffer: napi_value,
    byte_offset: usize,
    result: *mut napi_value,
) -> napi_status {
    run_js(env, |env, cx| {
        let kind = *TYPED_ARRAYS.get(kind as usize).ok_or(status(NAPI_INVALID_ARG))?;
        let buffer = any_buffer(cx, arraybuffer)?.ok_or(status(NAPI_INVALID_ARG))?;
        if byte_offset % kind.size() != 0 {
            let message = format!("start offset of {} should be a multiple of {}", kind.name(), kind.size());
            throw_range(env, cx, "ERR_NAPI_INVALID_TYPEDARRAY_ALIGNMENT", &message);
            return Err(status(NAPI_INVALID_ARG));
        }
        if length.saturating_mul(kind.size()).saturating_add(byte_offset) > cx.bytes(buffer)?.len() {
            throw_range(env, cx, "ERR_NAPI_INVALID_TYPEDARRAY_LENGTH", "Invalid typed array length");
            return Err(status(NAPI_INVALID_ARG));
        }
        let view = cx.new_view(ViewInfo { kind: Some(kind), buffer, offset: byte_offset, length }, None)?;
        write(result, to_napi(cx, view)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_dataview(
    env: napi_env,
    length: usize,
    arraybuffer: napi_value,
    byte_offset: usize,
    result: *mut napi_value,
) -> napi_status {
    run_js(env, |env, cx| {
        let buffer = any_buffer(cx, arraybuffer)?.ok_or(status(NAPI_INVALID_ARG))?;
        if length.saturating_add(byte_offset) > cx.bytes(buffer)?.len() {
            let message = "byte_offset + byte_length should be less than or equal to the size in bytes of the array passed in";
            throw_range(env, cx, "ERR_NAPI_INVALID_DATAVIEW_ARGS", message);
            return Err(status(NAPI_PENDING_EXCEPTION));
        }
        let view = cx.new_view(ViewInfo { kind: None, buffer, offset: byte_offset, length }, None)?;
        write(result, to_napi(cx, view)?)
    })
}

/// `value` as a typed array or a `DataView`.
fn view_of(cx: &Cx<'_>, value: napi_value) -> Result<Option<ViewInfo>> {
    let value = from_napi(cx, value)?;
    Ok(cx.as_view(value)?)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_is_typedarray(env: napi_env, value: napi_value, result: *mut bool) -> napi_status {
    run(env, |_, cx| write(result, view_of(cx, value)?.is_some_and(|view| view.kind.is_some())))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_is_dataview(env: napi_env, value: napi_value, result: *mut bool) -> napi_status {
    run(env, |_, cx| write(result, view_of(cx, value)?.is_some_and(|view| view.kind.is_none())))
}

/// Writes what is asked for of a view, and gives where its bytes are.
fn write_view(
    cx: &mut Cx<'_>,
    view: ViewInfo,
    length: *mut usize,
    data: *mut *mut c_void,
    arraybuffer: *mut napi_value,
    byte_offset: *mut usize,
) -> Result<()> {
    if !length.is_null() {
        write(length, view.length)?;
    }
    if !data.is_null() {
        write(data, cx.bytes_mut(view.buffer)?.as_mut_ptr().wrapping_add(view.offset).cast())?;
    }
    if !arraybuffer.is_null() {
        write(arraybuffer, to_napi(cx, view.buffer)?)?;
    }
    if !byte_offset.is_null() {
        write(byte_offset, view.offset)?;
    }
    Ok(())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_typedarray_info(
    env: napi_env,
    typedarray: napi_value,
    kind: *mut c_int,
    length: *mut usize,
    data: *mut *mut c_void,
    arraybuffer: *mut napi_value,
    byte_offset: *mut usize,
) -> napi_status {
    run(env, |_, cx| {
        let view = view_of(cx, typedarray)?.ok_or(status(NAPI_INVALID_ARG))?;
        let element = view.kind.ok_or(status(NAPI_INVALID_ARG))?;
        if !kind.is_null() {
            let at = TYPED_ARRAYS.iter().position(|&kind| kind == element);
            write(kind, at.ok_or(status(NAPI_GENERIC_FAILURE))? as c_int)?;
        }
        write_view(cx, view, length, data, arraybuffer, byte_offset)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_dataview_info(
    env: napi_env,
    dataview: napi_value,
    bytelength: *mut usize,
    data: *mut *mut c_void,
    arraybuffer: *mut napi_value,
    byte_offset: *mut usize,
) -> napi_status {
    run(env, |_, cx| {
        let view = view_of(cx, dataview)?.filter(|view| view.kind.is_none()).ok_or(status(NAPI_INVALID_ARG))?;
        write_view(cx, view, bytelength, data, arraybuffer, byte_offset)
    })
}

/// `Buffer.prototype`; nothing for an embedder without the Node library, whose buffers are
/// plain `Uint8Array`s.
fn buffer_proto(env: &Env, cx: &Cx<'_>) -> Result<Option<JsValue>> {
    Ok(env.library.map(|library| cx.rooted(library.buffer_proto)).transpose()?)
}

/// A Buffer over `length` bytes of `buffer`, given [buffer_proto].
fn buffer_over(cx: &mut Cx<'_>, proto: Option<JsValue>, buffer: ArrayBuffer, offset: usize, length: usize) -> Result<JsValue> {
    Ok(cx.new_view(ViewInfo { kind: Some(ElementKind::Uint8), buffer, offset, length }, proto)?)
}

/// Makes a Buffer of `length` zero bytes, or a copy of `bytes`.
fn new_buffer(env: &Env, cx: &mut Cx<'_>, length: usize, bytes: &[u8], data: *mut *mut c_void, result: *mut napi_value) -> Result<()> {
    let proto = buffer_proto(env, cx)?;
    let buffer = cx.new_buffer(length, false)?;
    let place = cx.bytes_mut(buffer)?;
    place[..bytes.len()].copy_from_slice(bytes);
    if !data.is_null() {
        write(data, place.as_mut_ptr().cast())?;
    }
    let view = buffer_over(cx, proto, buffer, 0, length)?;
    write(result, to_napi(cx, view)?)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_buffer(env: napi_env, size: usize, data: *mut *mut c_void, result: *mut napi_value) -> napi_status {
    run_js(env, |env, cx| new_buffer(env, cx, size, &[], data, result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_buffer_copy(
    env: napi_env,
    length: usize,
    data: *const c_void,
    result_data: *mut *mut c_void,
    result: *mut napi_value,
) -> napi_status {
    run_js(env, |env, cx| {
        let bytes: &[u8] = if length == 0 {
            &[]
        } else if data.is_null() {
            return Err(status(NAPI_INVALID_ARG));
        } else {
            // SAFETY: the addon passes `length` readable bytes.
            unsafe { std::slice::from_raw_parts(data.cast::<u8>(), length) }
        };
        new_buffer(env, cx, length, bytes, result_data, result)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn node_api_create_buffer_from_arraybuffer(
    env: napi_env,
    arraybuffer: napi_value,
    byte_offset: usize,
    byte_length: usize,
    result: *mut napi_value,
) -> napi_status {
    run_js(env, |env, cx| {
        let proto = buffer_proto(env, cx)?;
        let buffer = own_buffer(cx, arraybuffer)?.ok_or(status(NAPI_INVALID_ARG))?;
        if byte_offset.saturating_add(byte_length) > cx.bytes(buffer)?.len() {
            // Node's status is that of the throw.
            throw_range(env, cx, "ERR_OUT_OF_RANGE", "The byte offset + length is out of range");
            return Ok(());
        }
        let view = buffer_over(cx, proto, buffer, byte_offset, byte_length)?;
        write(result, to_napi(cx, view)?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_is_buffer(env: napi_env, value: napi_value, result: *mut bool) -> napi_status {
    run(env, |_, cx| write(result, view_of(cx, value)?.is_some()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_buffer_info(env: napi_env, value: napi_value, data: *mut *mut c_void, length: *mut usize) -> napi_status {
    run(env, |_, cx| {
        let view = view_of(cx, value)?.ok_or(status(NAPI_INVALID_ARG))?;
        write_view(cx, view, std::ptr::null_mut(), data, std::ptr::null_mut(), std::ptr::null_mut())?;
        if !length.is_null() {
            write(length, view.length * view.kind.map_or(1, ElementKind::size))?;
        }
        Ok(())
    })
}

// Version management and the environment.

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_version(env: napi_env, result: *mut u32) -> napi_status {
    run(env, |_, _| write(result, NAPI_VERSION))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_node_version(env: napi_env, result: *mut *const napi_node_version) -> napi_status {
    run(env, |env, _| {
        let version = Box::leak(Box::new(napi_node_version {
            major: env.node / 10_000,
            minor: env.node / 100 % 100,
            patch: env.node % 100,
            release: c"node".as_ptr(),
        }));
        write(result, version as *const napi_node_version)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn node_api_get_module_file_name(env: napi_env, result: *mut *const c_char) -> napi_status {
    run(env, |env, _| write(result, env.filename.as_ptr()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_adjust_external_memory(env: napi_env, change_in_bytes: i64, adjusted_value: *mut i64) -> napi_status {
    run(env, |env, _| {
        let total = env.external_memory.get().saturating_add(change_in_bytes);
        env.external_memory.set(total);
        write(adjusted_value, total)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_module_register(module: *mut napi_module) {
    REGISTERING.with(|cell| cell.set(module));
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_run_script(env: napi_env, script: napi_value, result: *mut napi_value) -> napi_status {
    run_js(env, |env, cx| {
        if result.is_null() {
            return Err(status(NAPI_INVALID_ARG));
        }
        let code = String::from_utf16_lossy(&string_units(cx, script)?);
        match (env.script)(cx, code) {
            Ok(value) => write(result, to_napi(cx, value)?),
            // The exception is left pending, and the status is this one all the same.
            Err(thrown) => {
                env.throw(cx, thrown);
                Err(status(NAPI_GENERIC_FAILURE))
            }
        }
    })
}

/// Vela's loop is not libuv's, and nothing here could stand in for a `uv_loop_t`, so this
/// always fails. An addon that wants the loop can use async work and thread-safe functions.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_uv_event_loop(env: napi_env, uv_loop: *mut *mut c_void) -> napi_status {
    basic(env, |_| Err(status(if uv_loop.is_null() { NAPI_INVALID_ARG } else { NAPI_GENERIC_FAILURE })))
}
