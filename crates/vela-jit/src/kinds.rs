//! What each variable of a region holds, so that its code keeps a number as a number and not as a
//! value to be looked at each time.
//!
//! A variable (see [Webs]) has one kind in all of a region. A number is the same value in both its
//! forms, so one that is sometimes an `i32` and sometimes not is held as a float. What there is at
//! the start is what there was when the loop was found hot, and the code checks it on its way in;
//! what follows from it is worked out here. `i32` arithmetic is taken to stay in range, and what
//! comes from the heap to be what is there now: the code leaves where it is not, and is made again
//! without that when it leaves too often.

use crate::webs::Webs;
use std::collections::{BTreeMap, BTreeSet};
use vela_vm::ElementKind;
use vela_vm::tier::{Arith, Bitwise, Kind, Like, Op, Operand, Region, Seen};

pub(crate) struct Kinds {
    kinds: BTreeMap<u16, Kind>,
    /// Sums of `i32`s that only bitwise operators read, by way of each other: they are exact in
    /// 64 bits, and all that is read of them is the low 32.
    wide: BTreeSet<u16>,
    /// [Seen::typed].
    typed: Vec<Option<ElementKind>>,
}

fn join(a: Option<Kind>, b: Option<Kind>) -> Option<Kind> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.or(b)),
        (kind, None) | (None, kind) => kind,
    }
}

/// What an element of `kind` that is a number is held as: one of 32 bits without a sign may be
/// more than an `i32` has.
fn of_element(kind: ElementKind) -> Kind {
    match kind {
        ElementKind::Uint32 | ElementKind::Float32 | ElementKind::Float64 => Kind::Float,
        _ => Kind::Int,
    }
}

impl Kinds {
    /// Nothing is known.
    pub(crate) fn none() -> Self {
        Self { kinds: BTreeMap::new(), wide: BTreeSet::new(), typed: Vec::new() }
    }

    pub(crate) fn of(webs: &Webs, seen: Option<&Seen>) -> Self {
        let region = &webs.region;
        let written: BTreeSet<u16> = region.steps.iter().filter_map(|step| step.op.dst()).collect();
        let mut known: BTreeMap<u16, Kind> = BTreeMap::new();
        for &slot in &webs.given {
            match seen {
                Some(seen) => drop(known.insert(slot, seen.slots[usize::from(slot)])),
                // One it only reads can be anything. What it writes says what the others are.
                None if !written.contains(&slot) => drop(known.insert(slot, Kind::Other)),
                None => {}
            }
        }
        let typed = seen.map_or_else(Vec::new, |seen| seen.typed.clone());
        let mut kinds = Self { kinds: known, wide: BTreeSet::new(), typed };
        kinds.settle(region, seen);
        // What only depends on itself, as a counter does.
        for slot in written {
            if !kinds.kinds.contains_key(&slot) {
                kinds.kinds.insert(slot, Kind::Int);
                kinds.settle(region, seen);
            }
        }
        kinds.wide = kinds.sums(webs);
        kinds
    }

    pub(crate) fn get(&self, slot: u16) -> Kind {
        self.kinds.get(&slot).copied().unwrap_or(Kind::Other)
    }

    /// The kind of the typed array that step `at` is about.
    pub(crate) fn typed(&self, at: usize) -> Option<ElementKind> {
        self.typed.get(at).copied().flatten()
    }

    pub(crate) fn is_wide(&self, slot: u16) -> bool {
        self.wide.contains(&slot)
    }

    /// Adds what the steps write until nothing changes: kinds only grow, so that ends.
    fn settle(&mut self, region: &Region, seen: Option<&Seen>) {
        loop {
            let mut changed = false;
            for (at, step) in region.steps.iter().enumerate() {
                let Some(dst) = step.op.dst() else { continue };
                let old = self.kinds.get(&dst).copied();
                let new = join(old, self.result(&step.op, at, seen));
                if new != old {
                    self.kinds.extend(new.map(|kind| (dst, kind)));
                    changed = true;
                }
            }
            if !changed {
                return;
            }
        }
    }

