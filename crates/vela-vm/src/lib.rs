//! Interpreter for verified Vela IR.
//!
//! [Program::new] verifies a module and lowers it to flat bytecode once. A [Vm] owns the
//! register stack, frame stack and execution heap; it reuses them across calls, so a
//! warmed-up VM runs numeric and closure code without allocating.

mod load;
mod value;

use std::collections::HashMap;
use std::fmt;
use vela_ir::{Module, Type, VerifyError, verify};

use load::{FuncInfo, Insn};
use value::{ClosureRec, Heap, Val, slice, to_number};

/// An owned JavaScript value crossing the embedding boundary.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    String(Box<[u16]>),
    /// An opaque function. Function values do not outlive the execution that made them.
    Function,
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Self::String(value.encode_utf16().collect())
    }
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Self::from(value.as_str())
    }
}

impl From<f64> for Value {
    fn from(value: f64) -> Self {
        Self::Number(value)
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}

impl Value {
    /// ToString for display.
    pub fn to_utf16(&self) -> Vec<u16> {
        let ascii = |s: &str| s.encode_utf16().collect();
        match self {
            Self::String(units) => units.to_vec(),
            Self::Number(n) => ascii(ryu_js::Buffer::new().format(*n)),
            Self::Function => ascii("[Function]"),
            Self::Undefined => ascii("undefined"),
            Self::Null => ascii("null"),
            Self::Boolean(b) => ascii(if *b { "true" } else { "false" }),
        }
    }
}

/// A borrowed view of a value, valid for the duration of a host call.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ValueRef<'a> {
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    String(&'a [u16]),
    Function,
}

/// Arguments passed to a host function. Borrowing avoids copying strings out of the VM.
#[derive(Clone, Copy)]
pub struct Args<'a> {
    vals: &'a [Val],
    pool: &'a [u16],
    heap: &'a [u16],
}

impl<'a> Args<'a> {
    pub fn len(&self) -> usize {
        self.vals.len()
    }

    pub fn is_empty(&self) -> bool {
        self.vals.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<ValueRef<'a>> {
        Some(match *self.vals.get(index)? {
            Val::Undefined | Val::Uninit | Val::Cell(_) => ValueRef::Undefined,
            Val::Null => ValueRef::Null,
            Val::Bool(b) => ValueRef::Boolean(b),
            Val::Num(n) => ValueRef::Number(n),
            Val::Str(s) => ValueRef::String(slice(self.pool, self.heap, s)),
            Val::Fn(_) | Val::Closure(_) => ValueRef::Function,
        })
    }
}

pub trait Host {
    /// Resolves an import to a host-defined ID. Called once per import per execution.
    fn resolve(&self, module: &str, export: &str) -> Option<u32>;
    fn call(&self, id: u32, args: Args<'_>) -> Result<Value, String>;
}

#[derive(Debug)]
pub enum RunError {
    InvalidIr(Vec<VerifyError>),
    UnknownFunction(String),
    Host {
        module: String,
        export: String,
        message: String,
    },
    StepLimit,
    InvalidOperation(&'static str),
    CallLimit,
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidIr(errors) => {
                for (i, error) in errors.iter().enumerate() {
                    if i > 0 {
                        writeln!(f)?;
                    }
                    write!(f, "{error}")?;
                }
                Ok(())
            }
            Self::UnknownFunction(name) => write!(f, "unknown function {name}"),
            Self::Host {
                module,
                export,
                message,
            } => write!(f, "{module}.{export}: {message}"),
            Self::InvalidOperation(message) => f.write_str(message),
            Self::StepLimit => write!(f, "execution step limit exceeded"),
            Self::CallLimit => write!(f, "call depth limit exceeded"),
        }
    }
}

impl std::error::Error for RunError {}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Budget charged once per call and once per backward jump (loop iteration).
    pub steps: u64,
    /// Maximum number of active JS frames.
    pub call_depth: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            steps: 10_000_000,
            call_depth: 10_000,
        }
    }
}

/// A verified module lowered to bytecode. Immutable and reusable across executions.
pub struct Program {
    code: Box<[Insn]>,
    operands: Box<[u32]>,
    funcs: Box<[FuncInfo]>,
    names: HashMap<String, u32>,
    pool: Box<[u16]>,
    imports: Box<[(String, String)]>,
}

impl Program {
    pub fn new(module: Module) -> Result<Self, RunError> {
        verify(&module).map_err(RunError::InvalidIr)?;
        let lowered = load::lower(&module)?;
        Ok(Self {
            code: lowered.code.into(),
            operands: lowered.operands.into(),
            funcs: lowered.funcs.into(),
            names: lowered.names,
            pool: lowered.pool.into(),
            imports: lowered.imports.into(),
        })
    }

