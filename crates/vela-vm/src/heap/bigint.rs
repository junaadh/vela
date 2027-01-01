//! BigInt values. Small ones live in the [`Val`] itself; the rest are interned here, one
//! entry per value, so equal BigInts are the same `Val` and `===`, `Map` keys and
//! `includes` need nothing special. Entries no value reaches are freed by the collector.

use super::Heap;
use crate::{Fault, RunError};
use crate::value::{Big, Pool, SMALL_MAX, SMALL_MIN, V, Val, is_whitespace, to_int32, units};
use num_bigint::{BigInt, Sign};
use hashbrown::HashTable;
use num_traits::{FromPrimitive, One, Signed, ToPrimitive, Zero};
use std::hash::BuildHasher;
use std::borrow::Cow;
use std::cmp::Ordering;
use vela_ir::NumericOp;

/// V8's limit: a BigInt of more bits is a `RangeError`.
const MAX_BITS: u64 = 1 << 30;


/// An interned BigInt, by its size alone: `Wide` whenever it fits.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Held {
    Wide(i128),
    /// Boxed, so that the others take less room.
    Big(Box<BigInt>),
}

/// The interned BigInts, by index.
#[derive(Default)]
pub(crate) struct Bigints {
    items: Vec<Option<Held>>,
    marked: Vec<bool>,
    free: Vec<u32>,
    /// Of the `Wide` ones, their places only: a loop makes values faster than collections free
    /// them, and a table with the values in it would be the larger part of what they cost.
    wide: HashTable<u32>,
    hasher: foldhash::fast::RandomState,
    big: crate::FastMap<BigInt, u32>,
}

/// The value at `index`, one of `Bigints::wide`'s.
#[inline]
fn wide_at(items: &[Option<Held>], index: u32) -> i128 {
    match items[index as usize] {
        Some(Held::Wide(n)) => n,
        _ => unreachable!("`wide` has the places of the wide ones"),
    }
}

impl Bigints {
    pub(super) fn clear(&mut self) {
        self.items.clear();
        self.marked.clear();
        self.free.clear();
        self.wide.clear();
        self.big.clear();
    }

    pub(super) fn mark(&mut self, index: u32) {
        if let Some(marked) = self.marked.get_mut(index as usize) {
            *marked = true;
        }
    }

    /// The bytes of entry `index`.
    pub(super) fn size(&self, index: u32) -> usize {
        self.items.get(index as usize).and_then(Option::as_ref).map_or(0, bytes)
    }

    /// Frees the unmarked entries and unmarks the rest; the bytes still held.
    pub(super) fn sweep(&mut self) -> usize {
        let mut live = 0;
        let (mut kept, mut freed) = (0, 0);
        for (item, &marked) in self.items.iter().zip(&self.marked) {
            match item {
                Some(Held::Wide(_)) if marked => kept += 1,
                Some(Held::Wide(_)) => freed += 1,
                _ => {}
            }
        }
        // Mostly all are garbage: then the table is made again of the rest, which costs less
        // than taking the others out one by one.
        let remade = freed > kept;
        if remade {
            self.wide.clear();
        }
        for (index, (item, marked)) in self.items.iter_mut().zip(&mut self.marked).enumerate() {
            let index = index as u32;
            if std::mem::take(marked) {
                live += item.as_ref().map_or(0, bytes);
                if remade && let Some(Held::Wide(n)) = item {
                    let hash = self.hasher.hash_one(*n);
                    // Room for them was there before.
                    self.wide.insert_unique(hash, index, |_| unreachable!("no growth"));
                }
            } else if let Some(held) = item.take() {
                match held {
                    Held::Wide(n) => {
                        if !remade && let Ok(entry) = self.wide.find_entry(self.hasher.hash_one(n), |&at| at == index) {
                            entry.remove();
                        }
                    }
                    Held::Big(n) => {
                        self.big.remove(&*n);
                    }
                }
                self.free.push(index);
            }
        }
        live
    }
}

