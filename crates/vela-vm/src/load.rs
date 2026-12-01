//! Lowers verified IR into flat bytecode.
//!
//! Every IR register and every local slot gets a dense index in the function's frame:
//! `[locals][entry params][other registers][move temp]`. Block arguments become
//! sequentialized moves on the edge, so the interpreter never sees block parameters.
//! Locals that no closure captures stay in the frame; only captured locals use cells.

use std::collections::HashMap;
use vela_ir::{Block, Function, Module, Op, Reg, Target, Terminator, Type};

use crate::RunError;
use crate::value::{HEAP_BIT, Str};

/// One bytecode instruction. Operands are frame-relative slot indices. Variable-length
/// operand lists (call arguments, captures, guarded values) live in `Program::operands`
/// as `[len, items...]`, referenced by their start index.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Insn {
    Undef { dst: u32 },
    Null { dst: u32 },
    Bool { dst: u32, value: bool },
    Num { dst: u32, value: f64 },
    Str { dst: u32, value: Str },
    Fn { dst: u32, func: u32 },
    Move { dst: u32, src: u32 },
    Add { dst: u32, a: u32, b: u32 },
    AddNum { dst: u32, a: u32, b: u32 },
    AddStr { dst: u32, a: u32, b: u32 },
    Sub { dst: u32, a: u32, b: u32 },
    Mul { dst: u32, a: u32, b: u32 },
    Div { dst: u32, a: u32, b: u32 },
    Less { dst: u32, a: u32, b: u32 },
    Neg { dst: u32, src: u32 },
    Truthy { dst: u32, src: u32 },
    /// Declares an uncaptured local: resets it to the TDZ marker.
    Clear { slot: u32 },
    InitLocal { slot: u32, src: u32 },
    SetLocal { slot: u32, src: u32 },
    GetLocal { dst: u32, slot: u32 },
    /// Declares a captured local: a fresh cell for this binding instance.
    NewCell { slot: u32 },
    InitCell { slot: u32, src: u32 },
    SetCell { slot: u32, src: u32 },
    GetCell { dst: u32, slot: u32 },
    Closure { dst: u32, func: u32, caps: u32 },
    Call { dst: u32, func: u32, args: u32 },
    CallValue { dst: u32, callee: u32, args: u32 },
    HostCall { dst: u32, import: u32, args: u32 },
    Jump { target: u32 },
    Branch { cond: u32, on_true: u32, on_false: u32 },
    Guard { ty: Type, vals: u32, on_match: u32, on_other: u32 },
    Return { src: u32 },
}

const _: () = assert!(std::mem::size_of::<Insn>() == 16);

pub(crate) struct FuncInfo {
    pub entry: u32,
    pub locals: u32,
    pub captures: u32,
    pub params: u32,
    /// Total frame slots, including the move temp.
    pub frame: u32,
}

pub(crate) struct Lowered {
    pub code: Vec<Insn>,
    pub operands: Vec<u32>,
    pub funcs: Vec<FuncInfo>,
    pub names: HashMap<String, u32>,
    pub pool: Vec<u16>,
    pub imports: Vec<(String, String)>,
}

pub(crate) fn lower(module: &Module) -> Result<Lowered, RunError> {
    let names: HashMap<String, u32> = module
        .functions
        .iter()
        .enumerate()
        .map(|(i, f)| (f.name.clone(), i as u32))
        .collect();
    let mut out = Lowered {
        code: Vec::new(),
        operands: Vec::new(),
        funcs: Vec::with_capacity(module.functions.len()),
        names,
        pool: Vec::new(),
        imports: Vec::new(),
    };
    let mut import_ids = HashMap::new();
    for function in &module.functions {
        let info = FunctionLowering::new(function, &mut out, &mut import_ids).run()?;
        out.funcs.push(info);
    }
    if out.pool.len() >= HEAP_BIT as usize {
        return Err(RunError::InvalidOperation("string constant pool too large"));
    }
    Ok(out)
}

#[derive(Clone, Copy)]
enum Field {
    Jump,
    True,
    False,
}