    /// Runs one call on a fresh VM. Embedders that call repeatedly should keep a [Vm].
    pub fn call(
        &self,
        name: &str,
        args: &[Value],
        host: &impl Host,
        limits: Limits,
    ) -> Result<Value, RunError> {
        Vm::new().call(self, name, args, host, limits)
    }
}

#[derive(Clone, Copy)]
struct Frame {
    ret_pc: u32,
    base: u32,
    top: u32,
    /// Caller-relative slot receiving the return value.
    dst: u32,
}

/// Reusable execution state.
#[derive(Default)]
pub struct Vm {
    regs: Vec<Val>,
    frames: Vec<Frame>,
    heap: Heap,
    links: Vec<Option<u32>>,
    host_args: Vec<Val>,
}

impl Vm {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn call(
        &mut self,
        program: &Program,
        name: &str,
        args: &[Value],
        host: &impl Host,
        limits: Limits,
    ) -> Result<Value, RunError> {
        let func = *program
            .names
            .get(name)
            .ok_or_else(|| RunError::UnknownFunction(name.into()))?;
        let info = &program.funcs[func as usize];
        if info.captures != 0 {
            return Err(RunError::InvalidOperation(
                "a closure body cannot be called directly",
            ));
        }
        self.heap.clear();
        self.frames.clear();
        self.links.clear();
        self.links.extend(
            program
                .imports
                .iter()
                .map(|(module, export)| host.resolve(module, export)),
        );
        let frame = info.frame as usize;
        if self.regs.len() < frame {
            self.regs.resize(frame, Val::Undefined);
        }
        self.regs[..info.locals as usize].fill(Val::Uninit);
        for i in 0..info.params as usize {
            let value = match args.get(i) {
                Some(value) => self.import(value)?,
                None => Val::Undefined,
            };
            self.regs[info.locals as usize + i] = value;
        }
        let result = self.run(program, func, host, limits)?;
        Ok(self.export(program, result))
    }

    fn import(&mut self, value: &Value) -> Result<Val, RunError> {
        Ok(match value {
            Value::Undefined => Val::Undefined,
            Value::Null => Val::Null,
            Value::Boolean(b) => Val::Bool(*b),
            Value::Number(n) => Val::Num(*n),
            Value::String(units) => self.heap.alloc_str(units)?,
            Value::Function => {
                return Err(RunError::InvalidOperation(
                    "function values cannot cross executions",
                ));
            }
        })
    }

    fn export(&self, program: &Program, value: Val) -> Value {
        match value {
            Val::Undefined | Val::Uninit | Val::Cell(_) => Value::Undefined,
            Val::Null => Value::Null,
            Val::Bool(b) => Value::Boolean(b),
            Val::Num(n) => Value::Number(n),
            Val::Str(s) => Value::String(slice(&program.pool, &self.heap.strings, s).into()),
            Val::Fn(_) | Val::Closure(_) => Value::Function,
        }
    }

