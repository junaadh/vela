//! What a program reads of the library's modules by the objects that hold their exports.
//!
//! Such an object has a getter for each export. Code that has it from the module's variable and
//! reads a property by name runs that one getter. Code that does anything else with it can run
//! all of them.

use super::of_library;
use crate::{Function, Module, Op, Reg, Terminator};
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};

/// The global slots that hold the objects.
#[derive(Debug, Default)]
pub(super) struct Exports {
    slots: HashSet<u32>,
}

/// What a function does with the object in slot `of`: reads `name`, or anything when that is
/// `None`.
pub(super) struct Use<'a> {
    pub of: u32,
    pub name: Option<&'a [u16]>,
}

impl Exports {
    /// What the front end ends with `sealNamespace` in a library module's start.
    pub(super) fn of(module: &Module) -> Self {
        let mut slots = HashSet::default();
        let starts = module.functions.iter().filter(|function| of_library(&function.name) && function.name.ends_with(":@init"));
        for block in starts.flat_map(|function| &function.blocks) {
            let mut gets = HashMap::default();
            for instruction in &block.instructions {
                match &instruction.op {
                    Op::GlobalGet(slot) => {
                        gets.insert(instruction.dst, *slot);
                    }
                    Op::Native { name, args } if name == "sealNamespace" => slots.extend(args.first().and_then(|object| gets.get(object))),
                    _ => {}
                }
            }
        }
        Exports { slots }
    }

    /// The getters `function` defines on them, which run only for a [Use]: the registers of their
    /// closures, with the slot of the object and the name.
    pub(super) fn getters<'a>(&self, function: &'a Function) -> HashMap<Reg, (u32, &'a [u16])> {
        let mut getters = HashMap::default();
        if !function.name.ends_with(":@init") {
            return getters;
        }
        for block in &function.blocks {
            let mut gets: HashMap<Reg, u32> = HashMap::default();
            let mut strings: HashMap<Reg, &[u16]> = HashMap::default();
            for instruction in &block.instructions {
                match &instruction.op {
                    Op::GlobalGet(slot) if self.slots.contains(slot) => {
                        gets.insert(instruction.dst, *slot);
                    }
                    Op::ConstString(text) => {
                        strings.insert(instruction.dst, text);
                    }
                    Op::Native { name, args } if name == "defineAccessor" => {
                        if let [object, key, getter, ..] = args.as_slice()
                            && let (Some(&of), Some(&name)) = (gets.get(object), strings.get(key))
                        {
                            getters.insert(*getter, (of, name));
                        }
                    }
                    _ => {}
                }
            }
        }
        getters
    }

    /// What `function` does with the objects.
    pub(super) fn uses<'a>(&self, function: &'a Function) -> Vec<Use<'a>> {
        let mut uses = Vec::new();
        for block in &function.blocks {
            let mut held: HashMap<Reg, u32> = HashMap::default();
            for instruction in &block.instructions {
                match &instruction.op {
                    Op::GlobalGet(slot) => {
                        if self.slots.contains(slot) {
                            held.insert(instruction.dst, *slot);
                        }
                    }
                    _ if held.is_empty() => {}
                    Op::GetProp(object, name) => uses.extend(held.get(object).map(|&of| Use { of, name: Some(name) })),
                    Op::Native { name, args } if matches!(name.as_str(), "defineAccessor" | "sealNamespace") => {
                        uses.extend(args.iter().skip(1).filter_map(|arg| held.get(arg)).map(|&of| Use { of, name: None }));
                    }
                    op => operands(op, |reg| uses.extend(held.get(&reg).map(|&of| Use { of, name: None }))),
                }
            }
            if !held.is_empty() {
                passed(&block.terminator, |reg| uses.extend(held.get(&reg).map(|&of| Use { of, name: None })));
            }
        }
        uses
    }
}

/// Each register `terminator` takes.
fn passed(terminator: &Terminator, mut each: impl FnMut(Reg)) {
    match terminator {
        Terminator::Return(value) | Terminator::Throw(value) => each(*value),
        Terminator::Branch { condition, .. } => each(*condition),
        Terminator::Guard { values, .. } => values.iter().copied().for_each(&mut each),
        Terminator::Switch { value, .. } => each(*value),
        Terminator::Jump(_) => {}
    }
    for target in terminator.targets() {
        target.args.iter().copied().for_each(&mut each);
    }
}

