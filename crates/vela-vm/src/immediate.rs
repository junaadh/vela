//! Comparisons with a constant, or of `typeof`, that `Insn::JumpIfIs` and `JumpIfNotIs`
//! hold in the instruction: nothing is loaded or made to be compared.

use crate::{
    heap::Heap,
    value::{EMPTY, TYPE_NAME_IDS, V, Val, type_index},
};
use vela_ir::Op;

/// What a value is tested for. Below the rest, the types: `typeof` is `TYPE_NAMES[n]`.
const TYPES: u16 = 8;
const UNDEFINED: u16 = TYPES;
const NULL: u16 = TYPES + 1;
const FALSE: u16 = TYPES + 2;
const TRUE: u16 = TYPES + 3;
/// `== null`.
const NULLISH: u16 = TYPES + 4;
/// No object, function or class: a primitive, `undefined` or `null`.
pub(crate) const PRIMITIVE: u16 = TYPES + 5;
/// A primitive that is no symbol.
pub(crate) const PLAIN_PART: u16 = TYPES + 6;
const EMPTY_STRING: u16 = TYPES + 7;
/// The number 0: from here on, whole numbers, down to [`LEAST`].
const ZERO: u16 = 1 << 10;
const LEAST: f64 = -((ZERO - EMPTY_STRING - 1) as f64);
const MOST: f64 = (u16::MAX - ZERO) as f64;

/// The test for `x === constant`, or with `loose` `x == constant`.
pub(crate) fn of_constant(constant: &Op, loose: bool) -> Option<u16> {
    Some(match constant {
        Op::Undefined | Op::Null if loose => NULLISH,
        _ if loose => return None,
        Op::Undefined => UNDEFINED,
        Op::Null => NULL,
        Op::ConstBoolean(false) => FALSE,
        Op::ConstBoolean(true) => TRUE,
        Op::ConstString(units) if units.is_empty() => EMPTY_STRING,
        Op::ConstNumber(n) if n.trunc() == *n && (LEAST..=MOST).contains(n) => (f64::from(ZERO) + n) as u16,
        _ => return None,
    })
}

/// The test for `typeof x === name`.
pub(crate) fn of_type(name: &[u16]) -> Option<u16> {
    type_name(name).map(|index| index as u16)
}

/// The place of `units` in `TYPE_NAMES`.
pub(crate) fn type_name(units: &[u16]) -> Option<usize> {
    crate::value::TYPE_NAMES.iter().position(|name| name.len() == units.len() && name.encode_utf16().eq(units.iter().copied()))
}

/// `typeof value`, as an index into `TYPE_NAMES`.
#[inline(always)]
pub(crate) fn type_of(heap: &Heap, value: Val) -> usize {
    match heap.constructor(value) {
        // A class is an object that is `"function"`.
        Some(_) => FUNCTION,
        None => type_index(value),
    }
}

const OBJECT: usize = 1;
pub(crate) const FUNCTION: usize = 5;

/// Whether `value` passes `test`; `None` when that takes a look at the object it is.
#[inline(always)]
pub(crate) fn quick(test: u16, value: Val) -> Option<bool> {
    Some(match test {
        EMPTY_STRING.. => match value.unpack() {
            V::Num(n) => test != EMPTY_STRING && n == f64::from(test) - f64::from(ZERO),
            _ => test == EMPTY_STRING && value == Val::str(EMPTY),
        },
        UNDEFINED => value == Val::UNDEFINED,
        NULL => value == Val::NULL,
        FALSE => value == Val::bool(false),
        TRUE => value == Val::bool(true),
        NULLISH => value == Val::UNDEFINED || value == Val::NULL,
        PRIMITIVE => !matches!(value.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_)),
        PLAIN_PART => matches!(value.unpack(), V::Str(_) | V::Num(_) | V::Bool(_) | V::Null | V::Undefined | V::BigInt(_)),
        _ => match value.unpack() {
            V::Object(_) if usize::from(test) == OBJECT || usize::from(test) == FUNCTION => return None,
            _ => type_index(value) == usize::from(test),
        },
    })
}

#[inline]
pub(crate) fn is(heap: &Heap, test: u16, value: Val) -> bool {
    quick(test, value).unwrap_or_else(|| type_of(heap, value) == usize::from(test))
}

/// The number `test` compares with, if it does.
pub(crate) fn number(test: u16) -> Option<i32> {
    (test > EMPTY_STRING).then(|| i32::from(test) - i32::from(ZERO))
}

/// The one or two values that pass `test`, when those are all.
pub(crate) fn values(test: u16) -> Option<[Val; 2]> {
    Some(match test {
        UNDEFINED => [Val::UNDEFINED; 2],
        NULL => [Val::NULL; 2],
        FALSE => [Val::FALSE; 2],
        TRUE => [Val::TRUE; 2],
        NULLISH => [Val::UNDEFINED, Val::NULL],
        EMPTY_STRING => [Val::str(EMPTY); 2],
        _ => return None,
    })
}

/// The test as JavaScript, with `value` for what is tested.
pub(crate) fn text(test: u16, value: &str) -> String {
    match test {
        UNDEFINED => format!("{value} === undefined"),
        NULL => format!("{value} === null"),
        FALSE => format!("{value} === false"),
        TRUE => format!("{value} === true"),
        NULLISH => format!("{value} == null"),
        PRIMITIVE => format!("{value} is primitive"),
        PLAIN_PART => format!("{value} is primitive and no symbol"),
        EMPTY_STRING => format!("{value} === \"\""),
        _ if test < TYPES => format!("typeof {value} === {:?}", crate::value::TYPE_NAMES[usize::from(test)]),
        _ => format!("{value} === {}", i32::from(test) - i32::from(ZERO)),
    }
}

/// The string constant every program has for `units`, if any: equal ones are then equal
/// bits wherever they come from.
pub(crate) fn shared_string(units: &[u16]) -> Option<u32> {
    if units.is_empty() {
        return Some(EMPTY);
    }
    type_name(units).map(|index| TYPE_NAME_IDS + index as u32)
}
