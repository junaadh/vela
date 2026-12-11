//! Internal value representation. A `Val` is 8 bytes and `Copy`, NaN-boxed: a number is
//! its own IEEE bits, and every other value is a tag in the top 16 bits over a 48-bit
//! payload, in bit patterns no number uses. Strings, closures and cells are indices into
//! per-execution arenas that are cleared, not freed, between runs.

use crate::RunError;
use vela_ir::NumericOp;

/// Set on a string id when the string lives in the execution heap instead of the
/// program's constants.
pub(crate) const HEAP_BIT: u32 = 1 << 31;

/// A string's code units: a range of the constant pool, or of the heap's string arena.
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

/// The largest number bits. Arithmetic on canonical NaNs only makes canonical NaNs (on
/// x86-64 `0xFFF8…`, on AArch64 `0x7FF8…`), so every number is at most this; values from
/// outside go through [`Val::num_canonical`].
const NUM_MAX: u64 = 0xFFF8_0000_0000_0000;
const TAG_SHIFT: u32 = 48;
const PAYLOAD: u64 = (1 << TAG_SHIFT) - 1;
/// Payloads 0 to 4: undefined, null, false, true, uninitialized.
const TAG_SPECIAL: u64 = 0xFFF9;
const TAG_STR: u64 = 0xFFFA;
const TAG_FN: u64 = 0xFFFB;
const TAG_CLOSURE: u64 = 0xFFFC;
const TAG_CELL: u64 = 0xFFFD;

/// Held as an `f64` so numbers load straight into floating-point registers: a typed
/// `x + 1` chain stays in that domain, and the tag check is the side branch.
#[derive(Clone, Copy)]
#[repr(transparent)]
pub(crate) struct Val(f64);

/// Bit equality: the same value, not JavaScript equality (`NaN` equals itself here).
impl PartialEq for Val {
    #[inline(always)]
    fn eq(&self, other: &Val) -> bool {
        self.bits() == other.bits()
    }
}

impl Eq for Val {}

const _: () = assert!(std::mem::size_of::<Val>() == 8);

/// A decoded [`Val`], for `match`.
#[derive(Clone, Copy, Debug)]
pub(crate) enum V {
    Undefined,
    Null,
    Bool(bool),
    Num(f64),
    /// A string id: an index into the program's constants, or with [`HEAP_BIT`], the heap's.
    Str(u32),
    /// A function with no captures, by function index.
    Fn(u32),
    /// A closure record in the execution heap.
    Closure(u32),
    /// Temporal dead zone marker for a declared but uninitialized local.
    Uninit,
    /// A frame slot holding a captured binding stored in the cell arena.
    Cell(u32),
}

impl Val {
    pub(crate) const UNDEFINED: Val = Val::tagged(TAG_SPECIAL, 0);
    pub(crate) const NULL: Val = Val::tagged(TAG_SPECIAL, 1);
    pub(crate) const FALSE: Val = Val::tagged(TAG_SPECIAL, 2);
    pub(crate) const TRUE: Val = Val::tagged(TAG_SPECIAL, 3);
    pub(crate) const UNINIT: Val = Val::tagged(TAG_SPECIAL, 4);

    const fn tagged(tag: u64, payload: u64) -> Val {
        Val(f64::from_bits(tag << TAG_SHIFT | payload))
    }

    #[inline(always)]
    const fn bits(self) -> u64 {
        self.0.to_bits()
    }

    /// A number computed by the VM. A NaN must be canonical: one made by arithmetic on
    /// canonical values is.
    #[inline(always)]
    pub(crate) fn num(n: f64) -> Val {
        debug_assert!(n.to_bits() <= NUM_MAX, "non-canonical NaN");
        Val(n)
    }

    /// A number from outside the VM, whose NaN could have any bits.
    #[inline]
    pub(crate) fn num_canonical(n: f64) -> Val {
        Val(if n.is_nan() { f64::NAN } else { n })
    }

    #[inline(always)]
    pub(crate) fn bool(b: bool) -> Val {
        if b { Val::TRUE } else { Val::FALSE }
    }

