//! The tables `Insn::Switch` looks its value up in.
//!
//! In `Program::operands`: `[strings, numbers, default]`, the first two how many slots each
//! kind has (a power of two, or none), then the slots of the strings and of the numbers.
//! A string's is `[hash, string constant, offset]`, a number's `[low bits, high bits,
//! offset]`. Offsets count from the instruction. At least half the slots are empty.

use crate::{
    Program,
    heap::Heap,
    load::EMPTY_CASE,
    value::{S, Units, V, Val, units},
};

/// Words before the slots, and in each.
pub(crate) const HEAD: usize = 3;
pub(crate) const SLOT: usize = 3;
/// The place of the default's offset, and of a slot's.
pub(crate) const DEFAULT: usize = 2;
pub(crate) const OFFSET: usize = 2;

/// From a string's length and its first and last eight units, less their high bytes: the
/// same for equal strings however they are stored.
#[inline]
pub(crate) fn hash_units(units: &Units<'_>) -> u32 {
    const ENDS: usize = 8;
    #[inline]
    fn ends(units: &[u8]) -> (u64, u64) {
        match (units.first_chunk(), units.last_chunk()) {
            (Some(first), Some(last)) => (u64::from_le_bytes(*first), u64::from_le_bytes(*last)),
            _ => (units.iter().fold(0, |all, &unit| all << 8 | u64::from(unit)), 0),
        }
    }
    let (len, (first, last)) = units.with(
        |units| (units.len(), ends(units)),
        |units| {
            let mut low = [0; 2 * ENDS];
            let len = units.len();
            if len <= low.len() {
                low.iter_mut().zip(units).for_each(|(low, &unit)| *low = unit as u8);
                return (len, ends(&low[..len]));
            }
            let both = units[..ENDS].iter().chain(&units[len - ENDS..]);
            low.iter_mut().zip(both).for_each(|(low, &unit)| *low = unit as u8);
            (len, ends(&low))
        },
    );
    let hash = (first ^ len as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ last.wrapping_mul(0xc2b2_ae3d_27d4_eb4f);
    (hash ^ (hash >> 32)) as u32
}

/// A number as `===` tells them apart: both zeros are one.
pub(crate) fn number_key(number: f64) -> (u32, u32) {
    let bits = (number + 0.0).to_bits();
    (bits as u32, (bits >> 32) as u32)
}

pub(crate) fn hash_number((low, high): (u32, u32)) -> u32 {
    let hash = (low ^ high).wrapping_mul(0x9e37_79b1);
    hash ^ (hash >> 15)
}

/// How far from the `Switch` with table `table` the case for `value` is.
#[inline(never)]
pub(crate) fn find(program: &Program, heap: &Heap, table: u32, value: Val) -> i32 {
    let table = &program.operands[table as usize..];
    let (strings, numbers) = (table[0] as usize, table[1] as usize);
    let default = table[DEFAULT] as i32;
    let found = match value.unpack() {
        V::Str(text) if strings > 0 => {
            let pool = program.pool();
            let text_units = units(pool, heap, text);
            let hash = hash_units(&text_units);
            if program.dyn_strs.is_empty() {
                probe(&table[HEAD..], strings, hash, |slot| {
                    slot[0] == hash
                        && (matches!(text, S::Const(id) if id == slot[1])
                            || text_units == Units::Two(pool.get(slot[1])))
                })
            } else {
                probe(&table[HEAD..], strings, hash, |slot| {
                    if slot[0] != hash {
                        return false;
                    }
                    let cand = program.dyn_strs[slot[1] as usize];
                    value == cand
                        || matches!(cand.unpack(), V::Str(other) if text_units == units(pool, heap, other))
                })
            }
        }
        V::Num(number) if numbers > 0 => {
            let key = number_key(number);
            probe(&table[HEAD + strings * SLOT..], numbers, hash_number(key), |slot| (slot[0], slot[1]) == key)
        }
        _ => None,
    };
    found.unwrap_or(default)
}

fn probe(slots: &[u32], count: usize, hash: u32, is: impl Fn(&[u32]) -> bool) -> Option<i32> {
    let mut at = hash as usize & (count - 1);
    loop {
        let slot = &slots[at * SLOT..][..SLOT];
        let offset = slot[OFFSET] as i32;
        if offset == EMPTY_CASE {
            return None;
        }
        if is(slot) {
            return Some(offset);
        }
        at = (at + 1) & (count - 1);
    }
}

/// The places, from the table's start, of the string slots in use.
pub(crate) fn string_slots(table: &[u32]) -> impl Iterator<Item = usize> {
    (0..table[0] as usize).map(|slot| HEAD + slot * SLOT).filter(|&at| table[at + OFFSET] as i32 != EMPTY_CASE)
}

/// As [`string_slots`], of the numbers.
pub(crate) fn number_slots(table: &[u32]) -> impl Iterator<Item = usize> {
    let first = HEAD + table[0] as usize * SLOT;
    (0..table[1] as usize).map(move |slot| first + slot * SLOT).filter(|&at| table[at + OFFSET] as i32 != EMPTY_CASE)
}
