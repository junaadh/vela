//! Internal value representation. A `Val` is 8 bytes and `Copy`, NaN-boxed: a number is
//! its own IEEE bits, and every other value is a tag in the top 16 bits over a 48-bit
//! payload, in bit patterns no number uses. Strings, closures and cells are indices into
//! the collected [`Heap`].

use std::borrow::Cow;
use crate::{Fault, RunError};
use crate::heap::Heap;
use crate::heap::buffers::ElementKind;
use crate::heap::bigint::Operand;
use vela_ir::NumericOp;

/// A string constant's code units: a range of the program's pool.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Str {
    pub start: u32,
    pub len: u32,
}

/// The id of `""`, the first of every program's string constants. Every empty string is
/// this one, so truthiness needs no lookup.
pub(crate) const EMPTY: u32 = 0;
/// The ids of `TYPE_NAMES`, which follow `""`.
pub(crate) const TYPE_NAME_IDS: u32 = 1;
/// `"[object Object]"`, after the `TYPE_NAMES`: what an object converts to.
pub(crate) const OBJECT_STRING: u32 = TYPE_NAME_IDS + TYPE_NAMES.len() as u32;
/// `"default"`, the hint `+` and `==` convert an object with.
pub(crate) const DEFAULT_STRING: u32 = OBJECT_STRING + 1;
/// `"[object Array]"`, what `Object.prototype.toString` says of an array: the last of the
/// strings every program starts with.
pub(crate) const ARRAY_STRING: u32 = DEFAULT_STRING + 1;
/// Interned property names the VM itself uses, first in every program's table.
pub(crate) const LENGTH: u32 = 0;
pub(crate) const PUSH: u32 = 1;
pub(crate) const POP: u32 = 2;
pub(crate) const JOIN: u32 = 3;
pub(crate) const INDEX_OF: u32 = 4;
pub(crate) const INCLUDES: u32 = 5;
pub(crate) const SLICE: u32 = 6;
pub(crate) const PROTOTYPE: u32 = 7;
pub(crate) const ENUMERABLE: u32 = 8;
pub(crate) const CONFIGURABLE: u32 = 9;
pub(crate) const VALUE: u32 = 10;
pub(crate) const WRITABLE: u32 = 11;
pub(crate) const GET: u32 = 12;
pub(crate) const SET: u32 = 13;
pub(crate) const NEXT: u32 = 14;
pub(crate) const RETURN: u32 = 15;
pub(crate) const VALUE_OF: u32 = 16;
pub(crate) const TO_STRING: u32 = 17;
pub(crate) const TO_JSON: u32 = 18;
pub(crate) const ADD: u32 = 19;
pub(crate) const STACK: u32 = 20;
pub(crate) const NAME: u32 = 21;
// Of the built-ins that compiled code does itself ([crate::tier::Like]).
pub(crate) const SQRT: u32 = 22;
pub(crate) const ABS: u32 = 23;
pub(crate) const FLOOR: u32 = 24;
pub(crate) const CEIL: u32 = 25;
pub(crate) const TRUNC: u32 = 26;
pub(crate) const MIN: u32 = 27;
pub(crate) const MAX: u32 = 28;
pub(crate) const IMUL: u32 = 29;
pub(crate) const FROUND: u32 = 30;
pub(crate) const CLZ32: u32 = 31;
/// The first of `DataView`'s get methods, its set methods after them (see [DATA_KINDS]).
pub(crate) const DATA_GETS: u32 = 32;
/// The element kinds of the methods from [DATA_GETS] on, in their order.
pub(crate) const DATA_KINDS: [ElementKind; 8] = {
    use ElementKind::{Float32, Float64, Int8, Int16, Int32, Uint8, Uint16, Uint32};
    [Int8, Uint8, Int16, Uint16, Int32, Uint32, Float32, Float64]
};
/// Of the methods of strings that loops do by [crate::tier::Op::UnitAt].
pub(crate) const CHAR_CODE_AT: u32 = 48;
pub(crate) const CODE_POINT_AT: u32 = 49;
/// The global whose functions code calls by their names.
pub(crate) const MATH_GLOBAL: u32 = 50;
pub(crate) const ROUND: u32 = 51;
pub(crate) const SIGN: u32 = 52;
/// The first of the functions of [crate::tier::MATH], in their order.
pub(crate) const MATH_NAMES: u32 = 53;
/// `Array.isArray`'s, which code does itself.
pub(crate) const IS_ARRAY: u32 = MATH_NAMES + 22;
pub(crate) const ATOM_NAMES: [&str; 76] = [
    "length",
    "push",
    "pop",
    "join",
    "indexOf",
    "includes",
    "slice",
    "prototype",
    "enumerable",
    "configurable",
    "value",
    "writable",
    "get",
    "set",
    "next",
    "return",
    "valueOf",
    "toString",
    "toJSON",
    "add",
    "stack",
    "name",
    "sqrt",
    "abs",
    "floor",
    "ceil",
    "trunc",
    "min",
    "max",
    "imul",
    "fround",
    "clz32",
    "getInt8",
    "getUint8",
    "getInt16",
    "getUint16",
    "getInt32",
    "getUint32",
    "getFloat32",
    "getFloat64",
    "setInt8",
    "setUint8",
    "setInt16",
    "setUint16",
    "setInt32",
    "setUint32",
    "setFloat32",
    "setFloat64",
    "charCodeAt",
    "codePointAt",
    "Math",
    "round",
    "sign",
    "acos",
    "acosh",
    "asin",
    "asinh",
    "atan",
    "atanh",
    "atan2",
    "cbrt",
    "cos",
    "cosh",
    "exp",
    "expm1",
    "log",
    "log1p",
    "log10",
    "log2",
    "pow",
    "sin",
    "sinh",
    "tan",
    "tanh",
    "hypot",
    "isArray",
];

/// The largest number bits. Arithmetic on canonical NaNs only makes canonical NaNs (on
/// x86-64 `0xFFF8…`, on AArch64 `0x7FF8…`), so every number is at most this; values from
/// outside go through [`Val::num_canonical`].
pub(crate) const NUM_MAX: u64 = 0xFFF8_0000_0000_0000;

/// Which form of number a value's bits hold, and the `i32` itself. Read through `rb!`,
/// the value loads into an integer register: a float's value is loaded apart (`rf!`).
#[derive(Clone, Copy)]
pub(crate) enum Split {
    Int(i32),
    Float,
    Other,
}

/// A bitwise operator's result as a value: its `i32` form when it has one.
pub(crate) trait IntResult {
    fn into_val(self) -> Val;
}

impl IntResult for i32 {
    #[inline(always)]
    fn into_val(self) -> Val {
        Val::int(self)
    }
}

impl IntResult for u32 {
    #[inline(always)]
    fn into_val(self) -> Val {
        i32::try_from(self).map_or(Val::num(f64::from(self)), Val::int)
    }
}

impl Split {