struct FunctionLowering<'a> {
    function: &'a Function,
    out: &'a mut Lowered,
    import_ids: &'a mut HashMap<(String, String), u32>,
    slots: HashMap<Reg, u32>,
    temp: u32,
    captured: Vec<bool>,
    used: std::collections::HashSet<Reg>,
    block_index: HashMap<vela_ir::BlockId, usize>,
    block_pc: Vec<u32>,
    fixups: Vec<(usize, Field, usize)>,
}

impl<'a> FunctionLowering<'a> {
    fn new(
        function: &'a Function,
        out: &'a mut Lowered,
        import_ids: &'a mut HashMap<(String, String), u32>,
    ) -> Self {
        // Escape analysis: a local needs a cell only if a closure can observe it.
        let mut captured = vec![false; function.locals as usize];
        for flag in captured.iter_mut().take(function.captures as usize) {
            *flag = true;
        }
        let mut used = std::collections::HashSet::new();
        for block in &function.blocks {
            for instruction in &block.instructions {
                if let Op::Closure { captures, .. } = &instruction.op {
                    for &slot in captures {
                        captured[slot as usize] = true;
                    }
                }
                used.extend(operands(&instruction.op));
            }
            match &block.terminator {
                Terminator::Return(reg) => {
                    used.insert(*reg);
                }
                Terminator::Jump(target) => used.extend(&target.args),
                Terminator::Branch {
                    condition,
                    on_true,
                    on_false,
                } => {
                    used.insert(*condition);
                    used.extend(&on_true.args);
                    used.extend(&on_false.args);
                }
                Terminator::Guard {
                    values,
                    on_match,
                    on_other,
                    ..
                } => {
                    used.extend(values);
                    used.extend(&on_match.args);
                    used.extend(&on_other.args);
                }
            }
        }

        // Dense slots: entry params first, so callers can copy arguments to a fixed range.
        let mut slots = HashMap::new();
        let mut next = function.locals;
        let mut assign = |reg: Reg| {
            slots.entry(reg).or_insert_with(|| {
                next += 1;
                next - 1
            });
        };
        for &(reg, _) in &function.blocks[0].params {
            assign(reg);
        }
        for block in &function.blocks {
            for &(reg, _) in &block.params {
                assign(reg);
            }
            for instruction in &block.instructions {
                assign(instruction.dst);
            }
        }
        let temp = next;
        let block_index = function
            .blocks
            .iter()
            .enumerate()
            .map(|(i, b)| (b.id, i))
            .collect();
        Self {
            function,
            out,
            import_ids,
            slots,
            temp,
            captured,
            used,
            block_index,
            block_pc: vec![0; function.blocks.len()],
            fixups: Vec::new(),
        }
    }

    fn run(mut self) -> Result<FuncInfo, RunError> {
        let entry = self.out.code.len() as u32;
        for (index, block) in self.function.blocks.iter().enumerate() {
            self.block_pc[index] = self.out.code.len() as u32;
            self.block(index, block)?;
        }
        for &(pc, field, block) in &self.fixups {
            let target = self.block_pc[block];
            patch(&mut self.out.code[pc], field, target);
        }
        Ok(FuncInfo {
            entry,
            locals: self.function.locals,
            captures: self.function.captures,
            params: self.function.blocks[0].params.len() as u32,
            frame: self.temp + 1,
        })
    }

    fn slot(&self, reg: Reg) -> u32 {
        self.slots[&reg]
    }

    fn emit(&mut self, insn: Insn) -> usize {
        self.out.code.push(insn);
        self.out.code.len() - 1
    }

    fn list(&mut self, items: impl IntoIterator<Item = u32>) -> u32 {
        let start = self.out.operands.len();
        self.out.operands.push(0);
        self.out.operands.extend(items);
        self.out.operands[start] = (self.out.operands.len() - start - 1) as u32;
        start as u32
    }

    fn func(&self, name: &str) -> Result<u32, RunError> {
        self.out
            .names
            .get(name)
            .copied()
            .ok_or_else(|| RunError::UnknownFunction(name.into()))
    }

