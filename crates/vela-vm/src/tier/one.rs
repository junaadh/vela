//! One instruction by itself, for a program that runs without the dispatch loop: what compiled code
//! leaves at is done here, and the code goes on after it.
//!
//! A call enters the function and is done: its frame is the next one to run. What an instruction
//! needs of JavaScript (a getter, `valueOf`) is called in the same way, and the instruction runs
//! again once that returned ([Vm::runs_again]).

use super::only::{Did, Place};
use super::*;
use crate::heap::ClassCall;
use crate::heap::direct::Direct;
use crate::{Call, Exit, Fault, Host, Limits, Made, RunError};
use std::sync::atomic::{AtomicBool, Ordering};

static EVERYWHERE: AtomicBool = AtomicBool::new(false);

/// Has the code of functions made from now on be enterable after every instruction that it may
/// leave at, which makes it bigger. All of a process's are of one kind: code made ahead of time is
/// found only by a program that asks for the same.
pub fn enter_everywhere(on: bool) {
    EVERYWHERE.store(on, Ordering::Relaxed);
}

pub fn everywhere() -> bool {
    EVERYWHERE.load(Ordering::Relaxed)
}

/// Whether the code of `op` may leave at its instruction and something goes on after that: not when
/// it only leaves for what throws. Calls are not among these, as code is entered after all of them.
fn comes_back(op: &Op) -> bool {
    match *op {
        Op::Const { .. }
        | Op::Move { .. }
        | Op::Read { .. }
        | Op::Write { .. }
        | Op::Load { .. }
        | Op::Store { .. }
        | Op::Truthy { .. }
        | Op::Jump { .. }
        | Op::JumpTruthy { .. }
        | Op::JumpNumber { .. }
        | Op::JumpIs { .. }
        | Op::JumpTest { .. }
        | Op::Switch { .. }
        | Op::SwitchText { .. }
        | Op::This { .. }
        | Op::Callee { .. }
        | Op::Mode { .. }
        | Op::Given { .. }
        | Op::Call { .. }
        | Op::New { .. }
        | Op::Constructed { .. }
        | Op::TryEnter { .. }
        | Op::TryExit { .. }
        | Op::Yield { .. }
        | Op::Return { .. }
        | Op::ReturnIs { .. }
        | Op::Throw => false,
        // `===` is answered for all values.
        Op::Order { orders, .. } | Op::JumpOrder { orders, .. } => orders & orders::STRICT == 0,
        Op::Element { .. }
        | Op::SetElement { .. }
        | Op::Within { .. }
        | Op::Math { .. }
        | Op::ArrayLength { .. }
        | Op::Property { .. }
        | Op::SetProperty { .. }
        | Op::Arith { .. }
        | Op::Bitwise { .. }
        | Op::Negate { .. }
        | Op::Number { .. }
        | Op::UnitAt { .. }
        | Op::Length { .. }
        | Op::Free { .. }
        | Op::Make { .. }
        | Op::SuperProperty { .. }
        | Op::Ask { .. }
        | Op::DefineProperty { .. }
        | Op::PlainArray { .. }
        | Op::Cross { .. }
        | Op::StepInto { .. }
        | Op::Runtime { .. }
        | Op::Leave => true,
    }
}

/// Whether the operands of the instruction at `pc` are numbers in every run.
fn of_numbers(program: &Program, pc: usize) -> bool {
    matches!(
        program.insn(pc),
        Some(
            Insn::AddNum { .. }
                | Insn::SubNum { .. }
                | Insn::MulNum { .. }
                | Insn::DivNum { .. }
                | Insn::RemNum { .. }
                | Insn::NegNum { .. }
                | Insn::LessNum { .. }
                | Insn::LessEqNum { .. }
                | Insn::JumpIfNotLessNum { .. }
                | Insn::JumpIfOrder { .. }
        )
    )
}

/// Where a run goes on after an instruction that the `steps` of the one at `pc` leave at, when
/// [Vm::one_instruction] did it. Without an entry there the next is done by itself too.
pub(super) fn after_left_alone(program: &Program, pc: usize, start: usize, steps: &[Step]) -> BTreeSet<usize> {
    let mut all = BTreeSet::new();
    if of_numbers(program, pc) {
        return all;
    }
    for step in steps.iter().filter(|step| comes_back(&step.op)) {
        let at = start.wrapping_add_signed(step.leave as isize);
        // A part that leaves at another instruction has that do the rest.
        if at != pc {
            all.insert(at);
        }
        match program.insn(at) {
            // By itself it does nothing: those after it make the step.
            Some(Insn::StepNext { .. }) => all.extend([at + 1]),
            // The call after it is done by itself as well: code takes no call of a constructor there.
            Some(Insn::NewObjectProto { fused: true, .. }) => all.extend([at + 2, at + 3]),
            _ => all.extend(functions::after_left(program, at).into_iter().flatten()),
        }
    }
    all
}