    /// A value's bits, split.
    #[inline(always)]
    pub(crate) fn of(bits: u64) -> Split {
        if bits >> 47 == INT_TOP {
            Split::Int(bits as u32 as i32)
        } else if bits <= NUM_MAX {
            Split::Float
        } else {
            Split::Other
        }
    }
}
/// A BigInt: with `SMALL_BIGINT`, the value itself in the low 47 payload bits (two's
/// complement); otherwise one more than its index in the heap's BigInt table, so the
/// payload is never 0 (`NUM_MAX` itself is a number). Every BigInt that fits is small and
/// every other is interned, so two BigInts are equal exactly when their bits are.
const TAG_BIGINT: u64 = 0xFFF8;
const SMALL_BIGINT: u64 = 1 << 47;
/// The range of BigInts held in the value.
pub(crate) const SMALL_MIN: i64 = -(1 << 46);
pub(crate) const SMALL_MAX: i64 = (1 << 46) - 1;
const TAG_SHIFT: u32 = 48;
const PAYLOAD: u64 = (1 << TAG_SHIFT) - 1;
/// Payloads 0 to 5: undefined, null, false, true, uninitialized, an array hole; from `SYMBOL_BASE`, a
/// symbol by its index in the heap's symbol table.
const TAG_SPECIAL: u64 = 0xFFF9;
const SYMBOL_BASE: u64 = 16;
/// A number that is an `i32` (not `-0`): with this bit in a special's payload, the value
/// in the low 32 bits. Integer arithmetic makes these, without going through `f64`; every
/// reader that asks for a number gets it as one (`as_num`, `unpack`), so the two forms
/// of one number are the same value everywhere but in their bits.
const INT_BIT: u64 = 1 << 47;
/// The top 17 bits of an `i32` number: `TAG_SPECIAL` and `INT_BIT`.
pub(crate) const INT_TOP: u64 = TAG_SPECIAL << 1 | 1;
/// A string constant's id, or, with `SHORT_BIT`, a short string itself: its length from bit
/// 40, its units in the low 40 bits (Swift's small strings).
pub(crate) const TAG_STR: u64 = 0xFFFA;
pub(crate) const SHORT_BIT: u64 = 1 << 47;
pub(crate) const TAG_FN: u64 = 0xFFFB;
pub(crate) const TAG_CLOSURE: u64 = 0xFFFC;
pub(crate) const TAG_CELL: u64 = 0xFFFD;
/// A heap string: its block in the high 24 payload bits, its length in the low 24.
pub(crate) const TAG_HEAP_STR: u64 = 0xFFFE;
/// An object, by index in the heap's object slab; with `ARRAY_BIT`, an array, by index in
/// the array slab.
pub(crate) const TAG_OBJECT: u64 = 0xFFFF;
const ARRAY_BIT: u64 = 1 << 47;

/// Held as a `u64`, so a value loads, stores and moves in integer registers: an `i32`
/// written by one handler and copied or read by the next never crosses to the float
/// registers and back, which costs forwarding cycles. Float arithmetic loads its operands
/// as floats itself (`rf!` in the threaded interpreter).
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(transparent)]
pub(crate) struct Val(u64);

/// Bit equality: the same value, not JavaScript equality (`NaN` equals itself here).
impl PartialEq for Val {
    #[inline(always)]
    fn eq(&self, other: &Val) -> bool {
        self.bits() == other.bits()
    }
}

impl Eq for Val {}

impl Default for Val {
    fn default() -> Self {
        Val::UNDEFINED
    }
}

const _: () = assert!(std::mem::size_of::<Val>() == 8);

/// The most units a value holds itself.
pub(crate) const MAX_SHORT: usize = 5;

/// A string of 1 to `MAX_SHORT` one-byte units, held in the value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Short {
    /// Zero past `len`, so equal strings are equal bits.
    units: [u8; MAX_SHORT],
    len: u8,
}

impl Short {
    #[inline(always)]
    pub(crate) fn len(self) -> u32 {
        u32::from(self.len)
    }

    /// `None` for an empty string (always `EMPTY`) or one too long.
    #[inline]
    pub(crate) fn new(text: &[u8]) -> Option<Short> {
        if text.is_empty() {
            return None;
        }
        let mut units = [0; MAX_SHORT];
        units.get_mut(..text.len())?.copy_from_slice(text);
        Some(Short { units, len: text.len() as u8 })
    }

    /// Of `units`, if they are few and each fits a byte: one pass, and no copy of a
    /// length the compiler cannot see.
    #[inline]
    pub(crate) fn narrowed(units: &[u16]) -> Option<Short> {
        if units.is_empty() || units.len() > MAX_SHORT {
            return None;
        }
        let (mut bytes, mut all) = ([0; MAX_SHORT], 0);
        for (byte, &unit) in bytes.iter_mut().zip(units) {
            *byte = unit as u8;
            all |= unit;
        }
        (all < 256).then_some(Short { units: bytes, len: units.len() as u8 })
    }

    /// The string of the units before the first zero, of which there is at least one.
    #[inline(always)]
    pub(crate) fn from_padded(units: [u8; MAX_SHORT]) -> Short {
        let len = units.iter().filter(|&&unit| unit != 0).count();
        Short { units, len: len as u8 }
    }

    #[inline(always)]
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.units[..usize::from(self.len).min(MAX_SHORT)]
    }
}

/// A string: a program constant, a short one, or a prefix of a heap block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum S {
    Const(u32),
    Short(Short),
    Heap { block: u32, len: u32 },
}

/// A BigInt as a [`Val`] holds it: small, or by index in the heap's table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Big {
    Small(i64),
    Heap(u32),
}

/// A decoded [`Val`], for `match`.
#[derive(Clone, Copy, Debug)]
pub(crate) enum V {
    Undefined,
    Null,
    Bool(bool),
    Num(f64),
    Str(S),
    /// A function with no captures, by function index.
    Fn(u32),
    /// A closure record in the execution heap.
    Closure(u32),
    /// Temporal dead zone marker for a declared but uninitialized local.
    Uninit,
    /// A frame slot holding a captured binding stored in the cell arena.
    Cell(u32),
    /// An object in the heap.
    Object(u32),
    /// An array in the heap.
    Array(u32),
    /// A symbol, by its index in the heap's symbol table.
    Symbol(u32),
    BigInt(Big),
}

impl Val {
    pub(crate) const UNDEFINED: Val = Val::tagged(TAG_SPECIAL, 0);
    pub(crate) const NULL: Val = Val::tagged(TAG_SPECIAL, 1);
    pub(crate) const FALSE: Val = Val::tagged(TAG_SPECIAL, 2);
    pub(crate) const TRUE: Val = Val::tagged(TAG_SPECIAL, 3);
    pub(crate) const UNINIT: Val = Val::tagged(TAG_SPECIAL, 4);
    /// An array element that is not there (`[1, , 3]`, `delete a[i]`, `a.length = 9`).
    /// Only ever stored in an array; reads see `undefined` (or what the prototype has).
    pub(crate) const HOLE: Val = Val::tagged(TAG_SPECIAL, 5);

    /// The number `i`, in its integer form.
    #[inline(always)]
    pub(crate) const fn int(i: i32) -> Val {
        Val::tagged(TAG_SPECIAL, INT_BIT | i as u32 as u64)
    }

    /// The number, if this is one in its integer form.
    #[inline(always)]
    pub(crate) const fn as_int(self) -> Option<i32> {
        if self.bits() >> 47 == INT_TOP { Some(self.bits() as u32 as i32) } else { None }
    }

    /// The number `n` in its integer form when it is an `i32` other than `-0`, else as
    /// it is: for constants, which are made once.
    pub(crate) fn num_compact(n: f64) -> Val {
        let i = n as i32;
        if f64::from(i) == n && (i != 0 || n.to_bits() == 0) { Val::int(i) } else { Val::num(n) }
    }

    /// Symbol `id` of the heap's table.
    pub(crate) const fn symbol(id: u32) -> Val {
        Val::tagged(TAG_SPECIAL, SYMBOL_BASE + id as u64)
    }

    /// The value with these bits, which are of one.
    #[inline(always)]
    pub(crate) const fn from_raw(bits: u64) -> Val {
        Val(bits)
    }

    /// The NaN-boxed bits: one value's identity.
    #[inline(always)]
    pub(crate) const fn raw_bits(self) -> u64 {
        self.bits()
    }

    /// `undefined` for a hole, else the value itself.
    #[inline(always)]
    pub(crate) fn unhole(self) -> Val {
        if self == Val::HOLE { Val::UNDEFINED } else { self }
    }

    const fn tagged(tag: u64, payload: u64) -> Val {
        Val(tag << TAG_SHIFT | payload)
    }

    #[inline(always)]
    pub(crate) const fn bits(self) -> u64 {
        self.0
    }

    /// A number computed by the VM. A NaN must be canonical: one made by arithmetic on
    /// canonical values is.
    #[inline(always)]
    pub(crate) fn num(n: f64) -> Val {
        debug_assert!(n.to_bits() <= NUM_MAX, "non-canonical NaN");
        Val(n.to_bits())
    }