    fn block(&mut self, index: usize, block: &Block) -> Result<(), RunError> {
        for instruction in &block.instructions {
            let dst = self.slot(instruction.dst);
            let used = self.used.contains(&instruction.dst);
            let r = |reg: &Reg| self.slots[reg];
            let insn = match &instruction.op {
                Op::ConstNumber(value) => Insn::Num { dst, value: *value },
                Op::ConstString(units) => {
                    let start = self.out.pool.len() as u32;
                    self.out.pool.extend_from_slice(units);
                    Insn::Str {
                        dst,
                        value: Str {
                            start,
                            len: units.len() as u32,
                        },
                    }
                }
                Op::Undefined => Insn::Undef { dst },
                Op::Null => Insn::Null { dst },
                Op::ConstBoolean(value) => Insn::Bool { dst, value: *value },
                Op::ToValue(src) => Insn::Move { dst, src: r(src) },
                Op::JsAdd(a, b) => Insn::Add { dst, a: r(a), b: r(b) },
                Op::NumberAdd(a, b) => Insn::AddNum { dst, a: r(a), b: r(b) },
                Op::StringAdd(a, b) => Insn::AddStr { dst, a: r(a), b: r(b) },
                Op::JsSub(a, b) => Insn::Sub { dst, a: r(a), b: r(b) },
                Op::JsMul(a, b) => Insn::Mul { dst, a: r(a), b: r(b) },
                Op::JsDiv(a, b) => Insn::Div { dst, a: r(a), b: r(b) },
                Op::JsLess(a, b) => Insn::Less { dst, a: r(a), b: r(b) },
                Op::Truthy(src) => Insn::Truthy { dst, src: r(src) },
                Op::JsNeg(src) => Insn::Neg { dst, src: r(src) },
                Op::LocalDeclare(slot) => {
                    let slot = *slot;
                    self.emit(if self.captured[slot as usize] {
                        Insn::NewCell { slot }
                    } else {
                        Insn::Clear { slot }
                    });
                    if used {
                        self.emit(Insn::Undef { dst });
                    }
                    continue;
                }
                Op::LocalInit(slot, src) | Op::LocalSet(slot, src) => {
                    let (slot, src) = (*slot, r(src));
                    let init = matches!(instruction.op, Op::LocalInit(..));
                    self.emit(match (self.captured[slot as usize], init) {
                        (true, true) => Insn::InitCell { slot, src },
                        (true, false) => Insn::SetCell { slot, src },
                        (false, true) => Insn::InitLocal { slot, src },
                        (false, false) => Insn::SetLocal { slot, src },
                    });
                    if used {
                        self.emit(Insn::Move { dst, src });
                    }
                    continue;
                }
                Op::LocalGet(slot) => {
                    let slot = *slot;
                    if self.captured[slot as usize] {
                        Insn::GetCell { dst, slot }
                    } else {
                        Insn::GetLocal { dst, slot }
                    }
                }
                Op::Closure { function, captures } => {
                    let func = self.func(function)?;
                    if captures.is_empty() {
                        Insn::Fn { dst, func }
                    } else {
                        let caps = self.list(captures.iter().copied());
                        Insn::Closure { dst, func, caps }
                    }
                }
                Op::Call { function, args } => {
                    let func = self.func(function)?;
                    let args = args.iter().map(r).collect::<Vec<_>>();
                    let args = self.list(args);
                    Insn::Call { dst, func, args }
                }
                Op::CallValue { callee, args } => {
                    let callee = r(callee);
                    let args = args.iter().map(r).collect::<Vec<_>>();
                    let args = self.list(args);
                    Insn::CallValue { dst, callee, args }
                }
                Op::HostCall {
                    module,
                    export,
                    args,
                } => {
                    let args = args.iter().map(r).collect::<Vec<_>>();
                    let args = self.list(args);
                    let key = (module.clone(), export.clone());
                    let next = self.out.imports.len() as u32;
                    let import = *self.import_ids.entry(key.clone()).or_insert_with(|| {
                        self.out.imports.push(key);
                        next
                    });
                    Insn::HostCall { dst, import, args }
                }
            };
            self.emit(insn);
        }

        match &block.terminator {
            Terminator::Return(reg) => {
                let src = self.slot(*reg);
                self.emit(Insn::Return { src });
            }
            Terminator::Jump(target) => {
                let dest = self.block_index[&target.block];
                let moved = self.moves(target);
                if moved || dest != index + 1 {
                    let pc = self.emit(Insn::Jump { target: 0 });
                    self.fixups.push((pc, Field::Jump, dest));
                }
            }
            Terminator::Branch {
                condition,
                on_true,
                on_false,
            } => {
                let cond = self.slot(*condition);
                let pc = self.emit(Insn::Branch {
                    cond,
                    on_true: 0,
                    on_false: 0,
                });
                self.edge(pc, Field::True, on_true);
                self.edge(pc, Field::False, on_false);
            }
            Terminator::Guard {
                ty,
                values,
                on_match,
                on_other,
            } => {
                let vals = values.iter().map(|reg| self.slot(*reg)).collect::<Vec<_>>();
                let vals = self.list(vals);
                let pc = self.emit(Insn::Guard {
                    ty: *ty,
                    vals,
                    on_match: 0,
                    on_other: 0,
                });
                self.edge(pc, Field::True, on_match);
                self.edge(pc, Field::False, on_other);
            }
        }
        Ok(())
    }

