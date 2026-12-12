//! Built-in functions that have to be Rust: `Math`, number parsing and formatting,
//! string case and trimming, `Object.keys`. The prelude calls them through the
//! `native` instruction, by name; JavaScript code reaches them through the prelude's
//! objects (`Math.floor`, `Number.parseInt`, `"s".toUpperCase()`, ...).

use crate::RunError;
use crate::heap::{Heap, number_units};
use crate::value::{Pool, V, Val, parse_number, to_number};

/// Every native, by the name the prelude calls it with. The loader turns names into
/// indexes into this table.
pub(crate) const NATIVES: &[&str] = &[
    // Math
    "abs", "acos", "acosh", "asin", "asinh", "atan", "atanh", "atan2", "cbrt", "ceil", "clz32",
    "cos", "cosh", "exp", "expm1", "floor", "fround", "hypot", "imul", "log", "log1p", "log10",
    "log2", "max", "min", "pow", "random", "round", "sign", "sin", "sinh", "sqrt", "tan", "tanh",
    "trunc",
    // Conversions and parsing
    "toNumber", "toString", "parseFloat", "parseInt", "toFixed", "numberToString",
    // Strings
    "fromCharCode", "charCodeAt", "toUpperCase", "toLowerCase", "trim", "trimStart", "trimEnd",
    "split",
    // Objects and arrays
    "isArray", "keys", "forInKeys", "deleteProperty",
    // Names
    "notDefined", "assignConst",
    // Classes
    "classCall",
    // Property attributes
    "defineProperty", "propertyFlags", "ownNames", "restrict", "restricted",
    "defineAccessor", "accessorPair", "superGet", "classParent",
    "prototypeOf", "setPrototype", "createObject", "setIntrinsic",
    // Symbols
    "newSymbol", "symbolDescription", "ownSymbols",
    // Holes
    "holey", "pushHole",
    // Map and Set
    "newPrivateSymbol", "collectionNew", "collectionGet", "collectionHas", "collectionSet",
    "collectionDelete", "collectionClear", "collectionSize", "collectionNext", "collectionPin",
    // Modules
    "sealNamespace",
    // Generators
    "taskState", "taskEnd",
    // Promises
    "isConstructor", "getterOf",
];

/// The index of native `name`.
pub(crate) fn lookup(name: &str) -> Option<u32> {
    NATIVES.iter().position(|&n| n == name).map(|i| i as u32)
}