    /// A number from outside the VM, whose NaN could have any bits.
    #[inline]
    pub(crate) fn num_canonical(n: f64) -> Val {
        Val(if n.is_nan() { f64::NAN } else { n }.to_bits())
    }

    #[inline(always)]
    pub(crate) fn bool(b: bool) -> Val {
        if b { Val::TRUE } else { Val::FALSE }
    }

    /// String constant `id`.
    #[inline(always)]
    pub(crate) const fn str(id: u32) -> Val {
        Val::tagged(TAG_STR, id as u64)
    }

    #[inline(always)]
    pub(crate) fn short(text: Short) -> Val {
        let [a, b, c, d, e] = text.units;
        let units = u64::from_le_bytes([a, b, c, d, e, text.len, 0, 0]);
        Val::tagged(TAG_STR, SHORT_BIT | units)
    }

    /// The first `len` units of heap block `block`. Long strings use the block’s length.
    #[inline(always)]
    pub(crate) fn heap_str(block: u32, len: u32) -> Val {
        debug_assert!(block < 1 << 24 && len as usize <= crate::heap::MAX_STR_LEN);
        let len = len.min(crate::heap::LONG_STR);
        Val::tagged(TAG_HEAP_STR, u64::from(block) << 24 | u64::from(len))
    }

    /// What tells values of one kind apart: a function's or an object's number.
    #[inline(always)]
    pub(crate) fn low(self) -> u32 {
        self.0 as u32
    }

    #[inline(always)]
    pub(crate) fn function(index: u32) -> Val {
        Val::tagged(TAG_FN, u64::from(index))
    }

    #[inline(always)]
    pub(crate) fn closure(index: u32) -> Val {
        Val::tagged(TAG_CLOSURE, u64::from(index))
    }

    #[inline(always)]
    pub(crate) fn cell(index: u32) -> Val {
        Val::tagged(TAG_CELL, u64::from(index))
    }

    #[inline(always)]
    pub(crate) fn object(index: u32) -> Val {
        Val::tagged(TAG_OBJECT, u64::from(index))
    }

    /// A BigInt in `SMALL_MIN..=SMALL_MAX`. Use `Heap::bigint` for any other.
    #[inline(always)]
    pub(crate) fn small_bigint(n: i64) -> Val {
        debug_assert!((SMALL_MIN..=SMALL_MAX).contains(&n));
        Val::tagged(TAG_BIGINT, SMALL_BIGINT | (n as u64 & (SMALL_BIGINT - 1)))
    }

    /// BigInt `index` of the heap's table.
    #[inline(always)]
    pub(crate) fn heap_bigint(index: u32) -> Val {
        Val::tagged(TAG_BIGINT, u64::from(index) + 1)
    }

    /// Whether this is a BigInt.
    #[inline(always)]
    pub(crate) fn is_bigint(self) -> bool {
        self.bits() >> TAG_SHIFT == TAG_BIGINT && !self.is_num()
    }

    /// Whether this is a string held in the value itself.
    #[inline(always)]
    pub(crate) const fn is_short_str(self) -> bool {
        self.bits() >> 47 == TAG_STR << 1 | 1
    }

    /// Whether this is an array.
    #[inline(always)]
    pub(crate) fn is_array(self) -> bool {
        self.0 >> 48 == TAG_OBJECT && self.0 & ARRAY_BIT != 0
    }

    /// ToBoolean for the values a callback's answer mostly is; `None` for the others
    /// (strings, floats, BigInts), which `truthy` knows. No calls.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn plain_truth(self) -> Option<bool> {
        if self == Val::TRUE {
            Some(true)
        } else if self == Val::FALSE || self == Val::UNDEFINED || self == Val::NULL {
            Some(false)
        } else if let Some(i) = self.as_int() {
            Some(i != 0)
        } else {
            self.as_object().map(|_| true)
        }
    }

    /// An index or a length: in its integer form when it fits.
    #[inline(always)]
    pub(crate) fn count(n: u32) -> Val {
        i32::try_from(n).map_or_else(|_| Val::num(f64::from(n)), Val::int)
    }

    /// The index of the array this is, if it is one: `as_object` for arrays.
    #[inline(always)]
    pub(crate) fn as_array(self) -> Option<u32> {
        (self.0 >> 47 == TAG_OBJECT << 1 | 1).then_some(self.0 as u32)
    }

    /// The number of the cell this is, if it is one.
    pub(crate) fn as_cell(self) -> Option<u32> {
        (self.0 >> TAG_SHIFT == TAG_CELL).then_some(self.0 as u32)
    }

    /// The index of the object this is, if it is one: one compare, where matching `unpack`
    /// goes through the other kinds first.
    #[inline(always)]
    pub(crate) fn as_object(self) -> Option<u32> {
        (self.0 >> 47 == TAG_OBJECT << 1).then_some(self.0 as u32)
    }

    #[inline(always)]
    pub(crate) fn array(index: u32) -> Val {
        Val::tagged(TAG_OBJECT, ARRAY_BIT | u64::from(index))
    }

    /// Whether this is a number. Every number but NaN equals itself, a test that stays in
    /// floating-point registers; only NaN bit patterns, a NaN number or a tagged value,
    /// need the integer compare.
    #[inline(always)]
    #[allow(clippy::eq_op)]
    pub(crate) fn is_num(self) -> bool {
        self.is_float() || self.bits() >> 47 == INT_TOP
    }

    /// Whether this is a number in its `f64` form.
    #[inline(always)]
    #[allow(clippy::eq_op)]
    fn is_float(self) -> bool {
        // Every pattern above `NUM_MAX` is a NaN. An integer compare only: a float one
        // makes LLVM load the value into a float register, and an integer path then pays
        // a move back on its chain.
        self.bits() <= NUM_MAX
    }

    /// The number, if this is one.
    #[inline(always)]
    pub(crate) fn as_num(self) -> Option<f64> {
        if self.is_float() {
            Some(f64::from_bits(self.0))
        } else {
            self.as_int().map(f64::from)
        }
    }

    #[inline(always)]
    pub(crate) fn is_nullish(self) -> bool {
        self == Self::UNDEFINED || self == Self::NULL
    }

    /// Whether an operator calls its `valueOf` or `toString`. Functions and arrays convert
    /// as objects do (`f + ""` is their source text).
    #[inline(always)]
    pub(crate) fn converts(self) -> bool {
        matches!(self.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_))
    }

    /// Whether it refers to something the collector may free. Also small BigInts.
    #[inline(always)]
    pub(crate) fn on_heap(self) -> bool {
        let tag = self.bits() >> TAG_SHIFT;
        tag >= TAG_CLOSURE || tag == TAG_BIGINT
    }

    #[inline(always)]
    pub(crate) fn unpack(self) -> V {
        if self.is_float() {
            return V::Num(f64::from_bits(self.0));
        }
        if let Some(i) = self.as_int() {
            return V::Num(f64::from(i));
        }
        let payload = self.bits() & PAYLOAD;
        match self.bits() >> TAG_SHIFT {
            TAG_STR if payload & SHORT_BIT != 0 => {
                let [a, b, c, d, e, len, ..] = payload.to_le_bytes();
                // The length's byte is `SHORT_BIT`'s too.
                V::Str(S::Short(Short { units: [a, b, c, d, e], len: len & 0x7F }))
            }
            TAG_STR => V::Str(S::Const(payload as u32)),
            TAG_HEAP_STR => V::Str(S::Heap {
                block: (payload >> 24) as u32,
                len: (payload & 0xFF_FFFF) as u32,
            }),
            TAG_FN => V::Fn(payload as u32),
            TAG_CLOSURE => V::Closure(payload as u32),
            TAG_CELL => V::Cell(payload as u32),
            TAG_OBJECT if payload & ARRAY_BIT != 0 => V::Array(payload as u32),
            TAG_OBJECT => V::Object(payload as u32),
            TAG_BIGINT if payload & SMALL_BIGINT != 0 => {
                // Sign-extends the 47 bits.
                V::BigInt(Big::Small(((payload << 17) as i64) >> 17))
            }
            TAG_BIGINT => V::BigInt(Big::Heap((payload - 1) as u32)),
            _ => match payload {
                0 => V::Undefined,
                1 => V::Null,
                2 => V::Bool(false),
                3 => V::Bool(true),
                p if p >= SYMBOL_BASE => V::Symbol((p - SYMBOL_BASE) as u32),
                _ => V::Uninit,
            },
        }
    }

    #[inline]
    pub(crate) fn truthy(self) -> bool {
        // What most conditions are, before the kinds `unpack` tries first.
        if self == Val::TRUE {
            return true;
        }
        if self == Val::FALSE || self == Val::UNDEFINED {
            return false;
        }
        if self.as_object().is_some() {
            return true;
        }
        match self.unpack() {
            V::Bool(b) => b,
            V::Num(n) => n != 0.0 && !n.is_nan(),
            V::Str(S::Const(id)) => id != EMPTY,
            V::Str(S::Short(_)) => true,
            V::Str(S::Heap { len, .. }) => len != 0,
            // Only small BigInts can be 0.
            V::BigInt(big) => big != Big::Small(0),
            V::Fn(_) | V::Closure(_) | V::Object(_) | V::Array(_) | V::Symbol(_) => true,
            V::Undefined | V::Null | V::Uninit | V::Cell(_) => false,
        }
    }

    #[inline]
    pub(crate) fn is_function(self) -> bool {
        matches!(self.unpack(), V::Fn(_) | V::Closure(_))
    }
}

