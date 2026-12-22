//! BigInt values. Small ones live in the [`Val`] itself; the rest are interned here, one
//! entry per value, so equal BigInts are the same `Val` and `===`, `Map` keys and
//! `includes` need nothing special. Entries no value reaches are freed by the collector.

use super::Heap;
use crate::{Fault, RunError};
use crate::value::{Big, Pool, SMALL_MAX, SMALL_MIN, V, Val, is_whitespace, to_int32, units};
use num_bigint::BigInt;
use num_traits::{FromPrimitive, One, Signed, ToPrimitive, Zero};
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::HashMap;
use vela_ir::NumericOp;

/// V8's limit: a BigInt of more bits is a `RangeError`.
const MAX_BITS: u64 = 1 << 30;


/// The interned BigInts, by index.
#[derive(Default)]
pub(crate) struct Bigints {
    items: Vec<Option<BigInt>>,
    marked: Vec<bool>,
    free: Vec<u32>,
    ids: HashMap<BigInt, u32>,
}

impl Bigints {
    pub(super) fn clear(&mut self) {
        self.items.clear();
        self.marked.clear();
        self.free.clear();
        self.ids.clear();
    }

    pub(super) fn mark(&mut self, index: u32) {
        if let Some(marked) = self.marked.get_mut(index as usize) {
            *marked = true;
        }
    }

    /// Frees the unmarked entries and unmarks the rest; the bytes still held.
    pub(super) fn sweep(&mut self) -> usize {
        let mut live = 0;
        for (index, (item, marked)) in self.items.iter_mut().zip(&mut self.marked).enumerate() {
            if std::mem::take(marked) {
                live += item.as_ref().map_or(0, bytes);
            } else if let Some(n) = item.take() {
                self.ids.remove(&n);
                self.free.push(index as u32);
            }
        }
        live
    }
}

/// About what `n` holds on the heap.
fn bytes(n: &BigInt) -> usize {
    n.bits().div_ceil(8) as usize + 32
}

/// An operator on numbers and BigInts: what the interpreters do when an operand is not a
/// number (an object operand has been converted to a primitive by then).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Arith {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    UShr,
    /// `-a`
    Neg,
    /// `~a`
    BitNot,
    /// `+a`
    ToNumber,
    /// ToNumeric: what `a++` returns.
    ToNumeric,
    /// `a + 1` on a numeric `a`, of its own type.
    Inc,
    /// `a - 1` on a numeric `a`.
    Dec,
}

impl Arith {
    pub(crate) fn of(op: NumericOp) -> Arith {
        match op {
            NumericOp::Pow => Arith::Pow,
            NumericOp::BitAnd => Arith::BitAnd,
            NumericOp::BitOr => Arith::BitOr,
            NumericOp::BitXor => Arith::BitXor,
            NumericOp::Shl => Arith::Shl,
            NumericOp::Shr => Arith::Shr,
            NumericOp::UShr => Arith::UShr,
        }
    }

    fn unary(self) -> bool {
        matches!(
            self,
            Arith::Neg
                | Arith::BitNot
                | Arith::ToNumber
                | Arith::ToNumeric
                | Arith::Inc
                | Arith::Dec
        )
    }

    /// On two numbers (`b` unused by the unary ones).
    pub(crate) fn number(self, a: f64, b: f64) -> f64 {
        match self {
            Arith::Add => a + b,
            Arith::Sub => a - b,
            Arith::Mul => a * b,
            Arith::Div => a / b,
            Arith::Rem => a % b,
            Arith::Pow => crate::value::pow(a, b),
            Arith::BitAnd => crate::value::numeric(NumericOp::BitAnd, a, b),
            Arith::BitOr => crate::value::numeric(NumericOp::BitOr, a, b),
            Arith::BitXor => crate::value::numeric(NumericOp::BitXor, a, b),
            Arith::Shl => crate::value::numeric(NumericOp::Shl, a, b),
            Arith::Shr => crate::value::numeric(NumericOp::Shr, a, b),
            Arith::UShr => crate::value::numeric(NumericOp::UShr, a, b),
            Arith::Neg => -a,
            Arith::BitNot => f64::from(!to_int32(a)),
            Arith::ToNumber | Arith::ToNumeric => a,
            Arith::Inc => a + 1.0,
            Arith::Dec => a - 1.0,
        }
    }
}

/// A value after ToNumeric.
enum Numeric<'a> {
    Num(f64),
    Small(i64),
    Big(&'a BigInt),
}

