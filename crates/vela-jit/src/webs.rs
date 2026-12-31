//! The variables of a region.
//!
//! The bytecode gives a slot to one value after another, of different kinds. What each value is
//! can only be said when they are told apart: a *web* is all the writes that some read may see
//! together. A slot whose value from before the loop is read is one web; those keep their number,
//! and the others get new ones.

use std::collections::{BTreeSet, HashMap};
use vela_vm::tier::{Op, Region};

pub(crate) struct Webs {
    /// The region, with webs for slots.
    pub region: Region,
    /// The slots whose value from before the loop it may read. The others it writes first.
    pub given: BTreeSet<u16>,
    /// The slot of each web from `first` on; those before are their own.
    homes: Vec<u16>,
    first: u16,
}

impl Webs {
    /// Those of code that keeps its values in the frame: the slots.
    pub(crate) fn none(region: &Region) -> Self {
        Self { region: region.clone(), given: BTreeSet::new(), homes: Vec::new(), first: u16::MAX }
    }

    /// `None` when there are more than numbers for them.
    pub(crate) fn of(region: &Region) -> Option<Self> {
        let labels: HashMap<i32, usize> = region.labels.iter().map(|&(place, at)| (place, at as usize)).collect();
        let given = given(region, &labels);
        let first = u16::try_from(region.slots).ok()?;
        let own = |slot: &u16| !given.contains(slot);

        // Which writes each step may see, a bit for each step.
        let words = region.steps.len().div_ceil(64);
        let mut of_slot: HashMap<u16, Vec<u64>> = HashMap::new();
        for (at, step) in region.steps.iter().enumerate() {
            if let Some(dst) = step.op.dst().filter(own) {
                of_slot.entry(dst).or_insert_with(|| vec![0; words])[at / 64] |= 1 << (at % 64);
            }
        }
        let mut seen = vec![vec![0u64; words]; region.steps.len()];
        let mut left: Vec<usize> = (0..region.steps.len()).rev().collect();
        while let Some(at) = left.pop() {
            let step = &region.steps[at];
            let mut after = seen[at].clone();
            if let Some(dst) = step.op.dst().filter(own) {
                after.iter_mut().zip(&of_slot[&dst]).for_each(|(after, writes)| *after &= !writes);
                after[at / 64] |= 1 << (at % 64);
            }
            let on = (!step.op.ends()).then_some(at + 1);
            for to in step.op.targets().filter_map(|to| labels.get(&to).copied()).chain(on) {
                let mut changed = false;
                for (old, new) in seen[to].iter_mut().zip(&after) {
                    changed |= *old | new != *old;
                    *old |= new;
                }
                if changed {
                    left.push(to);
                }
            }
        }

        // Writes that one read may see are of one web.
        let mut webs: Vec<usize> = (0..region.steps.len()).collect();
        let writes_of = |at: usize, slot: u16| {
            let writes = seen[at].iter().zip(&of_slot[&slot]).map(|(seen, writes)| seen & writes).enumerate();
            writes.flat_map(|(word, bits)| (0..64).filter(move |bit| bits >> bit & 1 == 1).map(move |bit| word * 64 + bit)).collect::<Vec<_>>()
        };
        for (at, step) in region.steps.iter().enumerate() {
            for slot in step.op.sources().filter(own) {
                let mut writes = writes_of(at, slot);
                // One that is set, not made: the same variable after.
                if matches!(step.op, Op::Write { dst, .. } if dst == slot) {
                    writes.push(at);
                }
                for pair in writes.windows(2) {
                    let (a, b) = (root(&webs, pair[0]), root(&webs, pair[1]));
                    webs[a.max(b)] = a.min(b);
                }
            }
        }

        let mut numbers: HashMap<usize, u16> = HashMap::new();
        let mut homes = Vec::new();
        for (at, step) in region.steps.iter().enumerate() {
            if let Some(dst) = step.op.dst().filter(own)
                && root(&webs, at) == at
            {
                numbers.insert(at, u16::try_from(usize::from(first) + homes.len()).ok()?);
                homes.push(dst);
            }
        }
        let mut renamed = region.clone();
        for (at, step) in renamed.steps.iter_mut().enumerate() {
            let number = |write: usize| numbers[&root(&webs, write)];
            let read = |slot: u16| match own(&slot) {
                // Code that is never reached may read what nothing wrote.
                true => writes_of(at, slot).first().map_or(slot, |&write| number(write)),
                false => slot,
            };
            step.op = step.op.renamed(read, |slot| if own(&slot) { number(at) } else { slot });
        }
        Some(Self { region: renamed, given, homes, first })
    }

    /// The frame's slot that web `web` is in.
    pub(crate) fn home(&self, web: u16) -> u16 {
        web.checked_sub(self.first).map_or(web, |at| self.homes[usize::from(at)])
    }
}

fn root(webs: &[usize], mut at: usize) -> usize {
    while webs[at] != at {
        at = webs[at];
    }
    at
}

/// The slots that some way from the start reads before it writes them.
fn given(region: &Region, labels: &HashMap<i32, usize>) -> BTreeSet<u16> {
    // What each step's way on reads, from the last step up, until that is all.
    let mut live: Vec<BTreeSet<u16>> = vec![BTreeSet::new(); region.steps.len() + 1];
    loop {
        let mut changed = false;
        for (at, step) in region.steps.iter().enumerate().rev() {
            let mut now: BTreeSet<u16> = step.op.targets().filter_map(|to| labels.get(&to)).flat_map(|&to| live[to].iter().copied()).collect();
            if !step.op.ends() {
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