/// Calls native `id` with `args`.
pub(crate) fn call(heap: &mut Heap, pool: Pool<'_>, id: u32, args: &[Val]) -> Result<Val, RunError> {
    let arg = |i: usize| args.get(i).copied().unwrap_or(Val::UNDEFINED);
    let name = NATIVES
        .get(id as usize)
        .ok_or(RunError::InvalidOperation("unknown native"))?;
    let num = |heap: &Heap, i: usize| to_number(pool, heap, arg(i));
    let math1 = |heap: &Heap, f: fn(f64) -> f64| -> Result<Val, RunError> {
        Ok(Val::num(f(num(heap, 0)?)))
    };
    match *name {
        "abs" => math1(heap, f64::abs),
        "acos" => math1(heap, f64::acos),
        "acosh" => math1(heap, f64::acosh),
        "asin" => math1(heap, f64::asin),
        "asinh" => math1(heap, f64::asinh),
        "atan" => math1(heap, f64::atan),
        "atanh" => math1(heap, f64::atanh),
        "atan2" => Ok(Val::num(num(heap, 0)?.atan2(num(heap, 1)?))),
        "cbrt" => math1(heap, f64::cbrt),
        "ceil" => math1(heap, f64::ceil),
        "clz32" => Ok(Val::num(f64::from(to_uint32(num(heap, 0)?).leading_zeros()))),
        "cos" => math1(heap, f64::cos),
        "cosh" => math1(heap, f64::cosh),
        "exp" => math1(heap, f64::exp),
        "expm1" => math1(heap, f64::exp_m1),
        "floor" => math1(heap, f64::floor),
        "fround" => math1(heap, |x| f64::from(x as f32)),
        "hypot" => {
            let mut values = Vec::with_capacity(args.len());
            for i in 0..args.len() {
                values.push(num(heap, i)?);
            }
            Ok(Val::num(if values.iter().any(|v| v.is_infinite()) {
                f64::INFINITY
            } else {
                values.iter().map(|v| v * v).sum::<f64>().sqrt()
            }))
        }
        "imul" => {
            let (a, b) = (to_uint32(num(heap, 0)?) as i32, to_uint32(num(heap, 1)?) as i32);
            Ok(Val::num(f64::from(a.wrapping_mul(b))))
        }
        "log" => math1(heap, f64::ln),
        "log1p" => math1(heap, f64::ln_1p),
        "log10" => math1(heap, f64::log10),
        "log2" => math1(heap, f64::log2),
        "max" | "min" => {
            let max = *name == "max";
            let mut best = if max { f64::NEG_INFINITY } else { f64::INFINITY };
            for i in 0..args.len() {
                let v = num(heap, i)?;
                let better = if v.is_nan() || best.is_nan() {
                    v.is_nan()
                } else if v == best {
                    // +0 beats -0 for max, -0 beats +0 for min.
                    v.is_sign_negative() != max && best.is_sign_negative() == max
                } else {
                    (v > best) == max
                };
                if better {
                    best = v;
                }
            }
            Ok(Val::num(best))
        }
        "pow" => Ok(Val::num(crate::value::pow(num(heap, 0)?, num(heap, 1)?))),
        "random" => Ok(Val::num(heap.random())),
        "round" => math1(heap, |x| {
            // Halves round up, toward +Infinity; the sign of zero is kept.
            if !x.is_finite() || x == 0.0 {
                return x;
            }
            let floor = x.floor();
            let r = if x - floor >= 0.5 { floor + 1.0 } else { floor };
            if r == 0.0 && x < 0.0 { -0.0 } else { r }
        }),
        "sign" => math1(heap, |x| if x.is_nan() || x == 0.0 { x } else { x.signum() }),
        "sin" => math1(heap, f64::sin),
        "sinh" => math1(heap, f64::sinh),
        "sqrt" => math1(heap, f64::sqrt),
        "tan" => math1(heap, f64::tan),
        "tanh" => math1(heap, f64::tanh),
        "trunc" => math1(heap, f64::trunc),

        "toNumber" => Ok(Val::num(num(heap, 0)?)),
        "toString" => {
            let text = heap.to_units(pool, arg(0))?;
            heap.alloc_str(&text)
        }
        "parseFloat" => {
            let text = heap.to_units(pool, arg(0))?;
            Ok(Val::num(parse_float(&text)))
        }
        "parseInt" => {
            let text = heap.to_units(pool, arg(0))?;
            let radix = match arg(1).unpack() {
                V::Undefined => 0,
                _ => to_uint32(num(heap, 1)?) as i32,
            };
            Ok(Val::num(parse_int(&text, radix)))
        }
        "toFixed" => {
            let x = num(heap, 0)?;
            let digits = num(heap, 1)?;
            let digits = if digits.is_nan() { 0.0 } else { digits.trunc() };
            if !(0.0..=100.0).contains(&digits) {
                return Err(RunError::InvalidOperation("toFixed() digits out of range"));
            }
            let text: Vec<u16> = to_fixed(x, digits as usize).encode_utf16().collect();
            heap.alloc_str(&text)
        }
        "numberToString" => {
            let x = num(heap, 0)?;
            let radix = match arg(1).unpack() {
                V::Undefined => 10.0,
                _ => num(heap, 1)?.trunc(),
            };
            if !(2.0..=36.0).contains(&radix) {
                return Err(RunError::InvalidOperation("toString() radix must be between 2 and 36"));
            }
            let text = if radix == 10.0 {
                let mut out = Vec::new();
                number_units(x, &mut out);
                out
            } else {
                radix_string(x, radix as u32).encode_utf16().collect()
            };
            heap.alloc_str(&text)
        }

        "fromCharCode" => {
            let mut text = Vec::with_capacity(args.len());
            for i in 0..args.len() {
                text.push(to_uint32(num(heap, i)?) as u16);
            }
            heap.alloc_str(&text)
        }
        "charCodeAt" => {
            let text = heap.to_units(pool, arg(0))?;
            let i = num(heap, 1)?;
            let i = if i.is_nan() { 0.0 } else { i.trunc() };
            Ok(Val::num(if i >= 0.0 && (i as usize) < text.len() {
                f64::from(text[i as usize])
            } else {
                f64::NAN
            }))
        }
        "toUpperCase" | "toLowerCase" => {
            let text = String::from_utf16_lossy(&heap.to_units(pool, arg(0))?);
            let text = if *name == "toUpperCase" {
                text.to_uppercase()
            } else {
                text.to_lowercase()
            };
            let text: Vec<u16> = text.encode_utf16().collect();
            heap.alloc_str(&text)
        }
        "trim" | "trimStart" | "trimEnd" => {
            let text = heap.to_units(pool, arg(0))?;
            let mut start = 0;
            let mut end = text.len();
            if *name != "trimEnd" {
                while start < end && is_space(text[start]) {
                    start += 1;
                }
            }
            if *name != "trimStart" {
                while end > start && is_space(text[end - 1]) {
                    end -= 1;
                }
            }
            heap.alloc_str(&text[start..end])
        }
        "split" => {
            let text = heap.to_units(pool, arg(0))?;
            let limit = match arg(2).unpack() {
                V::Undefined => u32::MAX,
                _ => to_uint32(num(heap, 2)?),
            } as usize;
            let mut parts: Vec<Vec<u16>> = Vec::new();
            match arg(1).unpack() {
                V::Undefined => parts.push(text),
                _ => {
                    let separator = heap.to_units(pool, arg(1))?;
                    if separator.is_empty() {
                        parts.extend(text.iter().map(|&unit| vec![unit]));
                    } else {
                        let mut start = 0;
                        let mut i = 0;
                        while i + separator.len() <= text.len() {
                            if text[i..].starts_with(&separator) {
                                parts.push(text[start..i].to_vec());
                                i += separator.len();
                                start = i;
                            } else {
                                i += 1;
                            }
                        }
                        parts.push(text[start..].to_vec());
                    }
                }
            }
            parts.truncate(limit);
            let mut values = Vec::with_capacity(parts.len());
            for part in parts {
                values.push(heap.alloc_str(&part)?);
            }
            heap.new_array(values.into_iter())
        }

        "isArray" => Ok(Val::bool(matches!(arg(0).unpack(), V::Array(_)))),
        "keys" => {
            let keys = heap.own_keys(pool, arg(0))?;
            heap.new_array(keys.into_iter())
        }
        // Reading or assigning a name nothing declares: a `ReferenceError` when it runs.
        "notDefined" => {
            let name = String::from_utf16_lossy(&heap.to_units(pool, arg(0))?);
            Err(RunError::Detailed {
                error: "is not defined",
                message: format!("{name} is not defined"),
            })
        }
        "assignConst" => {
            let name = String::from_utf16_lossy(&heap.to_units(pool, arg(0))?);
            Err(RunError::Detailed {
                error: "assignment to a constant",
                message: format!("cannot assign to '{name}': it is a constant"),
            })
        }
        // `classCall(class, how)`: a built-in class callable without `new`; `how` is 1 to
        // run its constructor with no `this`, 2 to construct.
        // Whether `new` may call function `value` (a class, or a constructible function).
        "isConstructor" => Ok(Val::bool(heap.constructible(pool, arg(0)))),
        // `getterOf(object, key)`: the getter of an own accessor property, or `undefined`.
        "getterOf" => {
            let atom = heap.key(pool, arg(1))?;
            heap.getter_of(arg(0), atom)
        }
        "classCall" => {
            let how = match arg(1).as_num() {
                Some(2.0) => crate::heap::ClassCall::Construct,
                _ => crate::heap::ClassCall::Constructor,
            };
            heap.set_class_call(arg(0), how);
            Ok(Val::UNDEFINED)
        }
        // `defineProperty(object, key, value, flags)`: a data property with attributes.
        "defineProperty" => {
            let atom = heap.key(pool, arg(1))?;
            let flags = arg(3).as_num().unwrap_or(0.0) as u8;
            heap.define(pool, arg(0), atom, arg(2), flags)?;
            Ok(arg(0))
        }
        // `defineAccessor(object, key, getter, setter, which, flags)`: `which` says which of
        // the two is given (1 the getter, 2 the setter, 3 both).
        "defineAccessor" => {
            let atom = heap.key(pool, arg(1))?;
            let which = arg(4).as_num().unwrap_or(3.0) as u8;
            let flags = arg(5).as_num().unwrap_or(0.0) as u8;
            heap.define_accessor(pool, arg(0), atom, arg(2), arg(3), which, flags)?;
            Ok(arg(0))
        }
        "prototypeOf" => heap.prototype_of(pool, arg(0)),
        "newSymbol" => heap.new_symbol(pool, arg(0)),
        "holey" => Ok(Val::bool(heap.holey(arg(0)))),
        "newPrivateSymbol" => heap.new_private_symbol(pool, arg(0)),
        "sealNamespace" => heap.seal_namespace(pool, arg(0)),
        "taskState" => Ok(heap.task_state(arg(0))),
        "taskEnd" => {
            heap.end_task(arg(0));
            Ok(Val::UNDEFINED)
        }
        "collectionNew" => heap.collection_new(arg(0).as_num().unwrap_or(1.0) as u32),
        "collectionGet" => heap.collection_get(pool, arg(0), arg(1)),
        "collectionHas" => heap.collection_has(pool, arg(0), arg(1)).map(Val::bool),
        "collectionSet" => heap.collection_set(pool, arg(0), arg(1), arg(2)).map(|()| arg(0)),
        "collectionDelete" => heap.collection_delete(pool, arg(0), arg(1)).map(Val::bool),
        "collectionClear" => heap.collection_clear(arg(0)).map(|()| Val::UNDEFINED),
        "collectionSize" => heap.collection_size(arg(0)).map(|n| Val::num(f64::from(n))),
        "collectionNext" => heap.collection_next(arg(0), arg(1)).map(Val::num),
        "collectionPin" => heap.collection_pin(arg(0), arg(1)).map(|()| Val::UNDEFINED),
        "pushHole" => heap.push_hole(arg(0)).map(|()| arg(0)),
        "symbolDescription" => Ok(heap.symbol_description(arg(0))),
        "ownSymbols" => {
            let symbols = heap.own_symbols(pool, arg(0))?;
            heap.new_array(symbols.into_iter())
        }
        // `setIntrinsic(index, value)`: a prototype the prelude registers early.
        "setIntrinsic" => {
            heap.set_intrinsic(arg(0).as_num().unwrap_or(-1.0) as usize, arg(1));
            Ok(Val::UNDEFINED)
        }
        "setPrototype" => {
            heap.set_prototype(pool, arg(0), arg(1))?;
            Ok(arg(0))
        }
        // `Object.create(proto)`: `proto` an object or `null`.
        "createObject" => {
            let proto = heap.as_object(pool, arg(0))?;
            match proto.unpack() {
                V::Object(_) | V::Null => heap.new_object_proto(proto),
                _ => Err(RunError::InvalidOperation("a prototype must be an object or null")),
            }
        }
        // `classParent(class, parent)`: the class inherits `parent`'s static members, or
        // `Function.prototype`'s when `parent` is undefined.
        "classParent" => {
            heap.set_class_parent(pool, arg(0), arg(1))?;
            Ok(arg(0))
        }
        // `superGet(home, key, this)`: `super[key]`, read on `home`, a getter run on `this`.
        "superGet" => {
            let atom = heap.key(pool, arg(1))?;
            heap.get_on(pool, arg(0), atom, arg(2))
        }
        // `accessorPair(object, key)`: `[getter, setter]` of an own accessor, or undefined.
        "accessorPair" => {
            let atom = heap.key(pool, arg(1))?;
            heap.accessor_pair(pool, arg(0), atom)
        }
        // `propertyFlags(object, key)`: an own property's attributes, or -1 without one.
        "propertyFlags" => {
            let atom = heap.key(pool, arg(1))?;
            let flags = heap.own_flags(pool, arg(0), atom)?;
            Ok(Val::num(flags.map_or(-1.0, f64::from)))
        }
        // `Object.getOwnPropertyNames`.
        "ownNames" => {
            let names = heap.own_names(pool, arg(0), true)?;
            heap.new_array(names.into_iter())
        }
        // `restrict(object, level)`: preventExtensions (1), seal (2) or freeze (3).
        "restrict" => {
            let level = arg(1).as_num().unwrap_or(3.0) as u8;
            heap.restrict(pool, arg(0), level)?;
            Ok(arg(0))
        }
        // `restricted(object, level)`: !isExtensible (1), isSealed (2), isFrozen (3).
        "restricted" => {
            let level = arg(1).as_num().unwrap_or(3.0) as u8;
            Ok(Val::bool(heap.restricted(pool, arg(0), level)?))
        }
        "deleteProperty" => {
            heap.delete(pool, arg(0), arg(1))?;
            Ok(Val::bool(true))
        }
        // `for...in`: own and inherited enumerable keys; nothing for `null` and `undefined`.
        "forInKeys" => {
            let keys = heap.for_in_keys(pool, arg(0))?;
            heap.new_array(keys.into_iter())
        }
        _ => Err(RunError::InvalidOperation("unknown native")),
    }
}