impl Numeric<'_> {
    fn big(&self) -> Cow<'_, BigInt> {
        match *self {
            Numeric::Small(n) => Cow::Owned(BigInt::from(n)),
            Numeric::Big(n) => Cow::Borrowed(n),
            Numeric::Num(_) => unreachable!("a number is not a BigInt"),
        }
    }
}

/// What an operator gave, before a BigInt result is interned.
enum Outcome {
    Num(f64),
    Small(i64),
    Big(BigInt),
}

impl Heap {
    /// `n` as a value: small, or the interned entry.
    pub(crate) fn bigint(&mut self, n: BigInt) -> Val {
        self.bigint_cow(Cow::Owned(n))
    }

    /// `n` as a value, cloning only when it is neither small nor already interned.
    pub(crate) fn bigint_ref_val(&mut self, n: &BigInt) -> Val {
        self.bigint_cow(Cow::Borrowed(n))
    }

    fn bigint_cow(&mut self, n: Cow<'_, BigInt>) -> Val {
        if let Some(small) = n.to_i64().filter(|n| (SMALL_MIN..=SMALL_MAX).contains(n)) {
            return Val::small_bigint(small);
        }
        if let Some(&index) = self.bigints.ids.get(n.as_ref()) {
            return Val::heap_bigint(index);
        }
        let n = n.into_owned();
        self.allocated += bytes(&n);
        let index = match self.bigints.free.pop() {
            Some(index) => {
                self.bigints.items[index as usize] = Some(n.clone());
                index
            }
            None => {
                self.bigints.items.push(Some(n.clone()));
                self.bigints.marked.push(false);
                (self.bigints.items.len() - 1) as u32
            }
        };
        self.bigints.ids.insert(n, index);
        Val::heap_bigint(index)
    }

    /// `n` as a value.
    pub(crate) fn bigint_i64(&mut self, n: i64) -> Val {
        if (SMALL_MIN..=SMALL_MAX).contains(&n) {
            Val::small_bigint(n)
        } else {
            self.bigint(BigInt::from(n))
        }
    }