    #[inline(always)]
    pub(crate) fn str(id: u32) -> Val {
        Val::tagged(TAG_STR, u64::from(id))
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

    /// Whether this is a number. Every number but NaN equals itself, a test that stays in
    /// floating-point registers; only NaN bit patterns, a NaN number or a tagged value,
    /// need the integer compare.
    #[inline(always)]
    #[allow(clippy::eq_op)]
    pub(crate) fn is_num(self) -> bool {
        self.0 == self.0 || self.bits() <= NUM_MAX
    }

    /// The number, if this is one.
    #[inline(always)]
    pub(crate) fn as_num(self) -> Option<f64> {
        self.is_num().then_some(self.0)
    }

    #[inline(always)]
    pub(crate) fn unpack(self) -> V {
        if self.is_num() {
            return V::Num(self.0);
        }
        let payload = self.bits() & PAYLOAD;
        match self.bits() >> TAG_SHIFT {
            TAG_STR => V::Str(payload as u32),
            TAG_FN => V::Fn(payload as u32),
            TAG_CLOSURE => V::Closure(payload as u32),
            TAG_CELL => V::Cell(payload as u32),
            _ => match payload {
                0 => V::Undefined,
                1 => V::Null,
                2 => V::Bool(false),
                3 => V::Bool(true),
                _ => V::Uninit,
            },
        }
    }

    #[inline]
    pub(crate) fn truthy(self) -> bool {
        match self.unpack() {
            V::Bool(b) => b,
            V::Num(n) => n != 0.0 && !n.is_nan(),
            V::Str(id) => id != EMPTY,
            V::Fn(_) | V::Closure(_) => true,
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

#[derive(Clone, Copy, Debug)]
pub(crate) struct ClosureRec {
    pub func: u32,
    pub caps_start: u32,
    pub caps_len: u32,
}

/// A program's string constants: `strs` are ranges of `units`.
#[derive(Clone, Copy)]
pub(crate) struct Pool<'a> {
    pub units: &'a [u16],
    pub strs: &'a [Str],
}

/// Everything an execution allocates. Cleared at the start of each top-level call;
/// capacity is kept, so a warmed-up VM does not allocate.
#[derive(Default)]
pub(crate) struct Heap {
    /// String code units, ranged by `strs`.
    pub strings: Vec<u16>,
    pub strs: Vec<Str>,
    pub cells: Vec<Val>,
    pub closures: Vec<ClosureRec>,
    pub captured: Vec<u32>,
}

impl Heap {
    pub(crate) fn clear(&mut self) {
        self.strings.clear();
        self.strs.clear();
        self.cells.clear();
        self.closures.clear();
        self.captured.clear();
    }

    /// Copies UTF-16 units into the string heap.
    pub(crate) fn alloc_str(&mut self, units: &[u16]) -> Result<Val, RunError> {
        let start = self.strings.len();
        self.strings.extend_from_slice(units);
        self.finish_str(start)
    }

    /// The string of the units from `start` to the end of the arena.
    fn finish_str(&mut self, start: usize) -> Result<Val, RunError> {
        if self.strings.len() == start {
            return Ok(Val::str(EMPTY));
        }
        if self.strings.len() > u32::MAX as usize || self.strs.len() >= HEAP_BIT as usize {
            self.strings.truncate(start);
            return Err(RunError::InvalidOperation("string heap exhausted"));
        }
        self.strs.push(Str {
            start: start as u32,
            len: (self.strings.len() - start) as u32,
        });
        Ok(Val::str((self.strs.len() - 1) as u32 | HEAP_BIT))
    }

    /// ECMAScript string concatenation of two non-function primitives.
    pub(crate) fn concat(&mut self, pool: Pool<'_>, a: Val, b: Val) -> Result<Val, RunError> {
        if a.is_function() || b.is_function() {
            return Err(coercion());
        }

        // A heap string that ends the arena grows in place: `s = s + x` in a loop copies
        // each piece once.
        let start = match a.unpack() {
            V::Str(id) if id & HEAP_BIT != 0 => {
                let s = self.strs[(id & !HEAP_BIT) as usize];
                if (s.start + s.len) as usize == self.strings.len() {
                    s.start as usize
                } else {
                    let start = self.strings.len();
                    self.append(pool, a);
                    start
                }
            }
            _ => {
                let start = self.strings.len();
                self.append(pool, a);
                start
            }
        };

        self.append(pool, b);
        self.finish_str(start)
    }

    fn append(&mut self, pool: Pool<'_>, v: Val) {
        match v.unpack() {
            V::Str(id) if id & HEAP_BIT != 0 => {
                let s = self.strs[(id & !HEAP_BIT) as usize];
                let start = s.start as usize;
                self.strings.extend_from_within(start..start + s.len as usize);
            }
            V::Str(id) => self.strings.extend_from_slice(pool.get(id)),
            V::Num(n) => {
                let mut buffer = ryu_js::Buffer::new();
                self.push_ascii(buffer.format(n));
            }
            V::Bool(true) => self.push_ascii("true"),
            V::Bool(false) => self.push_ascii("false"),
            V::Null => self.push_ascii("null"),
            V::Undefined | V::Uninit | V::Cell(_) => self.push_ascii("undefined"),
            V::Fn(_) | V::Closure(_) => unreachable!("checked by caller"),
        }
    }

    fn push_ascii(&mut self, text: &str) {
        self.strings.extend(text.bytes().map(u16::from));
    }
}

impl<'a> Pool<'a> {
    /// A constant string's units. `id` must not have [`HEAP_BIT`].
    #[inline]
    fn get(self, id: u32) -> &'a [u16] {
        let s = self.strs[id as usize];
        &self.units[s.start as usize..(s.start + s.len) as usize]
    }
}

/// The code units of string `id`.
#[inline]
pub(crate) fn units<'a>(pool: Pool<'a>, heap: &'a Heap, id: u32) -> &'a [u16] {
    if id & HEAP_BIT != 0 {
        let s = heap.strs[(id & !HEAP_BIT) as usize];
        &heap.strings[s.start as usize..(s.start + s.len) as usize]
    } else {
        pool.get(id)
    }
}

pub(crate) fn coercion() -> RunError {
    RunError::InvalidOperation("function coercion is outside the prototype")
}

/// What `typeof` returns, indexed by [`type_index`]. The loader makes these string
/// constants `TYPE_NAME_IDS..`, so `typeof` never allocates.
pub(crate) const TYPE_NAMES: [&str; 6] =
    ["undefined", "object", "boolean", "number", "string", "function"];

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
    }
}