impl std::fmt::Debug for Val {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.unpack().fmt(f)
    }
}

/// A program's string constants (`strs` are ranges of `units`) and interned property
/// names.
#[derive(Clone, Copy)]
pub(crate) struct Pool<'a> {
    pub units: &'a [u16],
    pub strs: &'a [Str],
    pub atoms: &'a crate::atoms::AtomTable,
    /// Per function, what JavaScript sees of it as a value.
    pub fns: &'a [crate::heap::FnMeta],
}

impl<'a> Pool<'a> {
    /// A constant string's units.
    #[inline]
    pub(crate) fn get(self, id: u32) -> &'a [u16] {
        let s = self.strs[id as usize];
        &self.units[s.start as usize..(s.start + s.len) as usize]
    }
}

/// A string's code units where they are stored: a byte each when all are below 256, as
/// most strings' are (Swift's and V8's strings have the same two forms).
#[derive(Clone, Copy, Debug)]
pub(crate) enum Units<'a> {
    One(&'a [u8]),
    Two(&'a [u16]),
    Short(Short),
}

/// [Units] as a slice of one width or the other.
pub(crate) enum View<'a> {
    One(&'a [u8]),
    Two(&'a [u16]),
}

/// A string's code units as UTF-16: in place, or widened, on the stack when short.
pub enum Wide<'a> {
    Borrowed(&'a [u16]),
    Short([u16; SHORT], u8),
    Long(Vec<u16>),
}

const SHORT: usize = 32;

impl std::ops::Deref for Wide<'_> {
    type Target = [u16];

    #[inline]
    fn deref(&self) -> &[u16] {
        match self {
            Wide::Borrowed(units) => units,
            Wide::Short(units, len) => &units[..usize::from(*len)],
            Wide::Long(units) => units,
        }
    }
}

/// JavaScript's `x % y`. Operands that are both 32-bit integers (nearly every `%` a
/// program does) take the integer remainder, not a call to `fmod`. The result has the
/// dividend's sign, so a zero remainder of a negative dividend is `-0`.
#[inline(always)]
pub(crate) fn js_rem(x: f64, y: f64) -> f64 {
    let (a, b) = (x as i32, y as i32);
    if f64::from(a) == x && f64::from(b) == y && b != 0 && !(a == i32::MIN && b == -1) {
        let r = a % b;
        return if r == 0 && x.is_sign_negative() { -0.0 } else { f64::from(r) };
    }
    // A division of whole numbers is many times quicker than `fmod`.
    let (a, b) = (x as i64, y as i64);
    if a as f64 == x && b as f64 == y && b != 0 && a.unsigned_abs() <= 1 << 53 && b.unsigned_abs() <= 1 << 53 {
        let r = a % b;
        return if r == 0 && x.is_sign_negative() { -0.0 } else { r as f64 };
    }
    x % y
}

/// `x * y` when it is an `i32`: not on overflow, nor for `-0` (`0 * -5`).
#[inline(always)]
pub(crate) fn int_mul(x: i32, y: i32) -> Option<i32> {
    x.checked_mul(y).filter(|&r| r != 0 || (x | y) >= 0)
}

/// `x % y` when it is an `i32`: not for a zero divisor, nor for `-0` (`-4 % 2`).
#[inline(always)]
pub(crate) fn int_rem(x: i32, y: i32) -> Option<i32> {
    x.checked_rem(y).filter(|&r| r != 0 || x >= 0)
}

/// Whether every unit fits in a byte.
#[inline]
pub(crate) fn is_narrow(units: &[u16]) -> bool {
    // All of them, with no early exit: the compiler vectorizes this.
    units.iter().fold(0, |all, unit| all | unit) < 256
}

/// How many of `units`, from the first on, `holds` accepts. Sixteen at a time with no
/// early exit, which the compiler vectorizes. Finding the place in the last sixteen that way
/// too is slower: most runs are short.
#[inline]
pub fn run_while<T: Copy>(units: &[T], holds: impl Fn(T) -> bool) -> usize {
    let mut at = 0;
    for chunk in units.as_chunks::<16>().0 {
        if !chunk.iter().fold(true, |all, &unit| all & holds(unit)) {
            break;
        }
        at += 16;
    }
    at + units[at..].iter().take_while(|&&unit| holds(unit)).count()
}

/// How many UTF-16 units `text` has, and whether one of them needs more than a byte.
pub(crate) fn utf16_len(text: &str) -> (usize, bool) {
    // Each character has one byte that is no continuation, and is a pair from U+10000 on.
    let units = |byte: u8| u8::from(byte as i8 >= -0x40) + u8::from(byte >= 0xF0);
    let (mut len, mut most) = (0, 0);
    // So few that their sum fits a byte, which the compiler vectorizes best.
    for chunk in text.as_bytes().chunks(64) {
        len += usize::from(chunk.iter().fold(0, |sum, &byte| sum + units(byte)));
        most = chunk.iter().fold(most, |most, &byte| byte.max(most));
    }
    (len, most >= 0xC4)
}

/// `text` as UTF-16.
pub(crate) fn utf16(text: &str) -> Vec<u16> {
    let mut out = vec![0; utf16_len(text).0];
    write_utf16(text, &mut out);
    out
}

/// Writes `text` as UTF-16 to `out`, which has its length.
pub(crate) fn write_utf16(text: &str, out: &mut [u16]) {
    let mut at = 0;
    let mut rest = text;
    while !rest.is_empty() {
        let bytes = rest.as_bytes();
        let whole = bytes.as_chunks::<16>().0.iter().take_while(|chunk| chunk.is_ascii()).count() * 16;
        let run = whole + bytes[whole..].iter().take_while(|byte| byte.is_ascii()).count();
        widen(&bytes[..run], &mut out[at..at + run]);
        at += run;
        rest = &rest[run..];
        let other = rest.find(|c: char| c.is_ascii()).unwrap_or(rest.len());
        for unit in rest[..other].encode_utf16() {
            out[at] = unit;
            at += 1;
        }
        rest = &rest[other..];
    }
}

/// `bytes` as text, invalid UTF-8 replaced as JavaScript's decoders do. As
/// `String::from_utf8_lossy`, but valid text, nearly all there is, is checked many bytes at
/// a time.
pub fn utf8_text(bytes: &[u8]) -> Cow<'_, str> {
    std::str::from_utf8(bytes).map_or_else(|_| String::from_utf8_lossy(bytes), Cow::Borrowed)
}