    /// The BigInt `value` is, if it is one.
    pub(crate) fn big(&self, value: Val) -> Option<Cow<'_, BigInt>> {
        match value.unpack() {
            V::BigInt(Big::Small(n)) => Some(Cow::Owned(BigInt::from(n))),
            V::BigInt(Big::Heap(index)) => self.bigint_ref(index).map(Cow::Borrowed),
            _ => None,
        }
    }

    fn bigint_ref(&self, index: u32) -> Option<&BigInt> {
        self.bigints.items.get(index as usize)?.as_ref()
    }

    pub(super) fn mark_bigint(&mut self, index: u32) {
        self.bigints.mark(index);
    }

    /// ToNumeric of a primitive.
    fn numeric(&self, pool: Pool<'_>, value: Val) -> Result<Numeric<'_>, RunError> {
        Ok(match value.unpack() {
            V::BigInt(Big::Small(n)) => Numeric::Small(n),
            V::BigInt(Big::Heap(index)) => match self.bigint_ref(index) {
                Some(n) => Numeric::Big(n),
                None => return Err(RunError::Fault(Fault::FreedBigInt)),
            },
            _ => Numeric::Num(crate::value::to_number(pool, self, value)?),
        })
    }

    /// `a op b` (`op a` for the unary ones) on primitives, as JavaScript defines it for
    /// numbers, BigInts and what converts to them. `+` with a string concatenates.
    pub(crate) fn operate(
        &mut self,
        pool: Pool<'_>,
        op: Arith,
        a: Val,
        b: Val,
    ) -> Result<Val, RunError> {
        if let (V::BigInt(Big::Small(x)), V::BigInt(Big::Small(y))) = (a.unpack(), b.unpack())
            && !op.unary()
        {
            let outcome = binary(op, &Numeric::Small(x), &Numeric::Small(y))?;
            return Ok(self.outcome(outcome));
        }
        let textual = |v: Val| matches!(v.unpack(), V::Str(_) | V::Object(_) | V::Array(_));
        if op == Arith::Add && (textual(a) || textual(b)) {
            return self.concat(pool, a, b);
        }
        let outcome = {
            let x = self.numeric(pool, a)?;
            if op.unary() {
                unary(op, &x)?
            } else {
                match (x, self.numeric(pool, b)?) {
                    (Numeric::Num(x), Numeric::Num(y)) => Outcome::Num(op.number(x, y)),
                    (Numeric::Num(_), _) | (_, Numeric::Num(_)) => {
                        return Err(RunError::Fault(Fault::BigIntMix));
                    }
                    (x, y) => binary(op, &x, &y)?,
                }
            }
        };
        Ok(self.outcome(outcome))
    }

    fn outcome(&mut self, outcome: Outcome) -> Val {
        match outcome {
            Outcome::Num(n) => Val::num_canonical(n),
            Outcome::Small(n) => self.bigint_i64(n),
            Outcome::Big(n) => self.bigint(n),
        }
    }

    /// `BigInt(value)` for a primitive: a boolean, an integral number (`from_number`), a
    /// string that parses. `None` for anything else, which the prelude refuses with the
    /// error JavaScript throws for it.
    pub(crate) fn bigint_from(
        &mut self,
        pool: Pool<'_>,
        value: Val,
        from_number: bool,
    ) -> Option<Val> {
        match value.unpack() {
            V::BigInt(_) => Some(value),
            V::Bool(b) => Some(Val::small_bigint(i64::from(b))),
            V::Num(n) if from_number => bigint_of_f64(n).map(|n| self.bigint(n)),
            V::Str(s) => {
                let n = parse_bigint(&units(pool, self, s).wide())?;
                Some(self.bigint(n))
            }
            _ => None,
        }
    }

    /// `Cannot convert 1 to a BigInt`: storing a non-BigInt in a 64-bit element.
    pub(crate) fn not_bigint(&self, pool: Pool<'_>, value: Val) -> RunError {
        let shown = self
            .to_units(pool, value)
            .map_or_else(|_| "Symbol()".into(), |u| String::from_utf16_lossy(&u));
        RunError::Detailed {
            fault: Fault::ToBigInt,
            message: format!("Cannot convert {shown} to a BigInt"),
        }
    }

    /// The BigInt `value` is, as a number (`Number(1n)`), or `None` if it is none.
    pub(crate) fn bigint_number(&self, value: Val) -> Option<f64> {
        self.big(value).map(|n| big_to_f64(&n))
    }

    /// `value.toString(radix)`'s digits, if it is a BigInt.
    pub(crate) fn bigint_units(&self, value: Val, radix: u32) -> Option<Vec<u16>> {
        let text = match value.unpack() {
            V::BigInt(Big::Small(n)) if radix == 10 => n.to_string(),
            _ => self.big(value)?.to_str_radix(radix),
        };
        Some(text.encode_utf16().collect())
    }

    /// `BigInt.asIntN(bits, n)` (`signed`) or `asUintN`.
    pub(crate) fn bigint_as_n(
        &mut self,
        bits: u64,
        value: Val,
        signed: bool,
    ) -> Result<Val, RunError> {
        let Some(n) = self.big(value) else {
            return Err(RunError::Fault(Fault::ToBigInt));
        };
        // Wider than any BigInt: `n` fits as it is, but a negative one has no unsigned
        // value that could be made.
        if bits > MAX_BITS {
            return match signed || n.sign() != num_bigint::Sign::Minus {
                true => Ok(value),
                false => Err(RunError::Fault(Fault::BigIntTooBig)),
            };
        }
        let wrapped = wrap(&n, bits, signed);
        Ok(self.bigint(wrapped))
    }

    /// The low 64 bits of a BigInt, for a 64-bit element.
    pub(crate) fn bigint_word(&self, value: Val) -> Option<u64> {
        match value.unpack() {
            V::BigInt(Big::Small(n)) => Some(n as u64),
            _ => {
                let n = self.big(value)?;
                Some(wrap(&n, 64, false).to_u64().unwrap_or(0))
            }
        }
    }

    /// `a < b` (`Less`), as a comparison, where a BigInt is an operand and the other is a
    /// primitive or the units of a string. `None` when they do not compare (NaN, a string
    /// that is no BigInt).
    pub(crate) fn compare_numeric(
        &self,
        pool: Pool<'_>,
        a: Operand<'_>,
        b: Operand<'_>,
    ) -> Result<Option<Ordering>, RunError> {
        let x = self.comparable(pool, a)?;
        let y = self.comparable(pool, b)?;
        Ok(match (x, y) {
            (Some(Cmp::Num(x)), Some(Cmp::Num(y))) => x.partial_cmp(&y),
            (Some(Cmp::Big(x)), Some(Cmp::Big(y))) => Some(x.cmp(&y)),
            (Some(Cmp::Big(x)), Some(Cmp::Num(y))) => compare_big_number(&x, y),
            (Some(Cmp::Num(x)), Some(Cmp::Big(y))) => {
                compare_big_number(&y, x).map(Ordering::reverse)
            }
            _ => None,
        })
    }

    fn comparable(
        &self,
        pool: Pool<'_>,
        operand: Operand<'_>,
    ) -> Result<Option<Cmp<'_>>, RunError> {
        Ok(Some(match operand {
            Operand::Units(units) => match parse_bigint(units) {
                Some(n) => Cmp::Big(Cow::Owned(n)),
                None => return Ok(None),
            },
            Operand::Value(value) => match self.big(value) {
                Some(n) => Cmp::Big(n),
                None => match value.unpack() {
                    V::Str(s) => match parse_bigint(&units(pool, self, s).wide()) {
                        Some(n) => Cmp::Big(Cow::Owned(n)),
                        None => return Ok(None),
                    },
                    _ => Cmp::Num(crate::value::to_number(pool, self, value)?),
                },
            },
        }))
    }

    /// `a == b` where `a` is a BigInt and `b` a number or string.
    pub(crate) fn bigint_loose_eq(&self, pool: Pool<'_>, a: Val, b: Val) -> Result<bool, RunError> {
        if matches!(b.unpack(), V::BigInt(_)) {
            return Ok(a == b);
        }
        if let V::Str(_) = b.unpack() {
            // A string that is no BigInt equals none.
            let is_big = |v: Val| self.comparable(pool, Operand::Value(v));
            return Ok(matches!(
                (is_big(a)?, is_big(b)?),
                (Some(Cmp::Big(x)), Some(Cmp::Big(y))) if x == y
            ));
        }
        Ok(
            self.compare_numeric(pool, Operand::Value(a), Operand::Value(b))?
                == Some(Ordering::Equal),
        )
    }
}