/// ToUint32.
fn to_uint32(n: f64) -> u32 {
    if !n.is_finite() {
        return 0;
    }
    n.trunc().rem_euclid(4_294_967_296.0) as u32
}

/// JavaScript's white space and line terminators, as `trim` removes them.
fn is_space(unit: u16) -> bool {
    matches!(
        unit,
        0x09 | 0x0a | 0x0b | 0x0c | 0x0d | 0x20 | 0xa0 | 0x1680 | 0x2000..=0x200a
            | 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000 | 0xfeff
    )
}

/// `parseFloat`: the longest prefix, after white space, that reads as a decimal number.
fn parse_float(text: &[u16]) -> f64 {
    let text: String = String::from_utf16_lossy(text);
    let text = text.trim_start_matches(|c: char| c.len_utf16() == 1 && is_space(c as u16));
    let bytes = text.as_bytes();
    let mut end = 0;
    if matches!(bytes.first(), Some(b'+' | b'-')) {
        end += 1;
    }
    if text[end..].starts_with("Infinity") {
        return if bytes.first() == Some(&b'-') { f64::NEG_INFINITY } else { f64::INFINITY };
    }
    let digits = |end: &mut usize| {
        let start = *end;
        while bytes.get(*end).is_some_and(u8::is_ascii_digit) {
            *end += 1;
        }
        *end > start
    };
    let mut any = digits(&mut end);
    if bytes.get(end) == Some(&b'.') {
        let mut after = end + 1;
        if digits(&mut after) || any {
            any = true;
            end = after;
        }
    }
    if !any {
        return f64::NAN;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let mut after = end + 1;
        if matches!(bytes.get(after), Some(b'+' | b'-')) {
            after += 1;
        }
        if digits(&mut after) {
            end = after;
        }
    }
    let units: Vec<u16> = text[..end].encode_utf16().collect();
    parse_number(&units)
}