/// Copies one-byte units into UTF-16 storage.
#[inline]
pub(crate) fn widen(from: &[u8], to: &mut [u16]) {
    for (to, &from) in to.iter_mut().zip(from) {
        *to = u16::from(from);
    }
}

/// Copies units that are all below 256 into one-byte storage.
#[inline]
pub(crate) fn narrow(from: &[u16], to: &mut [u8]) {
    for (to, &from) in to.iter_mut().zip(from) {
        *to = from as u8;
    }
}

impl<'a> Units<'a> {
    #[inline(always)]
    pub(crate) fn view(&self) -> View<'_> {
        match self {
            Units::One(units) => View::One(units),
            Units::Two(units) => View::Two(units),
            Units::Short(text) => View::One(text.bytes()),
        }
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        match self.view() {
            View::One(units) => units.len(),
            View::Two(units) => units.len(),
        }
    }

    #[inline]
    pub(crate) fn get(&self, i: usize) -> Option<u16> {
        match self.view() {
            View::One(units) => units.get(i).map(|&unit| u16::from(unit)),
            View::Two(units) => units.get(i).copied(),
        }
    }

    /// What `one` or `two` gives for the units, as they are stored.
    #[inline(always)]
    pub(crate) fn with<R>(&self, one: impl FnOnce(&[u8]) -> R, two: impl FnOnce(&[u16]) -> R) -> R {
        match self.view() {
            View::One(units) => one(units),
            View::Two(units) => two(units),
        }
    }

    pub(crate) fn wide(self) -> Wide<'a> {
        let one = match &self {
            Units::Two(units) => return Wide::Borrowed(units),
            Units::One(units) => units,
            Units::Short(text) => text.bytes(),
        };
        if one.len() > SHORT {
            return Wide::Long(one.iter().map(|&unit| u16::from(unit)).collect());
        }
        let mut short = [0; SHORT];
        widen(one, &mut short);
        Wide::Short(short, one.len() as u8)
    }

    pub(crate) fn append_to(&self, out: &mut Vec<u16>) {
        match self.view() {
            View::One(units) => out.extend(units.iter().map(|&unit| u16::from(unit))),
            View::Two(units) => out.extend_from_slice(units),
        }
    }

    /// The code units when they are stored as one byte each.
    pub(crate) fn latin1(&self) -> Option<&[u8]> {
        match self.view() {
            View::One(units) => Some(units),
            View::Two(_) => None,
        }
    }

    /// The text when it is ASCII stored as bytes: UTF-8 already.
    pub(crate) fn ascii(&self) -> Option<&str> {
        match self.view() {
            View::One(units) if units.is_ascii() => std::str::from_utf8(units).ok(),
            _ => None,
        }
    }

    /// Writes as many whole characters as fit `out`, in UTF-8, lone surrogates as U+FFFD:
    /// how many bytes.
    pub(crate) fn write_utf8(&self, out: &mut [u8]) -> usize {
        // ASCII, nearly all there is, a unit a byte.
        let count = self.len().min(out.len());
        let ascii = match self.view() {
            View::One(units) => {
                let ascii = units[..count].is_ascii();
                if ascii {
                    out[..count].copy_from_slice(&units[..count]);
                }
                ascii
            }
            View::Two(units) => {
                let ascii = units[..count].iter().fold(0, |seen, unit| seen | unit) < 0x80;
                if ascii {
                    for (to, &unit) in out.iter_mut().zip(units) {
                        *to = unit as u8;
                    }
                }
                ascii
            }
        };
        if ascii {
            return count;
        }
        let mut len = 0;
        self.each_char(|ch| {
            let fits = len + ch.len_utf8() <= out.len();
            if fits {
                len += ch.encode_utf8(&mut out[len..]).len();
            }
            fits
        });
        len
    }

    /// How many bytes the text has in UTF-8, lone surrogates as U+FFFD.
    pub(crate) fn utf8_len(&self) -> usize {
        let mut len = 0;
        self.each_char(|ch| {
            len += ch.len_utf8();
            true
        });
        len
    }

    /// Gives `f` the characters, lone surrogates as U+FFFD, for as long as it says so.
    fn each_char(&self, f: impl FnMut(char) -> bool) {
        match self.view() {
            View::One(units) => units.iter().map(|&unit| char::from(unit)).all(f),
            View::Two(units) => char::decode_utf16(units.iter().copied())
                .map(|ch| ch.unwrap_or(char::REPLACEMENT_CHARACTER))
                .all(f),
        };
    }

    /// As Rust's UTF-8; lone surrogates become U+FFFD.
    pub(crate) fn lossy(&self) -> String {
        // Paths and most else are ASCII, which is copied at once.
        match self.view() {
            View::One(units) if units.is_ascii() => String::from_utf8_lossy(units).into_owned(),
            View::One(units) => units.iter().map(|&unit| char::from(unit)).collect(),
            View::Two(units) if units.iter().fold(0, |all, unit| all | unit) < 0x80 => {
                String::from_utf8(units.iter().map(|&unit| unit as u8).collect()).unwrap_or_default()
            }
            View::Two(units) => String::from_utf16_lossy(units),
        }
    }

    /// By code unit, as JavaScript orders strings.
    pub(crate) fn order(&self, other: Units<'_>) -> std::cmp::Ordering {
        match (self.view(), other.view()) {
            (View::One(a), View::One(b)) => a.cmp(b),
            (View::Two(a), View::Two(b)) => a.cmp(b),
            (View::One(a), View::Two(b)) => a.iter().map(|&unit| u16::from(unit)).cmp(b.iter().copied()),
            (View::Two(a), View::One(b)) => a.iter().copied().cmp(b.iter().map(|&unit| u16::from(unit))),
        }
    }

    /// Whether `part` is what starts at `at`.
    pub(crate) fn has_at(&self, part: &Units<'_>, at: usize) -> bool {
        let end = at + part.len();
        if end > self.len() {
            return false;
        }
        match (self.view(), part.view()) {
            (View::One(a), View::One(b)) => a[at..end] == *b,
            (View::One(a), View::Two(b)) => same(&a[at..end], b),
            (View::Two(a), View::One(b)) => same(&a[at..end], b),
            (View::Two(a), View::Two(b)) => a[at..end] == *b,
        }
    }

    /// Where `needle` first is, at or after `from` (at most the length).
    pub(crate) fn find(&self, needle: Units<'_>, from: usize) -> Option<usize> {
        match (self.view(), needle.view()) {
            (View::One(text), View::One(needle)) => find_bytes(text, needle, from),
            (View::One(text), View::Two(needle)) => find_one_two(text, needle, from),
            (View::Two(text), View::One(needle)) => find_in(text, needle, from),
            (View::Two(text), View::Two(needle)) => find_in(text, needle, from),
        }
    }

    /// Largest index `<= max_at` where `needle` starts, within `self`.
    pub(crate) fn rfind(&self, needle: Units<'_>, max_at: usize) -> Option<usize> {
        match (self.view(), needle.view()) {
            (View::One(text), View::One(needle)) => rfind_bytes(text, needle, max_at),
            (View::One(text), View::Two(needle)) => rfind_one_two(text, needle, max_at),
            (View::Two(text), View::One(needle)) => rfind_in(text, needle, max_at),
            (View::Two(text), View::Two(needle)) => rfind_in(text, needle, max_at),
        }
    }
}

fn same<A: Copy + Into<u16>, B: Copy + Into<u16>>(a: &[A], b: &[B]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(&a, &b)| a.into() == b.into())
}

fn find_bytes(text: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if from > text.len() {
        return None;
    }
    if needle.is_empty() {
        return Some(from);
    }
    find_latin1(&text[from..], needle).map(|at| from + at)
}