/// A comparison operand: a value, or a string's units after ToPrimitive.
pub(crate) enum Operand<'a> {
    Value(Val),
    Units(&'a [u16]),
}

enum Cmp<'a> {
    Num(f64),
    Big(Cow<'a, BigInt>),
}

fn unary(op: Arith, x: &Numeric<'_>) -> Result<Outcome, RunError> {
    Ok(match (op, x) {
        (_, Numeric::Num(n)) => Outcome::Num(op.number(*n, 0.0)),
        (Arith::ToNumber, _) => return Err(RunError::Fault(Fault::BigIntToNumber)),
        (Arith::ToNumeric, Numeric::Small(n)) => Outcome::Small(*n),
        (Arith::ToNumeric, Numeric::Big(n)) => Outcome::Big((*n).clone()),
        // Small values are 47 bits: these cannot overflow an `i64`.
        (Arith::Neg, Numeric::Small(n)) => Outcome::Small(-n),
        (Arith::BitNot, Numeric::Small(n)) => Outcome::Small(!n),
        (Arith::Inc, Numeric::Small(n)) => Outcome::Small(n + 1),
        (Arith::Dec, Numeric::Small(n)) => Outcome::Small(n - 1),
        (Arith::Neg, Numeric::Big(n)) => Outcome::Big(-*n),
        (Arith::BitNot, Numeric::Big(n)) => Outcome::Big(!*n),
        (Arith::Inc, Numeric::Big(n)) => Outcome::Big(*n + 1),
        (Arith::Dec, Numeric::Big(n)) => Outcome::Big(*n - 1),
        _ => unreachable!("a binary operator in unary"),
    })
}

fn binary(op: Arith, x: &Numeric<'_>, y: &Numeric<'_>) -> Result<Outcome, RunError> {
    if let (Numeric::Small(a), Numeric::Small(b)) = (x, y) {
        let (a, b) = (*a, *b);
        // 47-bit operands: sums and bitwise results fit; products may not.
        let small = match op {
            Arith::Add => Some(a + b),
            Arith::Sub => Some(a - b),
            Arith::Mul => a.checked_mul(b),
            Arith::Div if b != 0 => Some(a / b),
            Arith::Rem if b != 0 => Some(a % b),
            Arith::BitAnd => Some(a & b),
            Arith::BitOr => Some(a | b),
            Arith::BitXor => Some(a ^ b),
            Arith::Shr if (0..64).contains(&b) => Some(a >> b),
            Arith::Shr if b >= 64 => Some(if a < 0 { -1 } else { 0 }),
            _ => None,
        };
        if let Some(n) = small {
            return Ok(Outcome::Small(n));
        }
    }
    let (a, b) = (x.big(), y.big());
    let (a, b) = (a.as_ref(), b.as_ref());
    let too_big = || RunError::Fault(Fault::BigIntTooBig);
    Ok(Outcome::Big(match op {
        Arith::Add => a + b,
        Arith::Sub => a - b,
        Arith::Mul => {
            if a.bits() + b.bits() > MAX_BITS {
                return Err(too_big());
            }
            a * b
        }
        Arith::Div | Arith::Rem if b.is_zero() => {
            return Err(RunError::Fault(Fault::DivisionByZero));
        }
        Arith::Div => a / b,
        Arith::Rem => a % b,
        Arith::Pow => {
            if b.is_negative() {
                return Err(RunError::Fault(Fault::NegativeExponent));
            }
            if a.is_zero() || a.is_one() {
                return Ok(Outcome::Big(if b.is_zero() {
                    BigInt::one()
                } else {
                    a.clone()
                }));
            }
            if (-a).is_one() {
                let odd = b.bit(0);
                return Ok(Outcome::Small(if odd { -1 } else { 1 }));
            }
            let exponent = b
                .to_u64()
                .filter(|&e| e.saturating_mul(a.bits().saturating_sub(1).max(1)) <= MAX_BITS);
            match exponent {
                Some(e) => a.pow(e as u32),
                None => return Err(too_big()),
            }
        }
        Arith::BitAnd => a & b,
        Arith::BitOr => a | b,
        Arith::BitXor => a ^ b,
        Arith::Shl | Arith::Shr => {
            let left = (op == Arith::Shl) != b.is_negative();
            let count = b.magnitude();
            if left {
                match count
                    .to_u64()
                    .filter(|&c| a.is_zero() || a.bits() + c <= MAX_BITS)
                {
                    Some(c) => a << c,
                    None => return Err(too_big()),
                }
            } else {
                match count.to_u64().filter(|&c| c < a.bits() + 1) {
                    Some(c) => a >> c,
                    None => BigInt::from(if a.is_negative() { -1 } else { 0 }),
                }
            }
        }
        Arith::UShr => return Err(RunError::Fault(Fault::BigIntUnsignedShift)),
        _ => unreachable!("a unary operator in binary"),
    }))
}