    /// What step `at` writes, when that is known already.
    fn result(&self, op: &Op, at: usize, seen: Option<&Seen>) -> Option<Kind> {
        let careful = seen.is_some_and(|seen| seen.again);
        let slot = |slot: u16| self.kinds.get(&slot).copied();
        let operand = |operand| match operand {
            Operand::Slot(at) => slot(at),
            Operand::Int(_) => Some(Kind::Int),
        };
        let int = if careful { Kind::Float } else { Kind::Int };
        match *op {
            Op::Const { bits, .. } => Some(Kind::of(bits)),
            Op::Move { src, .. } | Op::Read { src, .. } | Op::Write { src, .. } => slot(src),
            // A typed array's are of its kind; that it is one, the code sees to.
            Op::Element { .. } if self.typed(at).is_some() => Some(of_element(self.typed(at)?)),
            Op::Free { .. } => Some(Kind::Other),
            Op::Math { like, a, b, .. } => match like {
                Like::Get(kind) => Some(of_element(kind)),
                Like::Set(_) | Like::IsArray | Like::Pop => Some(Kind::Other),
                Like::Imul | Like::Clz32 | Like::CharCodeAt | Like::CodePointAt => Some(Kind::Int),
                Like::Floor | Like::Ceil | Like::Trunc | Like::Min | Like::Max => match (slot(a), slot(b)) {
                    (Some(Kind::Int), Some(Kind::Int)) => Some(Kind::Int),
                    (None, _) | (_, None) => None,
                    _ => Some(Kind::Float),
                },
                Like::Sqrt | Like::Abs | Like::Fround | Like::Push | Like::Round | Like::Sign | Like::Math(_) => Some(Kind::Float),
            },
            Op::Load { .. } | Op::Element { .. } | Op::Property { .. } => {
                Some(seen.filter(|_| !careful).and_then(|seen| seen.found[at]).unwrap_or(Kind::Other))
            }
            Op::ArrayLength { .. } | Op::UnitAt { .. } => Some(Kind::Int),
            Op::Arith { op: Arith::Div | Arith::Pow, .. } | Op::Negate { .. } => Some(Kind::Float),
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
            Op::Store { .. }
            | Op::SetElement { .. }
            | Op::SetProperty { .. }
            | Op::Within { .. }
            | Op::Jump { .. }
            | Op::JumpOrder { .. }
            | Op::JumpTruthy { .. }
            | Op::JumpNumber { .. }
            | Op::JumpIs { .. } => None,
            Op::JumpTest { .. }
            | Op::Switch { .. }
            | Op::This { .. }
            | Op::Callee { .. }
            | Op::Call { .. }
            | Op::Return { .. }
            | Op::ReturnIs { .. }
            | Op::Make { .. }
            | Op::Given { .. }
            | Op::Length { .. }
            | Op::New { .. }
            | Op::Constructed { .. }
            | Op::SuperProperty { .. }
            | Op::PlainArray { .. }
            | Op::Ask { .. }
            | Op::DefineProperty { .. }
            | Op::SwitchText { .. }
            | Op::TryEnter { .. }
            | Op::TryExit { .. }
            | Op::Mode { .. }
            | Op::Cross { .. }
            | Op::StepInto { .. }
            | Op::Yield { .. }
            | Op::Runtime { .. }
            | Op::Throw
            | Op::Leave => unreachable!("only whole functions have it"),
        }
    }

    /// See [Self::wide].
    fn sums(&self, webs: &Webs) -> BTreeSet<u16> {
        /// A sum of this many sums is still far below 2^53, up to where a float is exact too.
        const DEEPEST: u32 = 16;
        let steps = &webs.region.steps;
        let sum = |op: &Op| match *op {
            Op::Arith { op: Arith::Add | Arith::Step | Arith::Sub, dst, a, b } => Some((dst, [a, b])),
            _ => None,
        };
        // How many sums each is made of at most. One that is made of itself only gets deeper, until
        // it is out for good.
        let mut depths: BTreeMap<u16, u32> = BTreeMap::new();
        let mut out: BTreeSet<u16> = webs.given.clone();
        out.extend(steps.iter().filter(|step| sum(&step.op).is_none()).filter_map(|step| step.op.dst()));
        loop {
            let mut changed = false;
            for (dst, sides) in steps.iter().filter_map(|step| sum(&step.op)).filter(|(dst, _)| !out.contains(dst)).collect::<Vec<_>>() {
                let depth = |side| match side {
                    Operand::Int(_) => Some(0),
                    Operand::Slot(slot) => depths.get(&slot).copied().or((self.get(slot) == Kind::Int).then_some(0)),
                };
                let Some(depth) = depth(sides[0]).zip(depth(sides[1])).map(|(a, b)| 1 + a.max(b)) else { continue };
                if depth > DEEPEST {
                    depths.remove(&dst);
                    changed |= out.insert(dst);
                } else if depths.get(&dst).is_none_or(|&old| old < depth) {
                    depths.insert(dst, depth);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        // Those that nothing else reads, until no more go.
        let mut wide: BTreeSet<u16> = depths.into_keys().collect();
        loop {
            let mut gone = BTreeSet::new();
            for step in steps {
                let into = sum(&step.op);
                let fits = matches!(step.op, Op::Bitwise { .. }) || into.is_some_and(|(dst, _)| wide.contains(&dst));
                if !fits {
                    gone.extend(step.op.sources().filter(|slot| wide.contains(slot)));
                }
                // One of a sum that is held as a number is a number.
                if let Some((dst, sides)) = into
                    && wide.contains(&dst)
                    && sides.iter().any(|side| matches!(side, Operand::Slot(slot) if !wide.contains(slot) && self.get(*slot) != Kind::Int))
                {
                    gone.insert(dst);
                }
            }
            if gone.is_empty() {
                return wide;
            }
            wide.retain(|slot| !gone.contains(slot));
        }
    }
}