impl Vm {
    /// Does the instruction at `at` alone, whatever it is: `program.insn(at.pc)`, as its place may
    /// have an `Insn::Loop`. A call is done when the function's frame is there, and goes on at its
    /// first instruction. Also one that runs again with what it called JavaScript for
    /// ([Vm::runs_again]). Takes its own steps, and more when there are none.
    pub(crate) fn one_instruction(&mut self, program: &Program, host: &dyn Host, limits: &Limits, at: Place, steps: &mut u64) -> Did {
        self.fault_pc = at.pc;
        let did = match self.one_call(program, host, limits, at, steps) {
            Ok(Some(next)) => Ok(Did::At(next)),
            Ok(None) => self.one_of_all(program, host, limits, at, steps),
            Err(error) => Err(error),
        };
        match did {
            Ok(did) => did,
            // `Atomics.wait` still sleeps, and the host has something to do meanwhile.
            Err(RunError::Fault(Fault::StillWaits)) => match self.attend(program, host, *limits, at.top) {
                Ok(()) => Did::At(at),
                Err(error) => {
                    self.heap.stop_waiting();
                    Did::Fails(error)
                }
            },
            // No failures: it is to call an accessor, a trap or a conversion, whose frame is next.
            Err(error @ RunError::Fault(Fault::AccessorCall | Fault::SpreadGetters)) => match self.catch(program, error, limits) {
                Ok((pc, base, top)) => Did::At(Place { pc, base, top }),
                Err(error) => Did::Ends(Err(error)),
            },
            Err(error) => Did::Fails(error),
        }
    }

    /// By the `match` loop, which stops after it.
    #[inline(never)]
    fn one_of_all(&mut self, program: &Program, host: &dyn Host, limits: &Limits, at: Place, steps: &mut u64) -> Result<Did, RunError> {
        Ok(match self.run_from::<_, false, false, true>(program, &host, *limits, at.pc, at.base, at.top, steps)? {
            Exit::Return(value) => Did::Ends(Ok(value)),
            Exit::Handback { pc, base, top } => Did::At(Place { pc, base, top }),
        })
    }

    /// A call, as the threaded handlers make it: a built-in has its way in Rust, and one that
    /// called JavaScript for an argument goes on with that. The `match` loop enters the library's
    /// function instead. `None`, with nothing done, for what is no such call.
    fn one_call(&mut self, program: &Program, host: &dyn Host, limits: &Limits, at: Place, steps: &mut u64) -> Result<Option<Place>, RunError> {
        let Place { pc, base, top } = at;
        let Some(insn) = program.insn(pc) else { return Ok(None) };
        let operand = |at: u32| program.operands[at as usize];
        let call = match insn {
            Insn::CallValue { dst, args } => {
                let callee = self.regs[base + operand(args) as usize];
                let class = self.heap.constructor(callee);
                if class.is_some() {
                    match self.heap.class_call(callee) {
                        None => return Err(RunError::Fault(Fault::NeedsNew)),
                        Some(ClassCall::Construct) => return self.one_class_call(program, host, limits, at, steps, callee, args + 1, dst),
                        Some(ClassCall::Constructor) => {}
                    }
                }
                Call { callee: class.unwrap_or(callee), this: Val::UNDEFINED, args: args + 1, dst, left: false }
            }
            Insn::CallMethod { dst, args } => {
                let number = operand(args) as usize;
                let args = args + 1;
                let site = self.sites[number];
                let target = self.regs[base + site.obj as usize];
                if self.calls_by_name(number, target) {
                    let argc = self.pass_args(program, args, base, top);
                    if let Some(value) = self.heap.call_builtin(program.pool(), target, site.atom, &self.regs[top..top + argc])? {
                        return self.one_value(program, limits, at, dst, value);
                    }
                }
                let cached = if self.runs_again(base, pc) { None } else { self.heap.value_cached(target, site.ic) };
                let callee = match cached {
                    Some(callee) => callee,
                    None => self.method_callee(program.pool(), number, target, pc, base, top)?,
                };
                if self.heap.needs_new(callee) {
                    return Err(RunError::Fault(Fault::NeedsNew));
                }
                match self.heap.class_call(callee) {
                    Some(ClassCall::Construct) => return self.one_class_call(program, host, limits, at, steps, callee, args, dst),
                    Some(ClassCall::Constructor) => {
                        let callee = self.heap.constructor(callee).unwrap_or(callee);
                        Call { callee, this: Val::UNDEFINED, args, dst, left: false }
                    }
                    None => Call { callee, this: target, args, dst, left: false },
                }
            }
            Insn::CallThis { dst, args } => {
                let [callee, this] = [0, 1].map(|at| self.regs[base + operand(args + at) as usize]);
                if self.heap.construct_call || self.heap.constructor(callee).is_some() || self.heap.class_call(callee).is_some() {
                    return self.one_constructor_call(program, host, limits, at, steps, callee, this, args + 2, dst);
                }
                Call { callee, this, args: args + 2, dst, left: false }
            }
            Insn::GetFree { dst, args } => {
                let (number, realm) = (operand(args) as usize, self.current_realm);
                if let Some((_, ic)) = self.heap.free_ic(program.pool(), realm, self.sites[number].atom)
                    && let Some(value) = self.heap.free_cached(realm, ic)
                {
                    self.cache(number, ic);
                    return self.one_value(program, limits, at, dst, value);
                }
                Call { callee: self.regs[base + operand(args + 1) as usize], this: Val::UNDEFINED, args: args + 2, dst, left: false }
            }
            Insn::SetFree { dst, args } => {
                let (number, realm) = (operand(args) as usize, self.current_realm);
                let value = self.regs[base + operand(args + 2 + operand(args + 2)) as usize];
                if let Some(ic) = self.heap.set_free(program.pool(), realm, self.sites[number].atom, value) {
                    self.cache(number, ic);
                    return self.one_value(program, limits, at, dst, value);
                }
                Call { callee: self.regs[base + operand(args + 1) as usize], this: Val::UNDEFINED, args: args + 2, dst, left: false }
            }
            _ => return Ok(None),
        };
        self.spend_one(program, host, limits, top, steps)?;
        let argc = self.pass_args(program, call.args, base, top);
        let dst = call.dst;
        match self.make_call(program, host, *limits, call, argc, base, top, pc + 1)? {
            Made::Value(value) => self.one_value(program, limits, at, dst, value),
            Made::Entered { pc, base, top } => Ok(Some(Place { pc, base, top })),
        }
    }