    /// Pushes a frame for `callee`. Arguments are read from the caller's frame at `base`.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn enter(
        &mut self,
        program: &Program,
        callee: u32,
        captures: Option<ClosureRec>,
        args: u32,
        base: usize,
        top: usize,
        ret_pc: usize,
        dst: u32,
        limits: &Limits,
    ) -> Result<(usize, usize, usize), RunError> {
        if self.frames.len() >= limits.call_depth {
            return Err(RunError::CallLimit);
        }
        let info = &program.funcs[callee as usize];
        let new_base = top;
        let new_top = new_base + info.frame as usize;
        if self.regs.len() < new_top {
            let grown = new_top.max(self.regs.len() * 2);
            self.regs.resize(grown, Val::Undefined);
        }
        let locals = info.locals as usize;
        self.regs[new_base..new_base + locals].fill(Val::Uninit);
        if let Some(rec) = captures {
            let caps = rec.caps_start as usize..(rec.caps_start + rec.caps_len) as usize;
            for (i, &cell) in self.heap.captured[caps].iter().enumerate() {
                self.regs[new_base + i] = Val::Cell(cell);
            }
        }
        let argc = program.operands[args as usize] as usize;
        let argv = &program.operands[args as usize + 1..args as usize + 1 + argc];
        let params = new_base + locals;
        for i in 0..info.params as usize {
            self.regs[params + i] = match argv.get(i) {
                Some(&slot) => self.regs[base + slot as usize],
                None => Val::Undefined,
            };
        }
        self.frames.push(Frame {
            ret_pc: ret_pc as u32,
            base: base as u32,
            top: top as u32,
            dst,
        });
        Ok((new_base, new_top, info.entry as usize))
    }

    fn run(
        &mut self,
        program: &Program,
        func: u32,
        host: &impl Host,
        limits: Limits,
    ) -> Result<Val, RunError> {
        let code = &program.code[..];
        let ops = &program.operands[..];
        let pool = &program.pool[..];
        let mut steps = limits.steps;
        let mut pc = program.funcs[func as usize].entry as usize;
        let mut base = 0usize;
        let mut top = program.funcs[func as usize].frame as usize;

        macro_rules! r {
            ($slot:expr) => {
                self.regs[base + $slot as usize]
            };
        }
        macro_rules! tick {
            () => {
                steps = steps.checked_sub(1).ok_or(RunError::StepLimit)?
            };
        }
        macro_rules! num {
            ($v:expr) => {
                match $v {
                    Val::Num(n) => n,
                    v => to_number(pool, &self.heap.strings, v)?,
                }
            };
        }
        macro_rules! arith {
            ($dst:expr, $a:expr, $b:expr, $op:tt) => {{
                let value = match (r!($a), r!($b)) {
                    (Val::Num(a), Val::Num(b)) => a $op b,
                    (a, b) => num!(a) $op num!(b),
                };
                r!($dst) = Val::Num(value);
            }};
        }
        macro_rules! jump {
            ($target:expr) => {{
                let target = $target as usize;
                if target < pc {
                    tick!();
                }
                pc = target;
            }};
        }

        loop {
            let insn = code[pc];
            pc += 1;
            match insn {
                Insn::Undef { dst } => r!(dst) = Val::Undefined,
                Insn::Null { dst } => r!(dst) = Val::Null,
                Insn::Bool { dst, value } => r!(dst) = Val::Bool(value),
                Insn::Num { dst, value } => r!(dst) = Val::Num(value),
                Insn::Str { dst, value } => r!(dst) = Val::Str(value),
                Insn::Fn { dst, func } => r!(dst) = Val::Fn(func),
                Insn::Move { dst, src } => r!(dst) = r!(src),
                Insn::Add { dst, a, b } => {
                    r!(dst) = match (r!(a), r!(b)) {
                        (Val::Num(a), Val::Num(b)) => Val::Num(a + b),
                        (a @ Val::Str(_), b) | (a, b @ Val::Str(_)) => {
                            self.heap.concat(pool, a, b)?
                        }
                        (a, b) => Val::Num(num!(a) + num!(b)),
                    }
                }
                Insn::AddNum { dst, a, b } => {
                    let (Val::Num(a), Val::Num(b)) = (r!(a), r!(b)) else {
                        unreachable!("verified number operands")
                    };
                    r!(dst) = Val::Num(a + b);
                }
                Insn::AddStr { dst, a, b } => {
                    r!(dst) = self.heap.concat(pool, r!(a), r!(b))?;
                }
                Insn::Sub { dst, a, b } => arith!(dst, a, b, -),
                Insn::Mul { dst, a, b } => arith!(dst, a, b, *),
                Insn::Div { dst, a, b } => arith!(dst, a, b, /),
                Insn::Less { dst, a, b } => {
                    let less = match (r!(a), r!(b)) {
                        (Val::Num(a), Val::Num(b)) => a < b,
                        (Val::Str(a), Val::Str(b)) => {
                            let heap = &self.heap.strings;
                            slice(pool, heap, a) < slice(pool, heap, b)
                        }
                        (a, b) => num!(a) < num!(b),
                    };
                    r!(dst) = Val::Bool(less);
                }
                Insn::Neg { dst, src } => r!(dst) = Val::Num(-num!(r!(src))),
                Insn::Truthy { dst, src } => r!(dst) = Val::Bool(r!(src).truthy()),
                Insn::Clear { slot } => r!(slot) = Val::Uninit,
                Insn::InitLocal { slot, src } => {
                    if !matches!(r!(slot), Val::Uninit) {
                        return Err(RunError::InvalidOperation(
                            "invalid initialization or assignment to a local",
                        ));
                    }
                    r!(slot) = r!(src);
                }
                Insn::SetLocal { slot, src } => {
                    if matches!(r!(slot), Val::Uninit) {
                        return Err(RunError::InvalidOperation(
                            "invalid initialization or assignment to a local",
                        ));
                    }
                    r!(slot) = r!(src);
                }
                Insn::GetLocal { dst, slot } => {
                    let value = r!(slot);
                    if matches!(value, Val::Uninit) {
                        return Err(RunError::InvalidOperation(
                            "local variable read before initialization",
                        ));
                    }
                    r!(dst) = value;
                }
                Insn::NewCell { slot } => {
                    let cell = self.heap.cells.len() as u32;
                    self.heap.cells.push(Val::Uninit);
                    r!(slot) = Val::Cell(cell);
                }
                Insn::InitCell { slot, src } | Insn::SetCell { slot, src } => {
                    let Val::Cell(cell) = r!(slot) else {
                        return Err(RunError::InvalidOperation(
                            "local slot used before declaration",
                        ));
                    };
                    let entry = &mut self.heap.cells[cell as usize];
                    if matches!(insn, Insn::InitCell { .. }) != matches!(entry, Val::Uninit) {
                        return Err(RunError::InvalidOperation(
                            "invalid initialization or assignment to a local",
                        ));
                    }
                    *entry = self.regs[base + src as usize];
                }
                Insn::GetCell { dst, slot } => {
                    let Val::Cell(cell) = r!(slot) else {
                        return Err(RunError::InvalidOperation(
                            "local slot used before declaration",
                        ));
                    };
                    let value = self.heap.cells[cell as usize];
                    if matches!(value, Val::Uninit) {
                        return Err(RunError::InvalidOperation(
                            "local variable read before initialization",
                        ));
                    }
                    r!(dst) = value;
                }
                Insn::Closure { dst, func, caps } => {
                    let len = ops[caps as usize];
                    let caps_start = self.heap.captured.len() as u32;
                    for &slot in &ops[caps as usize + 1..caps as usize + 1 + len as usize] {
                        let Val::Cell(cell) = r!(slot) else {
                            return Err(RunError::InvalidOperation(
                                "local slot used before declaration",
                            ));
                        };
                        self.heap.captured.push(cell);
                    }
                    let index = self.heap.closures.len() as u32;
                    self.heap.closures.push(ClosureRec {
                        func,
                        caps_start,
                        caps_len: len,
                    });
                    r!(dst) = Val::Closure(index);
                }
                Insn::Call { dst, func, args } => {
                    tick!();
                    (base, top, pc) =
                        self.enter(program, func, None, args, base, top, pc, dst, &limits)?;
                }
                Insn::CallValue { dst, callee, args } => {
                    tick!();
                    let (func, captures) = match r!(callee) {
                        Val::Fn(func) => (func, None),
                        Val::Closure(index) => {
                            let rec = self.heap.closures[index as usize];
                            (rec.func, Some(rec))
                        }
                        _ => return Err(RunError::InvalidOperation("value is not a function")),
                    };
                    (base, top, pc) =
                        self.enter(program, func, captures, args, base, top, pc, dst, &limits)?;
                }
                Insn::HostCall { dst, import, args } => {
                    let argc = ops[args as usize] as usize;
                    self.host_args.clear();
                    for &slot in &ops[args as usize + 1..args as usize + 1 + argc] {
                        self.host_args.push(self.regs[base + slot as usize]);
                    }
                    let host_error = |message: String| {
                        let (module, export) = &program.imports[import as usize];
                        RunError::Host {
                            module: module.clone(),
                            export: export.clone(),
                            message,
                        }
                    };
                    let Some(id) = self.links[import as usize] else {
                        return Err(host_error("unknown host export".into()));
                    };
                    let args = Args {
                        vals: &self.host_args,
                        pool,
                        heap: &self.heap.strings,
                    };
                    let result = host.call(id, args).map_err(host_error)?;
                    r!(dst) = self.import(&result)?;
                }
                Insn::Jump { target } => jump!(target),
                Insn::Branch {
                    cond,
                    on_true,
                    on_false,
                } => jump!(if r!(cond).truthy() { on_true } else { on_false }),
                Insn::Guard {
                    ty,
                    vals,
                    on_match,
                    on_other,
                } => {
                    let len = ops[vals as usize] as usize;
                    let matched = ops[vals as usize + 1..vals as usize + 1 + len]
                        .iter()
                        .all(|&slot| {
                            matches!(
                                (self.regs[base + slot as usize], ty),
                                (_, Type::Value)
                                    | (Val::Num(_), Type::Number)
                                    | (Val::Str(_), Type::String)
                                    | (Val::Bool(_), Type::Boolean)
                            )
                        });
                    jump!(if matched { on_match } else { on_other });
                }
                Insn::Return { src } => {
                    let value = r!(src);
                    match self.frames.pop() {
                        None => return Ok(value),
                        Some(frame) => {
                            pc = frame.ret_pc as usize;
                            base = frame.base as usize;
                            top = frame.top as usize;
                            r!(frame.dst) = value;
                        }
                    }
                }
            }
        }
    }
}