/// Where `needle`, which is not empty, first is in `text`.
fn find_latin1(text: &[u8], needle: &[u8]) -> Option<usize> {
    // What prepares a search costs more than one through so little.
    const FEW: usize = 64;
    let (&first, rest) = needle.split_first()?;
    if rest.is_empty() {
        return memchr::memchr(first, text);
    }
    if text.len() > FEW {
        return memchr::memmem::find(text, needle);
    }
    let last = text.len().checked_sub(needle.len())?;
    let mut at = 0;
    while at <= last {
        at += memchr::memchr(first, &text[at..=last])?;
        if text[at + 1..at + needle.len()] == *rest {
            return Some(at);
        }
        at += 1;
    }
    None
}

fn find_one_two(text: &[u8], needle: &[u16], from: usize) -> Option<usize> {
    if from > text.len() {
        return None;
    }
    if needle.is_empty() {
        return Some(from);
    }
    if needle.len() <= 64 {
        let mut buf = [0u8; 64];
        for (dst, &u) in buf.iter_mut().zip(needle) {
            if u > 0xFF {
                return None;
            }
            *dst = u as u8;
        }
        return find_latin1(&text[from..], &buf[..needle.len()]).map(|at| from + at);
    }
    if needle.iter().any(|&u| u > 0xFF) {
        return None;
    }
    find_in(text, needle, from)
}

fn rfind_bytes(text: &[u8], needle: &[u8], max_at: usize) -> Option<usize> {
    let last = text.len().checked_sub(needle.len())?;
    let limit = max_at.min(last);
    if needle.is_empty() {
        return Some(limit);
    }
    memchr::memmem::rfind(&text[..limit + needle.len()], needle)
}

fn rfind_one_two(text: &[u8], needle: &[u16], max_at: usize) -> Option<usize> {
    let last = text.len().checked_sub(needle.len())?;
    let limit = max_at.min(last);
    if needle.is_empty() {
        return Some(limit);
    }
    if needle.len() <= 64 {
        let mut buf = [0u8; 64];
        for (dst, &u) in buf.iter_mut().zip(needle) {
            if u > 0xFF {
                return None;
            }
            *dst = u as u8;
        }
        return memchr::memmem::rfind(&text[..limit + needle.len()], &buf[..needle.len()]);
    }
    if needle.iter().any(|&u| u > 0xFF) {
        return None;
    }
    rfind_in(text, needle, limit)
}

fn find_in<A: Copy + Into<u16>, B: Copy + Into<u16>>(text: &[A], needle: &[B], from: usize) -> Option<usize> {
    let Some((&first, rest)) = needle.split_first() else {
        return Some(from);
    };
    let first = first.into();
    let last = text.len().checked_sub(needle.len())?;
    let mut at = from;
    while at <= last {
        at += text[at..=last].iter().position(|&unit| unit.into() == first)?;
        if same(&text[at + 1..at + needle.len()], rest) {
            return Some(at);
        }
        at += 1;
    }
    None
}

fn rfind_in<A: Copy + Into<u16>, B: Copy + Into<u16>>(text: &[A], needle: &[B], max_at: usize) -> Option<usize> {
    let last = text.len().checked_sub(needle.len())?;
    let limit = max_at.min(last);
    let Some((&first, rest)) = needle.split_first() else {
        return Some(limit);
    };
    let first = first.into();
    let mut end = limit + 1;
    while end > 0 {
        let at = text[..end].iter().rposition(|&unit| unit.into() == first)?;
        if same(&text[at + 1..at + needle.len()], rest) {
            return Some(at);
        }
        end = at;
    }
    None
}

impl PartialEq for Units<'_> {
    #[inline]
    fn eq(&self, other: &Units<'_>) -> bool {
        match (self.view(), other.view()) {
            (View::One(a), View::One(b)) => a == b,
            (View::Two(a), View::Two(b)) => a == b,
            (View::One(a), View::Two(b)) => same(a, b),
            (View::Two(a), View::One(b)) => same(a, b),
        }
    }
}

/// The code units of string `s`.
#[inline]
pub(crate) fn units<'a>(pool: Pool<'a>, heap: &'a Heap, s: S) -> Units<'a> {
    match s {
        S::Const(id) => Units::Two(pool.get(id)),
        S::Short(text) => Units::Short(text),
        S::Heap { block, len } => heap.str_units(block, len),
    }
}

/// What `typeof` returns, indexed by [`type_index`]. The loader makes these string
/// constants `TYPE_NAME_IDS..`, so `typeof` never allocates.
pub(crate) const TYPE_NAMES: [&str; 8] =
    ["undefined", "object", "boolean", "number", "string", "function", "symbol", "bigint"];

/// `typeof v`, as an index into [`TYPE_NAMES`]. `null` is `"object"`.
#[inline]
pub(crate) fn type_index(v: Val) -> usize {
    match v.unpack() {
        V::Undefined | V::Uninit | V::Cell(_) => 0,
        V::Null => 1,
        V::Bool(_) => 2,
        V::Num(_) => 3,
        V::Str(_) => 4,
        V::Fn(_) | V::Closure(_) => 5,
        V::Object(_) | V::Array(_) => 1,
        V::Symbol(_) => 6,
        V::BigInt(_) => 7,
    }
}

/// `a === b`. Numbers compare as IEEE doubles (`NaN` is unequal to itself, `0 === -0`),
/// strings by their UTF-16 code units, functions by identity.
pub(crate) fn strict_eq(pool: Pool<'_>, heap: &Heap, a: Val, b: Val) -> bool {
    quick_eq(a, b).or_else(|| heap.same_bytes(a, b)).unwrap_or_else(|| match (a.unpack(), b.unpack()) {
        (V::Str(x), V::Str(y)) => units(pool, heap, x) == units(pool, heap, y),
        _ => false,
    })
}

/// `a === b` when their bits and lengths tell.
#[inline(always)]
pub(crate) fn quick_eq(a: Val, b: Val) -> Option<bool> {
    match (a.unpack(), b.unpack()) {
        (V::Num(x), V::Num(y)) => Some(x == y),
        (V::Num(_), _) | (_, V::Num(_)) => Some(false),
        (V::Str(x), V::Str(y)) if a != b => match (x, y) {
            // Two short ones are equal exactly when their bits are.
            (S::Short(_), S::Short(_)) => Some(false),
            // Nor are two of those every program starts with.
            (S::Const(x), S::Const(y)) if x.max(y) <= DEFAULT_STRING => Some(false),
            // One too long for its length to be here is longer than any whose is.
            (S::Heap { len: x, .. }, S::Heap { len: y, .. }) if x != y => Some(false),
            (S::Heap { len, .. }, S::Short(text)) | (S::Short(text), S::Heap { len, .. }) if len != text.len() => Some(false),
            _ => None,
        },
        // The rest are equal exactly when their bits are.
        _ => Some(a == b),
    }
}

/// A value after ToPrimitive: a string's code units, or a primitive that is not a string.
enum Prim<'a> {
    Str(Wide<'a>),
    Other(Val),
}

/// ToPrimitive. An object is `"[object Object]"` (no `valueOf` or `toString` lookup yet),
/// an array its elements joined with commas, as `Array.prototype.toString` does.
fn prim<'a>(pool: Pool<'a>, heap: &'a Heap, v: Val) -> Result<Prim<'a>, RunError> {
    Ok(match v.unpack() {
        V::Str(s) => Prim::Str(units(pool, heap, s).wide()),
        V::Object(_) => Prim::Str(Wide::Borrowed(pool.get(OBJECT_STRING))),
        V::Array(index) => Prim::Str(Wide::Long(heap.joined(pool, index)?)),
        _ => Prim::Other(v),
    })
}

fn prim_number(pool: Pool<'_>, heap: &Heap, p: Prim<'_>) -> Result<f64, RunError> {
    match p {
        Prim::Str(units) => Ok(parse_number(&units)),
        Prim::Other(v) => to_number(pool, heap, v),
    }
}