/// `parseInt`: digits in `radix` (0: 10, or 16 after `0x`) after white space and a sign.
fn parse_int(text: &[u16], radix: i32) -> f64 {
    let mut i = 0;
    while i < text.len() && is_space(text[i]) {
        i += 1;
    }
    let mut sign = 1.0;
    if i < text.len() && (text[i] == u16::from(b'+') || text[i] == u16::from(b'-')) {
        if text[i] == u16::from(b'-') {
            sign = -1.0;
        }
        i += 1;
    }
    let mut radix = radix;
    let hex_prefix = text.len() >= i + 2
        && text[i] == u16::from(b'0')
        && (text[i + 1] == u16::from(b'x') || text[i + 1] == u16::from(b'X'));
    if radix == 0 {
        radix = 10;
        if hex_prefix {
            radix = 16;
            i += 2;
        }
    } else if radix == 16 && hex_prefix {
        i += 2;
    }
    if !(2..=36).contains(&radix) {
        return f64::NAN;
    }
    let mut value = 0.0;
    let mut any = false;
    while let Some(digit) = text
        .get(i)
        .and_then(|&unit| char::from_u32(u32::from(unit)))
        .and_then(|c| c.to_digit(radix as u32))
    {
        value = value * f64::from(radix) + f64::from(digit);
        any = true;
        i += 1;
    }
    if any { sign * value } else { f64::NAN }
}