/// Each register `op` takes. There is no wildcard, so that a new op is not forgotten.
fn operands(op: &Op, mut each: impl FnMut(Reg)) {
    let mut all = |regs: &[Reg]| regs.iter().copied().for_each(&mut each);
    match op {
        Op::ConstNumber(_)
        | Op::ConstBigInt(_)
        | Op::ConstString(_)
        | Op::Undefined
        | Op::Null
        | Op::ConstBoolean(_)
        | Op::TryEnter(..)
        | Op::TryExit(_)
        | Op::LocalDeclare(_)
        | Op::LocalGet(_)
        | Op::GlobalGet(_)
        | Op::TypedGet(..)
        | Op::Closure { .. }
        | Op::NewObject
        | Op::This
        | Op::Callee
        | Op::ResumeMode
        | Op::ArmSuper
        | Op::Stack => {}
        Op::ToValue(a)
        | Op::NumberNeg(a)
        | Op::Truthy(a)
        | Op::Primitive(a)
        | Op::PlainPart(a)
        | Op::JsNeg(a)
        | Op::Not(a)
        | Op::TypeOf(a)
        | Op::JsBitNot(a)
        | Op::JsUnary(_, a)
        | Op::LocalInit(_, a)
        | Op::LocalSet(_, a)
        | Op::GlobalInit(_, a)
        | Op::GlobalSet(_, a)
        | Op::TypedSet(_, a)
        | Op::GetProp(a, _)
        | Op::NewPrototype(a)
        | Op::WithHas(a, _)
        | Op::IterLen(a)
        | Op::Suspend(a)
        | Op::Yield(a)
        | Op::NewObjectProto(a)
        | Op::MakeClass(a) => all(&[*a]),
        Op::JsAdd(a, b)
        | Op::NumberAdd(a, b)
        | Op::NumberSub(a, b)
        | Op::NumberMul(a, b)
        | Op::NumberDiv(a, b)
        | Op::NumberLess(a, b)
        | Op::StringAdd(a, b)
        | Op::JsSub(a, b)
        | Op::JsMul(a, b)
        | Op::JsDiv(a, b)
        | Op::JsLess(a, b)
        | Op::JsGreater(a, b)
        | Op::JsLessEq(a, b)
        | Op::JsGreaterEq(a, b)
        | Op::NumberLessEq(a, b)
        | Op::JsRem(a, b)
        | Op::NumberRem(a, b)
        | Op::StrictEq(a, b)
        | Op::LooseEq(a, b)
        | Op::JsNumeric(_, a, b)
        | Op::SetProp(a, _, b)
        | Op::DefineProp(a, _, b)
        | Op::GetIndex(a, b)
        | Op::HasProp(a, b)
        | Op::NewInstance(a, b)
        | Op::ConstructResult(a, b)
        | Op::InstanceOf(a, b)
        | Op::ArrayPush(a, b)
        | Op::ArrayExtend(a, b) => all(&[*a, *b]),
        Op::SetIndex(a, b, c) | Op::Resume(a, b, c) => all(&[*a, *b, *c]),
        Op::CallForward { callee, this, given } => all(&[*callee, *this, *given]),
        Op::CopyProps { target, src, .. } => all(&[*target, *src]),
        Op::CallMethodSpread { object, args, .. } => all(&[*object, *args]),
        Op::CallSpread { callee, this, args, lead } => {
            all(&[*callee, *this, *args]);
            all(lead);
        }
        Op::CallThis { callee, this, args } => {
            all(&[*callee, *this]);
            all(args);
        }
        Op::CallValue { callee, args } | Op::FreeGet { callee, args, .. } | Op::FreeSet { callee, args, .. } => {
            all(&[*callee]);
            all(args);
        }
        Op::CallMethod { object, args, .. } => {
            all(&[*object]);
            all(args);
        }
        Op::Call { args, .. } | Op::HostCall { args, .. } | Op::NewArray(args) | Op::Intrinsics(args) | Op::Native { args, .. } | Op::AsyncStep { args, .. } => all(args),
    }
}