/// `a < b`, or `a <= b` with `or_equal`: after ToPrimitive, two strings compare by code
/// unit and anything else as numbers, where NaN makes it false.
pub(crate) fn less(
    pool: Pool<'_>,
    heap: &Heap,
    a: Val,
    b: Val,
    or_equal: bool,
) -> Result<bool, RunError> {
    if let (V::Str(x), V::Str(y)) = (a.unpack(), b.unpack()) {
        let order = units(pool, heap, x).order(units(pool, heap, y));
        return Ok(if or_equal { order.is_le() } else { order.is_lt() });
    }
    if let (Some(x), Some(y)) = (heap.wide(a), heap.wide(b)) {
        return Ok(if or_equal { x <= y } else { x < y });
    }
    // `undefined` is NaN, below or above no number: what an argument not given compares as.
    if matches!((a.unpack(), b.unpack()), (V::Undefined, V::Num(_)) | (V::Num(_), V::Undefined)) {
        return Ok(false);
    }
    Ok(match (prim(pool, heap, a)?, prim(pool, heap, b)?) {
        (Prim::Str(x), Prim::Str(y)) => {
            if or_equal {
                *x <= *y
            } else {
                *x < *y
            }
        }
        (x, y) if is_bigint(&x) || is_bigint(&y) => {
            let order = heap.compare_numeric(pool, x.operand(), y.operand())?;
            order.is_some_and(|order| if or_equal { order.is_le() } else { order.is_lt() })
        }
        (x, y) => {
            let (x, y) = (prim_number(pool, heap, x)?, prim_number(pool, heap, y)?);
            if or_equal { x <= y } else { x < y }
        }
    })
}

fn is_bigint(p: &Prim<'_>) -> bool {
    matches!(p, Prim::Other(v) if v.is_bigint())
}

impl Prim<'_> {
    fn operand(&self) -> Operand<'_> {
        match self {
            Prim::Str(units) => Operand::Units(units),
            Prim::Other(v) => Operand::Value(*v),
        }
    }
}

/// `a == b` (IsLooselyEqual) for the supported primitives. Comparing a function with a
/// number or string would convert the function, which the prototype doesn't do.
pub(crate) fn loose_eq(pool: Pool<'_>, heap: &Heap, a: Val, b: Val) -> Result<bool, RunError> {
    Ok(match (a.unpack(), b.unpack()) {
        _ if a.is_nullish() || b.is_nullish() => a.is_nullish() && b.is_nullish(),
        (V::BigInt(_), V::BigInt(_) | V::Num(_) | V::Str(_)) => heap.bigint_loose_eq(pool, a, b)?,
        (V::Num(_) | V::Str(_), V::BigInt(_)) => heap.bigint_loose_eq(pool, b, a)?,
        (V::Object(_) | V::Array(_), V::BigInt(_)) | (V::BigInt(_), V::Object(_) | V::Array(_)) => {
            let (object, big) = if a.is_bigint() { (b, a) } else { (a, b) };
            match prim(pool, heap, object)? {
                Prim::Str(units) => {
                    heap.compare_numeric(pool, Operand::Units(&units), Operand::Value(big))? == Some(std::cmp::Ordering::Equal)
                }
                Prim::Other(value) => return loose_eq(pool, heap, value, big),
            }
        }
        (V::Num(x), V::Str(s)) | (V::Str(s), V::Num(x)) => {
            x == parse_number(&units(pool, heap, s).wide())
        }
        (V::Bool(x), other) if !matches!(other, V::Bool(_)) => {
            return loose_eq(pool, heap, Val::num(f64::from(u8::from(x))), b);
        }
        (other, V::Bool(y)) if !matches!(other, V::Bool(_)) => {
            return loose_eq(pool, heap, a, Val::num(f64::from(u8::from(y))));
        }
        // A function converts to its source text.
        (V::Fn(_) | V::Closure(_), V::Str(s)) | (V::Str(s), V::Fn(_) | V::Closure(_)) => {
            let function = if a.is_function() { a } else { b };
            Units::Two(&heap.function_text(pool, function)) == units(pool, heap, s)
        }
        (V::Fn(_) | V::Closure(_), V::Num(_)) | (V::Num(_), V::Fn(_) | V::Closure(_)) => false,
        // Two objects compare by identity (below); an object and a primitive compare
        // after the object is converted.
        (V::Object(_) | V::Array(_), V::Num(_) | V::Str(_))
        | (V::Num(_) | V::Str(_), V::Object(_) | V::Array(_)) => {
            match (prim(pool, heap, a)?, prim(pool, heap, b)?) {
                (Prim::Str(x), Prim::Str(y)) => *x == *y,
                (x, y) => prim_number(pool, heap, x)? == prim_number(pool, heap, y)?,
            }
        }
        _ => strict_eq(pool, heap, a, b),
    })
}

/// `a <= b`.
pub(crate) fn less_eq(pool: Pool<'_>, heap: &Heap, a: Val, b: Val) -> Result<bool, RunError> {
    less(pool, heap, a, b, true)
}

/// Below this magnitude `n as i64` truncates exactly, and its low 32 bits are ToInt32.
const EXACT_I64: f64 = 9_223_372_036_854_775_808.0;

/// Whether ToInt32 of `n` is just `n as i64 as i32`: false for NaN, the infinities and
/// magnitudes from 2^63 up, which need [`to_int32`]'s slow path.
#[inline(always)]
pub(crate) fn int_fast(n: f64) -> bool {
    n.abs() < EXACT_I64
}

/// ToInt32: truncate, wrap modulo 2^32. NaN and the infinities are 0.
#[inline]
pub(crate) fn to_int32(n: f64) -> i32 {
    if int_fast(n) {
        n as i64 as i32
    } else if n.is_finite() {
        // A double this large is a multiple of 2^11; its remainder is exact.
        (n % 4_294_967_296.0) as i64 as i32
    } else {
        0
    }
}

/// `a ** b`. Unlike `powf`, `1 ** NaN` and `(-1) ** Infinity` are NaN, and as in V8 a square and a
/// square root are the nearest numbers, which a system's `pow` need not give.
pub(crate) fn pow(a: f64, b: f64) -> f64 {
    if b.is_nan() || (a.abs() == 1.0 && b.is_infinite()) {
        f64::NAN
    } else if b == 2.0 {
        a * a
    } else if b == 0.5 {
        if a == f64::NEG_INFINITY { f64::INFINITY } else { (a + 0.0).sqrt() }
    } else {
        a.powf(b)
    }
}

/// `a op b` for the operators of [`NumericOp`], on numbers.
pub(crate) fn numeric(op: NumericOp, a: f64, b: f64) -> f64 {
    let count = || (to_int32(b) as u32) & 31;
    match op {
        NumericOp::Pow => pow(a, b),
        NumericOp::BitAnd => f64::from(to_int32(a) & to_int32(b)),
        NumericOp::BitOr => f64::from(to_int32(a) | to_int32(b)),
        NumericOp::BitXor => f64::from(to_int32(a) ^ to_int32(b)),
        NumericOp::Shl => f64::from(to_int32(a) << count()),
        NumericOp::Shr => f64::from(to_int32(a) >> count()),
        NumericOp::UShr => f64::from((to_int32(a) as u32) >> count()),
    }
}

/// ToNumber for the supported primitives.
#[inline]
pub(crate) fn to_number(pool: Pool<'_>, heap: &Heap, v: Val) -> Result<f64, RunError> {
    Ok(match v.unpack() {
        V::Num(n) => n,
        V::Bool(b) => f64::from(u8::from(b)),
        V::Null => 0.0,
        V::Undefined => f64::NAN,
        V::Str(s) => {
            let text = units(pool, heap, s);
            match short_integer(&text) {
                Some(n) => n,
                None => parse_number(&text.wide()),
            }
        }
        // `"[object Object]"` is not a number.
        V::Object(_) => f64::NAN,
        // `[]` is 0, `[5]` is 5, `[1, 2]` is NaN: the joined string, converted.
        V::Array(index) => parse_number(&heap.joined(pool, index)?),
        // Its source text, which is never a number.
        V::Fn(_) | V::Closure(_) => f64::NAN,
        V::Symbol(_) => {
            return Err(RunError::Fault(Fault::SymbolToNumber));
        }
        V::BigInt(_) => return Err(RunError::Fault(Fault::BigIntToNumber)),
        V::Uninit | V::Cell(_) => {
            return Err(RunError::Fault(Fault::InternalSlot));
        }
    })
}

