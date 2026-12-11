//! Internal value representation. `Val` is 16 bytes and `Copy`: strings, closures and
//! cells are indices into per-execution arenas that are cleared, not freed, between runs.

use crate::RunError;
use vela_ir::NumericOp;

/// Set on `Str::start` when the string lives in the execution heap instead of the
/// program's constant pool.
pub(crate) const HEAP_BIT: u32 = 1 << 31;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Str {
    pub start: u32,
    pub len: u32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Val {
    Undefined,
    Null,
    Bool(bool),
    Num(f64),
    Str(Str),
    /// A function with no captures, by function index.
    Fn(u32),
    /// A closure record in the execution heap.
    Closure(u32),
    /// Temporal dead zone marker for a declared but uninitialized local.
    Uninit,
    /// A frame slot holding a captured binding stored in the cell arena.
    Cell(u32),
}

const _: () = assert!(std::mem::size_of::<Val>() == 16);

impl Val {
    #[inline]
    pub(crate) fn truthy(self) -> bool {
        match self {
            Val::Bool(b) => b,
            Val::Num(n) => n != 0.0 && !n.is_nan(),
            Val::Str(s) => s.len != 0,
            Val::Fn(_) | Val::Closure(_) => true,
            Val::Undefined | Val::Null | Val::Uninit | Val::Cell(_) => false,
        }
    }

    #[inline]
    pub(crate) fn is_function(self) -> bool {
        matches!(self, Val::Fn(_) | Val::Closure(_))
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ClosureRec {
    pub func: u32,
    pub caps_start: u32,
    pub caps_len: u32,
}

/// Everything an execution allocates. Cleared at the start of each top-level call;
/// capacity is kept, so a warmed-up VM does not allocate.
#[derive(Default)]
pub(crate) struct Heap {
    pub strings: Vec<u16>,
    pub cells: Vec<Val>,
    pub closures: Vec<ClosureRec>,
    pub captured: Vec<u32>,
}

impl Heap {
    pub(crate) fn clear(&mut self) {
        self.strings.clear();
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

    fn finish_str(&mut self, start: usize) -> Result<Val, RunError> {
        if self.strings.len() >= HEAP_BIT as usize {
            self.strings.truncate(start);
            return Err(RunError::InvalidOperation("string heap exhausted"));
        }
        Ok(Val::Str(Str {
            start: start as u32 | HEAP_BIT,
            len: (self.strings.len() - start) as u32,
        }))
    }

    /// ECMAScript string concatenation of two non-function primitives.
    pub(crate) fn concat(&mut self, pool: &[u16], a: Val, b: Val) -> Result<Val, RunError> {
        if a.is_function() || b.is_function() {
            return Err(coercion());
        }

        let start = match a {
            Val::Str(s)
                if s.start & HEAP_BIT != 0
                    && (s.start & !HEAP_BIT) as usize + s.len as usize == self.strings.len() =>
            {
                (s.start & !HEAP_BIT) as usize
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

    fn append(&mut self, pool: &[u16], v: Val) {
        match v {
            Val::Str(s) => {
                let start = (s.start & !HEAP_BIT) as usize;
                let range = start..start + s.len as usize;
                if s.start & HEAP_BIT != 0 {
                    self.strings.extend_from_within(range);
                } else {
                    self.strings.extend_from_slice(&pool[range]);
                }
            }
            Val::Num(n) => {
                let mut buffer = ryu_js::Buffer::new();
                self.push_ascii(buffer.format(n));
            }
            Val::Bool(true) => self.push_ascii("true"),
            Val::Bool(false) => self.push_ascii("false"),
            Val::Null => self.push_ascii("null"),
            Val::Undefined | Val::Uninit | Val::Cell(_) => self.push_ascii("undefined"),
            Val::Fn(_) | Val::Closure(_) => unreachable!("checked by caller"),
        }
    }

    fn push_ascii(&mut self, text: &str) {
        self.strings.extend(text.bytes().map(u16::from));
    }
}

#[inline]
pub(crate) fn slice<'a>(pool: &'a [u16], heap: &'a [u16], s: Str) -> &'a [u16] {
    let start = (s.start & !HEAP_BIT) as usize;
    let range = start..start + s.len as usize;
    if s.start & HEAP_BIT != 0 {
        &heap[range]
    } else {
        &pool[range]
    }
}

pub(crate) fn coercion() -> RunError {
    RunError::InvalidOperation("function coercion is outside the prototype")
}

/// What `typeof` returns, indexed by [`type_index`]. The loader puts these strings at the
/// start of every program's constant pool, so `typeof` never allocates.
pub(crate) const TYPE_NAMES: [&str; 6] =
    ["undefined", "object", "boolean", "number", "string", "function"];

/// `typeof v`, as an index into [`TYPE_NAMES`]. `null` is `"object"`.
#[inline]
pub(crate) fn type_index(v: Val) -> usize {
    match v {
        Val::Undefined | Val::Uninit | Val::Cell(_) => 0,
        Val::Null => 1,
        Val::Bool(_) => 2,
        Val::Num(_) => 3,
        Val::Str(_) => 4,
        Val::Fn(_) | Val::Closure(_) => 5,
    }
}

/// `a === b`. Numbers compare as IEEE doubles (`NaN` is unequal to itself, `0 === -0`),
/// strings by their UTF-16 code units, functions by identity.
pub(crate) fn strict_eq(pool: &[u16], heap: &[u16], a: Val, b: Val) -> bool {
    match (a, b) {
        (Val::Num(x), Val::Num(y)) => x == y,
        (Val::Str(x), Val::Str(y)) => {
            x.len == y.len && slice(pool, heap, x) == slice(pool, heap, y)
        }
        (Val::Bool(x), Val::Bool(y)) => x == y,
        (Val::Undefined, Val::Undefined) | (Val::Null, Val::Null) => true,
        (Val::Fn(x), Val::Fn(y)) | (Val::Closure(x), Val::Closure(y)) => x == y,
        _ => false,
    }
}

/// `a == b` (IsLooselyEqual) for the supported primitives. Comparing a function with a
/// number or string would convert the function, which the prototype doesn't do.
pub(crate) fn loose_eq(pool: &[u16], heap: &[u16], a: Val, b: Val) -> Result<bool, RunError> {
    let nullish = |v: Val| matches!(v, Val::Undefined | Val::Null);
    Ok(match (a, b) {
        (a, b) if nullish(a) || nullish(b) => nullish(a) && nullish(b),
        (Val::Num(x), Val::Str(s)) | (Val::Str(s), Val::Num(x)) => {
            x == parse_number(slice(pool, heap, s))
        }
        (Val::Bool(x), other) | (other, Val::Bool(x)) if !matches!(other, Val::Bool(_)) => {
            return loose_eq(pool, heap, Val::Num(f64::from(u8::from(x))), other);
        }
        (Val::Fn(_) | Val::Closure(_), Val::Num(_) | Val::Str(_))
        | (Val::Num(_) | Val::Str(_), Val::Fn(_) | Val::Closure(_)) => return Err(coercion()),
        (a, b) => strict_eq(pool, heap, a, b),
    })
}

/// `a <= b`: two strings compare by code unit, anything else as numbers, where NaN makes
/// it false.
pub(crate) fn less_eq(pool: &[u16], heap: &[u16], a: Val, b: Val) -> Result<bool, RunError> {
    Ok(match (a, b) {
        (Val::Num(x), Val::Num(y)) => x <= y,
        (Val::Str(x), Val::Str(y)) => slice(pool, heap, x) <= slice(pool, heap, y),
        (a, b) => to_number(pool, heap, a)? <= to_number(pool, heap, b)?,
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
pub(crate) fn to_number(pool: &[u16], heap: &[u16], v: Val) -> Result<f64, RunError> {
    Ok(match v {
        Val::Num(n) => n,
        Val::Bool(b) => f64::from(u8::from(b)),
        Val::Null => 0.0,
        Val::Undefined => f64::NAN,
        Val::Str(s) => parse_number(slice(pool, heap, s)),
        Val::Fn(_) | Val::Closure(_) => return Err(coercion()),
        Val::Uninit | Val::Cell(_) => {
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
