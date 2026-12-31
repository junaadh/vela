//! What each of a region's slots holds, so that its code keeps a number as a number and not as a
//! value to be looked at each time.
//!
//! A slot has one kind in all of a region. A number is the same value in both its forms, so one
//! that is sometimes an `i32` and sometimes not is held as a float. What the slots have at the
//! start is what they had when the loop was found hot, and the code checks it on its way in; what
//! follows from it is worked out here. `i32` arithmetic is taken to stay in range: the code
//! leaves where it does not, and is made again without that when it leaves too often.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use vela_vm::tier::{Arith, Bitwise, Kind, Op, Operand, Region, Seen};

pub(crate) struct Kinds {
    kinds: BTreeMap<u16, Kind>,
    /// The slots whose value from before the loop it may read. The others it writes first.
    pub given: BTreeSet<u16>,
}

fn join(a: Option<Kind>, b: Option<Kind>) -> Option<Kind> {
    Some(match (a, b) {
        (None, kind) | (kind, None) => return kind,
        (Some(a), Some(b)) if a == b => a,
        (Some(Kind::Int | Kind::Float), Some(Kind::Int | Kind::Float)) => Kind::Float,
        _ => Kind::Other,
    })
}

impl Kinds {
    pub(crate) fn of(region: &Region, seen: Option<&Seen>) -> Self {
        let given = given(region);
        let written: BTreeSet<u16> = region.steps.iter().filter_map(|step| step.op.dst()).collect();
        let mut known: BTreeMap<u16, Kind> = BTreeMap::new();
        for &slot in &given {
            match seen {
                Some(seen) => drop(known.insert(slot, seen.slots[usize::from(slot)])),
                // One it only reads can be anything. What it writes says what the others are.
                None if !written.contains(&slot) => drop(known.insert(slot, Kind::Other)),
                None => {}
            }
        }
        let careful = seen.is_some_and(|seen| seen.again);
        settle(region, &mut known, careful);
        // What only depends on itself, as a counter does.
        let left: Vec<u16> = written.iter().copied().filter(|slot| !known.contains_key(slot)).collect();
        for slot in left {
            known.entry(slot).or_insert(Kind::Int);
            settle(region, &mut known, careful);
        }
        Self { kinds: known, given }
    }

    pub(crate) fn get(&self, slot: u16) -> Kind {
        self.kinds.get(&slot).copied().unwrap_or(Kind::Other)
    }
}

/// Adds what the steps write until nothing changes: kinds only grow, so that ends.
fn settle(region: &Region, known: &mut BTreeMap<u16, Kind>, careful: bool) {
    loop {
        let mut changed = false;
        for step in &region.steps {
            let Some(dst) = step.op.dst() else { continue };
            let old = known.get(&dst).copied();
            let new = join(old, result(&step.op, known, careful));
            if new != old {
                known.extend(new.map(|kind| (dst, kind)));
                changed = true;
            }
        }
        if !changed {
            return;
        }
    }
}

/// What a step writes, when that is known already.
fn result(op: &Op, known: &BTreeMap<u16, Kind>, careful: bool) -> Option<Kind> {
    let slot = |slot: u16| known.get(&slot).copied();
    let operand = |operand| match operand {
        Operand::Slot(at) => slot(at),
        Operand::Int(_) => Some(Kind::Int),
    };
    let int = if careful { Kind::Float } else { Kind::Int };
    match *op {
        Op::Const { bits, .. } => Some(Kind::of(bits)),
        Op::Move { src, .. } | Op::Read { src, .. } | Op::Write { src, .. } => slot(src),
        Op::Load { .. } => Some(Kind::Other),
        Op::Arith { op: Arith::Div, .. } | Op::Negate { .. } => Some(Kind::Float),
        Op::Arith { op: Arith::Rem, .. } => Some(Kind::Int),
        Op::Arith { a, b, .. } => match (operand(a), operand(b)) {
            (Some(Kind::Float), _) | (_, Some(Kind::Float)) => Some(Kind::Float),
            (Some(Kind::Int), Some(Kind::Int)) => Some(int),
            (None, _) | (_, None) => None,
            _ => Some(Kind::Other),
        },
        // An unsigned one can be more than an `i32` has.
        Op::Bitwise { op: Bitwise::UShr, .. } => Some(int),
        Op::Bitwise { .. } => Some(Kind::Int),
        Op::Number { src, .. } => match slot(src) {
            Some(Kind::Int | Kind::Float) | None => slot(src),
            _ => Some(Kind::Float),
        },
        Op::Order { .. } | Op::Truthy { .. } => Some(Kind::Bool),
        Op::Store { .. } | Op::Jump { .. } | Op::JumpOrder { .. } | Op::JumpTruthy { .. } | Op::JumpNumber { .. } => None,
    }
}

/// The slots that some way from the start reads before it writes them.
fn given(region: &Region) -> BTreeSet<u16> {
    let labels: HashMap<i32, usize> = region.labels.iter().map(|&(place, at)| (place, at as usize)).collect();
    // What each step's way on reads, from the last step up, until that is all.
    let mut live: Vec<BTreeSet<u16>> = vec![BTreeSet::new(); region.steps.len() + 1];
    loop {
        let mut changed = false;
        for (at, step) in region.steps.iter().enumerate().rev() {
            let mut now: BTreeSet<u16> = step.op.targets().filter_map(|to| labels.get(&to)).flat_map(|&to| live[to].iter().copied()).collect();
            if step.op.targets().next().is_none() {
                now.extend(&live[at + 1]);
            }
            if let Some(dst) = step.op.dst() {
                now.remove(&dst);
            }
            now.extend(step.op.sources());
            if now != live[at] {
                live[at] = now;
                changed = true;
            }
        }
        if !changed {
            return std::mem::take(&mut live[labels[&0]]);
        }
    }
}