/// `x.toFixed(digits)`: halves round away from zero, as the exact value decides.
fn to_fixed(x: f64, digits: usize) -> String {
    if !x.is_finite() || x.abs() >= 1e21 {
        let mut out = Vec::new();
        number_units(x, &mut out);
        return String::from_utf16_lossy(&out);
    }
    // Rust prints the exact decimal value; round it here, half up in magnitude.
    let exact = format!("{:.*}", digits + 60, x.abs());
    let (whole, fraction) = exact.split_once('.').unwrap_or((&exact, ""));
    let mut kept: Vec<u8> = whole.bytes().chain(fraction.bytes().take(digits)).collect();
    if fraction.as_bytes().get(digits).is_some_and(|&d| d >= b'5') {
        let mut i = kept.len();
        loop {
            if i == 0 {
                kept.insert(0, b'1');
                break;
            }
            i -= 1;
            if kept[i] == b'9' {
                kept[i] = b'0';
            } else {
                kept[i] += 1;
                break;
            }
        }
    }
    let split = kept.len() - digits;
    let mut out = String::new();
    if x < 0.0 && kept.iter().any(|&d| d != b'0') {
        out.push('-');
    }
    out.push_str(std::str::from_utf8(&kept[..split]).unwrap_or("0"));
    if digits > 0 {
        out.push('.');
        out.push_str(std::str::from_utf8(&kept[split..]).unwrap_or(""));
    }
    out
}

/// `x.toString(radix)` for a radix other than 10: the integer part exactly, then up to
/// 20 fraction digits.
fn radix_string(x: f64, radix: u32) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x < 0.0 { "-Infinity" } else { "Infinity" }.into();
    }
    let digit = |d: u32| char::from_digit(d, radix).unwrap_or('0');
    let mut whole = x.abs().trunc();
    let mut fraction = x.abs() - whole;
    let mut digits = Vec::new();
    while whole >= 1.0 {
        digits.push(digit((whole % f64::from(radix)) as u32));
        whole = (whole / f64::from(radix)).trunc();
    }
    if digits.is_empty() {
        digits.push('0');
    }
    let mut out: String = digits.iter().rev().collect();
    if fraction > 0.0 {
        out.push('.');
        for _ in 0..20 {
            fraction *= f64::from(radix);
            let d = fraction.trunc();
            out.push(digit(d as u32));
            fraction -= d;
            if fraction == 0.0 {
                break;
            }
        }
    }
    if x < 0.0 {
        out.insert(0, '-');
    }
    out
}