    /// Points a conditional edge at its block, or at a stub that performs the edge's moves.
    fn edge(&mut self, pc: usize, field: Field, target: &Target) {
        let dest = self.block_index[&target.block];
        let stub = self.out.code.len();
        if self.moves(target) {
            patch(&mut self.out.code[pc], field, stub as u32);
            let jump = self.emit(Insn::Jump { target: 0 });
            self.fixups.push((jump, Field::Jump, dest));
        } else {
            self.fixups.push((pc, field, dest));
        }
    }

    /// Emits the parallel move from edge arguments to block parameters. Returns whether
    /// any instruction was emitted.
    fn moves(&mut self, target: &Target) -> bool {
        let dest = &self.function.blocks[self.block_index[&target.block]];
        let mut pending: Vec<(u32, u32)> = target
            .args
            .iter()
            .zip(&dest.params)
            .map(|(arg, (param, _))| (self.slot(*param), self.slot(*arg)))
            .filter(|(dst, src)| dst != src)
            .collect();
        let emitted = !pending.is_empty();
        while !pending.is_empty() {
            // A move is safe when no other pending move still reads its destination.
            let ready = pending
                .iter()
                .position(|&(dst, _)| !pending.iter().any(|&(_, src)| src == dst));
            match ready {
                Some(i) => {
                    let (dst, src) = pending.swap_remove(i);
                    self.emit(Insn::Move { dst, src });
                }
                None => {
                    // Every destination is still needed: a cycle. Park one in the temp.
                    let (dst, _) = pending[0];
                    self.emit(Insn::Move {
                        dst: self.temp,
                        src: dst,
                    });
                    for (_, src) in pending.iter_mut() {
                        if *src == dst {
                            *src = self.temp;
                        }
                    }
                }
            }
        }
        emitted
    }
}

fn patch(insn: &mut Insn, field: Field, pc: u32) {
    match (insn, field) {
        (Insn::Jump { target }, Field::Jump) => *target = pc,
        (Insn::Branch { on_true, .. }, Field::True) | (Insn::Guard { on_match: on_true, .. }, Field::True) => {
            *on_true = pc
        }
        (Insn::Branch { on_false, .. }, Field::False)
        | (Insn::Guard { on_other: on_false, .. }, Field::False) => *on_false = pc,
        _ => unreachable!("fixup does not match instruction"),
    }
}

fn operands(op: &Op) -> Vec<Reg> {
    match op {
        Op::ToValue(a) | Op::Truthy(a) | Op::JsNeg(a) => vec![*a],
        Op::LocalInit(_, a) | Op::LocalSet(_, a) => vec![*a],
        Op::JsAdd(a, b)
        | Op::NumberAdd(a, b)
        | Op::StringAdd(a, b)
        | Op::JsSub(a, b)
        | Op::JsMul(a, b)
        | Op::JsDiv(a, b)
        | Op::JsLess(a, b) => vec![*a, *b],
        Op::CallValue { callee, args } => std::iter::once(*callee).chain(args.iter().copied()).collect(),
        Op::Call { args, .. } | Op::HostCall { args, .. } => args.clone(),
        Op::ConstNumber(_)
        | Op::ConstString(_)
        | Op::Undefined
        | Op::Null
        | Op::ConstBoolean(_)
        | Op::LocalDeclare(_)
        | Op::LocalGet(_)
        | Op::Closure { .. } => vec![],
    }
}