    /// Takes a step for a call, and with new ones does what the host was asked for: a recursion
    /// with no loop in it takes them nowhere else.
    fn spend_one(&mut self, program: &Program, host: &dyn Host, limits: &Limits, top: usize, steps: &mut u64) -> Result<(), RunError> {
        match steps.checked_sub(1) {
            Some(left) => *steps = left,
            None => self.take_steps(host, program, limits, top, steps)?,
        }
        Ok(())
    }

    /// The instruction at `at` gave `value`.
    fn one_value(&mut self, program: &Program, limits: &Limits, at: Place, dst: u16, value: Val) -> Result<Option<Place>, RunError> {
        self.regs[at.base + dst as usize] = value;
        if self.heap.due() {
            self.collect_heap(program.pool(), at.top, limits.heap_bytes)?;
        }
        Ok(Some(Place { pc: at.pc + 1, ..at }))
    }

    /// Calls `class`, a built-in one that makes an object without `new`.
    #[allow(clippy::too_many_arguments)]
    fn one_class_call(&mut self, program: &Program, host: &dyn Host, limits: &Limits, at: Place, steps: &mut u64, class: Val, args: u32, dst: u16) -> Result<Option<Place>, RunError> {
        self.spend_one(program, host, limits, at.top, steps)?;
        let (base, top, pc) = self.enter_new(program, class, args, at.base, at.top, at.pc + 1, dst.into(), limits)?;
        Ok(Some(Place { pc, base, top }))
    }

    /// A `CallThis` of a class, or for `new` or `super()`, as its slow handler does it.
    #[allow(clippy::too_many_arguments)]
    fn one_constructor_call(&mut self, program: &Program, host: &dyn Host, limits: &Limits, at: Place, steps: &mut u64, callee: Val, this: Val, args: u32, dst: u16) -> Result<Option<Place>, RunError> {
        let Place { pc, base, top } = at;
        if self.heap.needs_new(callee) {
            return Err(RunError::Fault(Fault::NeedsNew));
        }
        let armed = self.heap.take_construct_receiver(this);
        // `super()`, not the `new` itself: that one's frame shows in traces.
        let inner = armed && self.heap.constructing.is_some_and(|(_, class)| class != callee);
        let callee = if inner { self.runs_for(program, callee) } else { callee };
        if inner && !self.heap.constructible(program.pool(), callee) {
            return Err(RunError::Fault(Fault::NotConstructor));
        }
        if !armed && self.heap.class_call(callee) == Some(ClassCall::Construct) {
            return self.one_class_call(program, host, limits, at, steps, callee, args, dst);
        }
        let callee = self.heap.constructor(callee).unwrap_or(callee);
        let (func, captures) = self.function(callee).ok_or(Fault::NotFunction)?;
        self.spend_one(program, host, limits, top, steps)?;
        let argc = self.pass_args(program, args, base, top);
        if let Some(entry) = self.heap.direct(func) {
            if armed
                && entry.direct == Direct::NewPromise
                && let Some((pc, base, top)) = self.promise_construct(program, this, argc, base, top, pc + 1, dst, limits)?
            {
                return Ok(Some(Place { pc, base, top }));
            }
            if self.heap.direct_construct(program.pool(), entry.direct, this, &self.regs[top..top + argc])? {
                return self.one_value(program, limits, at, dst, Val::UNDEFINED);
            }
            if !armed && let Some(leaf) = entry.leaf {
                let value = leaf(&mut self.heap, program.pool(), this, &self.regs[top..top + argc]);
                if value != Val::UNINIT {
                    return self.one_value(program, limits, at, dst, value);
                }
                if let Some(error) = self.heap.failed.take() {
                    return Err(error);
                }
            }
        }
        let (base, top, pc) = self.enter_passed(program, func, callee, captures, this, argc, base, top, pc + 1, dst.into(), limits, false)?;
        Ok(Some(Place { pc, base, top }))
    }
}