pub(crate) fn is_whitespace(c: u16) -> bool {
    matches!(
        c,
        0x09..=0x0D
            | 0x20
            | 0xA0
            | 0x1680
            | 0x2000..=0x200A
            | 0x2028
            | 0x2029
            | 0x202F
            | 0x205F
            | 0x3000
            | 0xFEFF
    )
}

/// What a few digits and nothing else are, as most strings of a number are: no more than
/// 15, so that each step is exact.
fn short_integer(text: &Units<'_>) -> Option<f64> {
    if !(1..=15).contains(&text.len()) {
        return None;
    }
    let add = |all: f64, unit: u16| matches!(unit, 0x30..=0x39).then(|| all * 10.0 + f64::from(unit - 0x30));
    match text.view() {
        View::One(units) => units.iter().try_fold(0.0, |all, &unit| add(all, u16::from(unit))),
        View::Two(units) => units.iter().try_fold(0.0, |all, &unit| add(all, unit)),
    }
}

/// StringToNumber. Short inputs are converted on the stack.
pub(crate) fn parse_number(units: &[u16]) -> f64 {
    let start = units
        .iter()
        .position(|&c| !is_whitespace(c))
        .unwrap_or(units.len());
    let end = units
        .iter()
        .rposition(|&c| !is_whitespace(c))
        .map_or(start, |i| i + 1);
    let trimmed = &units[start..end];
    if trimmed.iter().any(|&c| c > 0x7F) {
        return f64::NAN;
    }
    let mut stack = [0u8; 64];
    let long: Vec<u8>;
    let bytes: &[u8] = if trimmed.len() <= stack.len() {
        for (dst, &src) in stack.iter_mut().zip(trimmed) {
            *dst = src as u8;
        }
        &stack[..trimmed.len()]
    } else {
        long = trimmed.iter().map(|&c| c as u8).collect();
        &long
    };
    let text = std::str::from_utf8(bytes).expect("ASCII");
    match text {
        "" => return 0.0,
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    if text.starts_with('0') {
        let bits = match text.as_bytes().get(1) {
            Some(b'x' | b'X') => 4,
            Some(b'o' | b'O') => 3,
            Some(b'b' | b'B') => 1,
            _ => 0,
        };
        if bits != 0 {
            return parse_radix(&text[2..], bits);
        }
    }
    if text
        .bytes()
        .all(|c| matches!(c, b'0'..=b'9' | b'.' | b'+' | b'-' | b'e' | b'E'))
    {
        text.parse().unwrap_or(f64::NAN)
    } else {
        f64::NAN
    }
}

fn parse_radix(text: &str, bits: u32) -> f64 {
    if text.is_empty() {
        return f64::NAN;
    }
    let (mut length, mut mantissa, mut round, mut sticky) = (0, 0u64, false, false);
    for c in text.chars() {
        let Some(digit) = c.to_digit(1 << bits) else {
            return f64::NAN;
        };
        for shift in (0..bits).rev() {
            let bit = (digit >> shift) & 1;
            if length == 0 && bit == 0 {
                continue;
            }
            length += 1;
            match length {
                1..=53 => mantissa = (mantissa << 1) | u64::from(bit),
                54 => round = bit != 0,
                _ => sticky |= bit != 0,
            }
        }
    }
    if length > 1024 {
        return f64::INFINITY;
    }
    if round && (sticky || mantissa & 1 != 0) {
        mantissa += 1;
    }
    (mantissa as f64) * 2.0_f64.powi((length - 53).max(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_round_trip_and_stay_below_the_tags() {
        for n in [
            0.0,
            -0.0,
            1.5,
            -1.5,
            f64::MAX,
            f64::MIN,
            f64::MIN_POSITIVE,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
            -f64::NAN,
            // Made by the hardware at run time, not folded to `f64::NAN`.
            std::hint::black_box(0.0) / std::hint::black_box(0.0),
        ] {
            let v = Val::num(n);
            assert!(v.is_num(), "{n}");
            let back = v.as_num().unwrap();
            assert_eq!(back.to_bits(), n.to_bits(), "{n}");
        }
    }

    #[test]
    fn foreign_nans_are_canonicalized() {
        // Every tagged pattern is a NaN: none may survive as a number.
        for bits in [0xFFFF_FFFF_FFFF_FFFF_u64, 0xFFFA_0000_0000_0001, 0x7FF0_0000_0000_0001] {
            let v = Val::num_canonical(f64::from_bits(bits));
            assert!(v.is_num());
            assert!(v.as_num().unwrap().is_nan());
        }
    }

    #[test]
    fn tagged_values_round_trip() {
        assert!(matches!(Val::UNDEFINED.unpack(), V::Undefined));
        assert!(matches!(Val::NULL.unpack(), V::Null));
        assert!(matches!(Val::bool(true).unpack(), V::Bool(true)));
        assert!(matches!(Val::bool(false).unpack(), V::Bool(false)));
        assert!(matches!(Val::UNINIT.unpack(), V::Uninit));
        let max = u32::MAX;
        assert!(matches!(Val::str(max).unpack(), V::Str(S::Const(id)) if id == max));
        let (block, len) = ((1 << 24) - 1, (1 << 24) - 1);
        assert!(matches!(
            Val::heap_str(block, len).unpack(),
            V::Str(S::Heap { block: b, len: l }) if b == block && l == len
        ));
        assert!(matches!(Val::function(7).unpack(), V::Fn(7)));
        assert!(matches!(Val::closure(max).unpack(), V::Closure(id) if id == max));
        assert!(matches!(Val::cell(3).unpack(), V::Cell(3)));
        for v in [Val::UNDEFINED, Val::NULL, Val::TRUE, Val::str(0), Val::cell(0)] {
            assert!(!v.is_num(), "{v:?}");
        }
    }

    #[test]
    fn short_strings_are_held_in_the_value() {
        let mut heap = Heap::default();
        for text in [&b"a"[..], b"\0", b"\xFF\xFF", b"abcde", b"a\0\0\0\0"] {
            let short = Short::new(text).unwrap();
            assert_eq!(short.bytes(), text);
            assert!(matches!(Val::short(short).unpack(), V::Str(S::Short(s)) if s == short));
            assert_eq!(heap.alloc_bytes(text).unwrap(), Val::short(short));
            assert!(Val::short(short).truthy() && !Val::short(short).is_num());
        }
        assert!(Short::new(b"").is_none() && Short::new(b"abcdef").is_none());
        assert_ne!(Val::short(Short::new(b"a").unwrap()), Val::short(Short::new(b"a\0").unwrap()));
    }

    #[test]
    fn only_the_empty_string_id_is_falsy() {
        let mut heap = Heap::default();
        assert_eq!(heap.alloc_str(&[]).unwrap(), Val::str(EMPTY));
        assert!(!Val::str(EMPTY).truthy());
        assert!(heap.alloc_str(&[b'a'.into()]).unwrap().truthy());
    }
}

#[cfg(test)]
#[test]
fn text_becomes_the_units_the_standard_library_gives() {
    let long = "plain text, then ".repeat(5);
    let mixed = format!("{long}€{long}é\u{1F600}{long}ÿ");
    for text in ["", "a", "é", "ÿĀ", "ހެލޯ ވޯލްޑް", "a\u{1F600}b", "\u{FFFF}\u{10000}", &long, &mixed] {
        let expected: Vec<u16> = text.encode_utf16().collect();
        assert_eq!(utf16(text), expected, "{text}");
        assert_eq!(utf16_len(text), (expected.len(), !is_narrow(&expected)), "{text}");
        assert_eq!(utf8_text(text.as_bytes()), text);
    }
    assert_eq!(utf8_text(b"a\xE2\x82b\xFF"), "a\u{FFFD}b\u{FFFD}");
}