/// `a === b`. Numbers compare as IEEE doubles (`NaN` is unequal to itself, `0 === -0`),
/// strings by their UTF-16 code units, functions by identity.
pub(crate) fn strict_eq(pool: Pool<'_>, heap: &Heap, a: Val, b: Val) -> bool {
    match (a.unpack(), b.unpack()) {
        (V::Num(x), V::Num(y)) => x == y,
        (V::Str(x), V::Str(y)) => x == y || units(pool, heap, x) == units(pool, heap, y),
        // The rest are equal exactly when their bits are.
        _ => a == b,
    }
}

/// `a == b` (IsLooselyEqual) for the supported primitives. Comparing a function with a
/// number or string would convert the function, which the prototype doesn't do.
pub(crate) fn loose_eq(pool: Pool<'_>, heap: &Heap, a: Val, b: Val) -> Result<bool, RunError> {
    let nullish = |v: Val| v == Val::UNDEFINED || v == Val::NULL;
    Ok(match (a.unpack(), b.unpack()) {
        _ if nullish(a) || nullish(b) => nullish(a) && nullish(b),
        (V::Num(x), V::Str(s)) | (V::Str(s), V::Num(x)) => {
            x == parse_number(units(pool, heap, s))
        }
        (V::Bool(x), other) if !matches!(other, V::Bool(_)) => {
            return loose_eq(pool, heap, Val::num(f64::from(u8::from(x))), b);
        }
        (other, V::Bool(y)) if !matches!(other, V::Bool(_)) => {
            return loose_eq(pool, heap, a, Val::num(f64::from(u8::from(y))));
        }
        (V::Fn(_) | V::Closure(_), V::Num(_) | V::Str(_))
        | (V::Num(_) | V::Str(_), V::Fn(_) | V::Closure(_)) => return Err(coercion()),
        _ => strict_eq(pool, heap, a, b),
    })
}

/// `a <= b`: two strings compare by code unit, anything else as numbers, where NaN makes
/// it false.
pub(crate) fn less_eq(pool: Pool<'_>, heap: &Heap, a: Val, b: Val) -> Result<bool, RunError> {
    Ok(match (a.unpack(), b.unpack()) {
        (V::Num(x), V::Num(y)) => x <= y,
        (V::Str(x), V::Str(y)) => units(pool, heap, x) <= units(pool, heap, y),
        _ => to_number(pool, heap, a)? <= to_number(pool, heap, b)?,
    })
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

/// `a ** b`. Unlike `powf`, `1 ** NaN` and `(-1) ** Infinity` are NaN.
pub(crate) fn pow(a: f64, b: f64) -> f64 {
    if b.is_nan() || (a.abs() == 1.0 && b.is_infinite()) {
        f64::NAN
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
        V::Str(s) => parse_number(units(pool, heap, s)),
        V::Fn(_) | V::Closure(_) => return Err(coercion()),
        V::Uninit | V::Cell(_) => {
            return Err(RunError::InvalidOperation("internal slot used as a value"));
        }
    })
}

fn is_whitespace(c: u16) -> bool {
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
        assert!(matches!(Val::str(max).unpack(), V::Str(id) if id == max));
        assert!(matches!(Val::function(7).unpack(), V::Fn(7)));
        assert!(matches!(Val::closure(max).unpack(), V::Closure(id) if id == max));
        assert!(matches!(Val::cell(3).unpack(), V::Cell(3)));
        for v in [Val::UNDEFINED, Val::NULL, Val::TRUE, Val::str(0), Val::cell(0)] {
            assert!(!v.is_num(), "{v:?}");
        }
    }

    #[test]
    fn only_the_empty_string_id_is_falsy() {
        let mut heap = Heap::default();
        assert_eq!(heap.alloc_str(&[]).unwrap(), Val::str(EMPTY));
        assert!(!Val::str(EMPTY).truthy());
        assert!(heap.alloc_str(&[b'a'.into()]).unwrap().truthy());
    }
}