/// `n` modulo 2^`bits`, as a signed or an unsigned `bits`-bit integer.
fn wrap(n: &BigInt, bits: u64, signed: bool) -> BigInt {
    if bits == 0 {
        return BigInt::zero();
    }
    let modulus = BigInt::one() << bits;
    let mut low = n & (&modulus - 1u8);
    if signed && low.bit(bits - 1) {
        low -= modulus;
    }
    low
}

/// `n` exactly, if it is an integer.
pub(crate) fn bigint_of_f64(n: f64) -> Option<BigInt> {
    if n.is_finite() && n.trunc() == n {
        BigInt::from_f64(n)
    } else {
        None
    }
}

/// The nearest number, ties to even.
pub(crate) fn big_to_f64(n: &BigInt) -> f64 {
    n.to_f64().unwrap_or(if n.is_negative() {
        f64::NEG_INFINITY
    } else {
        f64::INFINITY
    })
}

/// How `b` compares with `n`; `None` for NaN.
fn compare_big_number(b: &BigInt, n: f64) -> Option<Ordering> {
    if n.is_nan() {
        return None;
    }
    if n.is_infinite() {
        return Some(if n > 0.0 {
            Ordering::Less
        } else {
            Ordering::Greater
        });
    }
    let whole = n.trunc();
    let truncated = BigInt::from_f64(whole)?;
    Some(match b.cmp(&truncated) {
        // Equal to the integer part: the fraction decides.
        Ordering::Equal => 0.0.partial_cmp(&(n - whole))?,
        order => order,
    })
}

/// StringToBigInt: decimal with an optional sign, or `0x`, `0o`, `0b` digits, between
/// whitespace; empty is 0. `None` for anything else.
pub(crate) fn parse_bigint(units: &[u16]) -> Option<BigInt> {
    let start = units
        .iter()
        .position(|&c| !is_whitespace(c))
        .unwrap_or(units.len());
    let end = units
        .iter()
        .rposition(|&c| !is_whitespace(c))
        .map_or(start, |i| i + 1);
    let text: Vec<u8> = units[start..end]
        .iter()
        .map(|&c| u8::try_from(c).ok())
        .collect::<Option<_>>()?;
    if text.is_empty() {
        return Some(BigInt::zero());
    }
    let (radix, digits, negative) = match text.as_slice() {
        [b'0', b'x' | b'X', rest @ ..] => (16, rest, false),
        [b'0', b'o' | b'O', rest @ ..] => (8, rest, false),
        [b'0', b'b' | b'B', rest @ ..] => (2, rest, false),
        [b'-', rest @ ..] => (10, rest, true),
        [b'+', rest @ ..] => (10, rest, false),
        rest => (10, rest, false),
    };
    // `parse_bytes` would take separators and signs, which JavaScript does not.
    if digits.is_empty() || !digits.iter().all(|&d| (d as char).is_digit(radix)) {
        return None;
    }
    let n = BigInt::parse_bytes(digits, radix)?;
    Some(if negative { -n } else { n })
}