/// Puts `held` in a free place, or a new one: its index. (Beside a borrowed map of ids.)
fn add(items: &mut Vec<Option<Held>>, marked: &mut Vec<bool>, free: &mut Vec<u32>, held: Held) -> u32 {
    match free.pop() {
        Some(index) => {
            items[index as usize] = Some(held);
            index
        }
        None => {
            items.push(Some(held));
            marked.push(false);
            (items.len() - 1) as u32
        }
    }
}

/// About what `held` holds on the heap.
fn bytes(held: &Held) -> usize {
    match held {
        Held::Wide(_) => 64,
        Held::Big(n) => n.bits().div_ceil(8) as usize + 64,
    }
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
    Wide(i128),
    Big(&'a BigInt),
}

impl Numeric<'_> {
    fn big(&self) -> Cow<'_, BigInt> {
        match *self {
            Numeric::Wide(n) => Cow::Owned(BigInt::from(n)),
            Numeric::Big(n) => Cow::Borrowed(n),
            Numeric::Num(_) => unreachable!("a number is not a BigInt"),
        }
    }
}

/// What an operator gave, before a BigInt result is interned.
enum Outcome {
    Num(f64),
    Wide(i128),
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
        if let Some(wide) = n.to_i128() {
            return self.bigint_wide(wide);
        }
        if let Some(&index) = self.bigints.big.get(n.as_ref()) {
            return Val::heap_bigint(index);
        }
        let n = n.into_owned();
        let held = Held::Big(Box::new(n.clone()));
        self.allocated += bytes(&held);
        let index = add(&mut self.bigints.items, &mut self.bigints.marked, &mut self.bigints.free, held);
        self.bigints.big.insert(n, index);
        Val::heap_bigint(index)
    }

    /// `n` as a value.
    pub(crate) fn bigint_i64(&mut self, n: i64) -> Val {
        if (SMALL_MIN..=SMALL_MAX).contains(&n) { Val::small_bigint(n) } else { self.bigint_wide(n.into()) }
    }

    /// `n` as a value.
    pub(crate) fn bigint_wide(&mut self, n: i128) -> Val {
        if let Ok(small) = i64::try_from(n)
            && (SMALL_MIN..=SMALL_MAX).contains(&small)
        {
            return Val::small_bigint(small);
        }
        let Bigints { items, marked, free, wide, hasher, .. } = &mut self.bigints;
        let hash = hasher.hash_one(n);
        if let Some(&index) = wide.find(hash, |&at| wide_at(items, at) == n) {
            return Val::heap_bigint(index);
        }
        let held = Held::Wide(n);
        self.allocated += bytes(&held);
        let index = add(items, marked, free, held);
        wide.insert_unique(hash, index, |&at| hasher.hash_one(wide_at(items, at)));
        Val::heap_bigint(index)
    }

    /// The BigInt `value` is, if it is one.
    pub(crate) fn big(&self, value: Val) -> Option<Cow<'_, BigInt>> {
        match value.unpack() {
            V::BigInt(Big::Small(n)) => Some(Cow::Owned(BigInt::from(n))),
            V::BigInt(Big::Heap(index)) => self.bigint_held(index).map(|held| match held {
                Held::Wide(n) => Cow::Owned(BigInt::from(*n)),
                Held::Big(n) => Cow::Borrowed(n.as_ref()),
            }),
            _ => None,
        }
    }

    /// The BigInt `value` is, if it is one that fits.
    pub(crate) fn wide(&self, value: Val) -> Option<i128> {
        match value.unpack() {
            V::BigInt(Big::Small(n)) => Some(n.into()),
            V::BigInt(Big::Heap(index)) => match self.bigint_held(index)? {
                Held::Wide(n) => Some(*n),
                Held::Big(_) => None,
            },
            _ => None,
        }
    }

    fn bigint_held(&self, index: u32) -> Option<&Held> {
        self.bigints.items.get(index as usize)?.as_ref()
    }

    pub(super) fn mark_bigint(&mut self, index: u32) {
        self.bigints.mark(index);
    }

    /// ToNumeric of a primitive.
    fn numeric(&self, pool: Pool<'_>, value: Val) -> Result<Numeric<'_>, RunError> {
        Ok(match value.unpack() {
            V::BigInt(Big::Small(n)) => Numeric::Wide(n.into()),
            V::BigInt(Big::Heap(index)) => match self.bigint_held(index) {
                Some(Held::Wide(n)) => Numeric::Wide(*n),
                Some(Held::Big(n)) => Numeric::Big(n),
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
        if let (V::BigInt(Big::Small(x)), V::BigInt(Big::Small(y))) = (a.unpack(), b.unpack()) {
            if let Some(n) = small(op, x, y) {
                return Ok(self.bigint_i64(n));
            }
            if op == Arith::Mul {
                return Ok(self.bigint_wide(i128::from(x) * i128::from(y)));
            }
        }
        if let V::BigInt(Big::Small(x)) = a.unpack()
            && let Some(n) = small_unary(op, x)
        {
            return Ok(self.bigint_i64(n));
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
            Outcome::Wide(n) => self.bigint_wide(n),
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
            V::Num(n) if from_number && n.trunc() == n && n.abs() < WIDE_END => Some(self.bigint_wide(n as i128)),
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
        match self.wide(value) {
            Some(n) => Some(n as f64),
            None => self.big(value).map(|n| big_to_f64(&n)),
        }
    }

    /// `value.toString(radix)`'s digits, if it is a BigInt.
    pub(crate) fn bigint_units(&self, value: Val, radix: u32) -> Option<Vec<u16>> {
        let text = match self.wide(value) {
            Some(n) if radix == 10 => n.to_string(),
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
        if let Some(n) = self.wide(value) {
            // One that is not negative is its own unsigned value.
            if bits >= 128 && signed || bits >= 127 && n >= 0 {
                return Ok(value);
            }
            if bits < 127 {
                let low = n & ((1 << bits) - 1);
                let negative = signed && bits > 0 && low >> (bits - 1) == 1;
                return Ok(self.bigint_wide(if negative { low - (1 << bits) } else { low }));
            }
        }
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
        match self.wide(value) {
            Some(n) => Some(n as u64),
            None => {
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
            (Some(Cmp::Wide(x)), Some(Cmp::Wide(y))) => Some(x.cmp(&y)),
            (Some(Cmp::Wide(x)), Some(Cmp::Num(y))) => compare_wide_number(x, y),
            (Some(Cmp::Num(x)), Some(Cmp::Wide(y))) => compare_wide_number(y, x).map(Ordering::reverse),
            (Some(Cmp::Big(x)), Some(Cmp::Big(y))) => Some(x.cmp(&y)),
            // Past every one that fits: its sign decides.
            (Some(Cmp::Big(x)), Some(Cmp::Wide(_))) => Some(if x.is_negative() { Ordering::Less } else { Ordering::Greater }),
            (Some(Cmp::Wide(_)), Some(Cmp::Big(y))) => Some(if y.is_negative() { Ordering::Greater } else { Ordering::Less }),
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
        let parsed = |units: &[u16]| {
            parse_bigint(units).map(|n| match n.to_i128() {
                Some(n) => Cmp::Wide(n),
                None => Cmp::Big(Cow::Owned(n)),
            })
        };
        Ok(match operand {
            Operand::Units(units) => parsed(units),
            Operand::Value(value) => match self.wide(value) {
                Some(n) => Some(Cmp::Wide(n)),
                None => match (self.big(value), value.unpack()) {
                    (Some(n), _) => Some(Cmp::Big(n)),
                    (None, V::Str(s)) => parsed(&units(pool, self, s).wide()),
                    _ => Some(Cmp::Num(crate::value::to_number(pool, self, value)?)),
                },
            },
        })
    }

    /// `a == b` where `a` is a BigInt and `b` a number or string.
    pub(crate) fn bigint_loose_eq(&self, pool: Pool<'_>, a: Val, b: Val) -> Result<bool, RunError> {
        if matches!(b.unpack(), V::BigInt(_)) {
            return Ok(a == b);
        }
        if let V::Str(_) = b.unpack() {
            // A string that is no BigInt equals none.
            return Ok(match (self.comparable(pool, Operand::Value(a))?, self.comparable(pool, Operand::Value(b))?) {
                (Some(Cmp::Wide(x)), Some(Cmp::Wide(y))) => x == y,
                (Some(Cmp::Big(x)), Some(Cmp::Big(y))) => x == y,
                _ => false,
            });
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

/// `Wide` whenever it fits.
enum Cmp<'a> {
    Num(f64),
    Wide(i128),
    Big(Cow<'a, BigInt>),
}

fn unary(op: Arith, x: &Numeric<'_>) -> Result<Outcome, RunError> {
    Ok(match (op, x) {
        (_, Numeric::Num(n)) => Outcome::Num(op.number(*n, 0.0)),
        (Arith::ToNumber, _) => return Err(RunError::Fault(Fault::BigIntToNumber)),
        (Arith::ToNumeric, Numeric::Wide(n)) => Outcome::Wide(*n),
        (Arith::ToNumeric, Numeric::Big(n)) => Outcome::Big((*n).clone()),
        (Arith::BitNot, Numeric::Wide(n)) => Outcome::Wide(!n),
        (Arith::Neg | Arith::Inc | Arith::Dec, Numeric::Wide(n)) => {
            let (made, big): (_, fn(BigInt) -> BigInt) = match op {
                Arith::Neg => (n.checked_neg(), |n| -n),
                Arith::Inc => (n.checked_add(1), |n| n + 1),
                _ => (n.checked_sub(1), |n| n - 1),
            };
            made.map_or_else(|| Outcome::Big(big(BigInt::from(*n))), Outcome::Wide)
        }
        (Arith::Neg, Numeric::Big(n)) => Outcome::Big(-*n),
        (Arith::BitNot, Numeric::Big(n)) => Outcome::Big(!*n),
        (Arith::Inc, Numeric::Big(n)) => Outcome::Big(*n + 1),
        (Arith::Dec, Numeric::Big(n)) => Outcome::Big(*n - 1),
        _ => unreachable!("a binary operator in unary"),
    })
}

/// `a op b` on two small ones, 47 bits each: sums and bitwise results fit; products may
/// not. `None` for what `wide` or `binary` does, or refuses.
fn small(op: Arith, a: i64, b: i64) -> Option<i64> {
    match op {
        Arith::Add => Some(a + b),
        Arith::Sub => Some(a - b),
        Arith::Mul => a.checked_mul(b),
        Arith::Div if b != 0 => Some(a / b),
        Arith::Rem if b != 0 => Some(a % b),
        Arith::BitAnd => Some(a & b),
        Arith::BitOr => Some(a | b),
        Arith::BitXor => Some(a ^ b),
        Arith::Shr if (0..64).contains(&b) => Some(a >> b),
        _ => None,
    }
}

/// `op a` on a small one. `None` for `+a`, which is refused, and the binary ones.
fn small_unary(op: Arith, a: i64) -> Option<i64> {
    match op {
        Arith::Neg => Some(-a),
        Arith::BitNot => Some(!a),
        Arith::Inc => Some(a + 1),
        Arith::Dec => Some(a - 1),
        Arith::ToNumeric => Some(a),
        _ => None,
    }
}

/// `a op b` where the result fits as well, else `None`.
fn wide(op: Arith, a: i128, b: i128) -> Option<i128> {
    match op {
        Arith::Add => a.checked_add(b),
        Arith::Sub => a.checked_sub(b),
        Arith::Mul => match (i64::try_from(a), i64::try_from(b)) {
            (Ok(_), Ok(_)) => Some(a * b),
            _ => a.checked_mul(b),
        },
        // `None` for a zero divisor too.
        Arith::Div => a.checked_div(b),
        Arith::Rem => a.checked_rem(b),
        Arith::Pow => a.checked_pow(u32::try_from(b).ok()?),
        Arith::BitAnd => Some(a & b),
        Arith::BitOr => Some(a | b),
        Arith::BitXor => Some(a ^ b),
        Arith::Shl if (0..127).contains(&b) => Some(a << b).filter(|n| n >> b == a),
        Arith::Shr if b >= 0 => Some(a >> b.min(127)),
        _ => None,
    }
}

fn binary(op: Arith, x: &Numeric<'_>, y: &Numeric<'_>) -> Result<Outcome, RunError> {
    if let (Numeric::Wide(a), Numeric::Wide(b)) = (x, y)
        && let Some(n) = wide(op, *a, *b)
    {
        return Ok(Outcome::Wide(n));
    }
    let too_big = || RunError::Fault(Fault::BigIntTooBig);
    // Without a BigInt made of an operand that fits, which would only be read once.
    match (op, x, y) {
        (Arith::Mul, &Numeric::Wide(a), &Numeric::Wide(b)) => return Ok(Outcome::Big(product(a, b))),
        (Arith::Shl | Arith::Shr, _, &Numeric::Wide(count)) => {
            let a = x.big();
            let left = (op == Arith::Shl) != (count < 0);
            // One past a `u64` is as good as the largest: both are past every BigInt.
            let count = u64::try_from(count.unsigned_abs()).unwrap_or(u64::MAX);
            return Ok(Outcome::Big(if a.is_zero() {
                BigInt::zero()
            } else if left {
                if count > MAX_BITS.saturating_sub(a.bits()) {
                    return Err(too_big());
                }
                a.as_ref() << count
            } else if count <= a.bits() {
                a.as_ref() >> count
            } else {
                BigInt::from(if a.is_negative() { -1 } else { 0 })
            }));
        }
        _ => {}
    }
    let (a, b) = (x.big(), y.big());
    let (a, b) = (a.as_ref(), b.as_ref());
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
                return Ok(Outcome::Wide(if odd { -1 } else { 1 }));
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
        // A count past an `i128`: more bits than any BigInt has.
        Arith::Shl | Arith::Shr => {
            let left = (op == Arith::Shl) != b.is_negative();
            if left {
                if !a.is_zero() {
                    return Err(too_big());
                }
                BigInt::zero()
            } else {
                BigInt::from(if a.is_negative() { -1 } else { 0 })
            }
        }
        Arith::UShr => return Err(RunError::Fault(Fault::BigIntUnsignedShift)),
        _ => unreachable!("a unary operator in binary"),
    }))
}

/// `a * b`, which no `i128` holds: multiplied on the stack, so that the result is the one
/// thing allocated, at its size.
fn product(a: i128, b: i128) -> BigInt {
    let halves = |n: u128| [n as u64, (n >> 64) as u64];
    let (x, y) = (halves(a.unsigned_abs()), halves(b.unsigned_abs()));
    let mut limbs = [0u64; 4];
    for (i, &x) in x.iter().enumerate() {
        let mut carry = 0;
        for (j, &y) in y.iter().enumerate() {
            let t = u128::from(x) * u128::from(y) + u128::from(limbs[i + j]) + carry;
            limbs[i + j] = t as u64;
            carry = t >> 64;
        }
        limbs[i + 2] = carry as u64;
    }
    let mut words = [0u32; 8];
    for (pair, limb) in words.chunks_exact_mut(2).zip(limbs) {
        pair.copy_from_slice(&[limb as u32, (limb >> 32) as u32]);
    }
    let len = words.iter().rposition(|&word| word != 0).map_or(0, |i| i + 1);
    let sign = if (a < 0) == (b < 0) { Sign::Plus } else { Sign::Minus };
    BigInt::from_slice(sign, &words[..len])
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

/// 2^127: a number at least this large is past every `Wide` BigInt.
const WIDE_END: f64 = (1u128 << 127) as f64;

/// How `b` compares with `n`; `None` for NaN.
fn compare_wide_number(b: i128, n: f64) -> Option<Ordering> {
    if n.abs() >= WIDE_END {
        return Some(if n > 0.0 { Ordering::Less } else { Ordering::Greater });
    }
    let whole = n.trunc();
    match b.cmp(&(whole as i128)) {
        // Equal to the integer part: the fraction decides. NaN's does not.
        Ordering::Equal => 0.0.partial_cmp(&(n - whole)),
        _ if n.is_nan() => None,
        order => Some(order),
    }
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
