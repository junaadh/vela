#![cfg_attr(
    feature = "threaded",
    feature(
        explicit_tail_calls,
        rust_preserve_none_cc,
        vec_push_within_capacity,
        fn_align,
        rustc_attrs
    )
)]
#![cfg_attr(feature = "threaded", allow(incomplete_features, internal_features))]

//! Interpreter for verified Vela IR.
//!
//! [Program::new] verifies a module and lowers it to flat bytecode once. A [Vm] owns the
//! register stack, frame stack and execution heap; it reuses them across calls, so a
//! warmed-up VM runs numeric and closure code without allocating.

mod dis;
mod load;
#[cfg(feature = "threaded")]
mod threaded;
mod value;

use std::collections::HashMap;
use std::fmt;
use vela_ir::{Module, Type, VerifyError, verify};

use load::{FuncInfo, Insn, target};
use value::{
    ClosureRec, Heap, Str, Val, less_eq, loose_eq, slice, strict_eq, to_number, type_index,
};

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
    /// A `throw` no `try` caught.
    Uncaught(Value),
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
            Self::Uncaught(value) => write!(
                f,
                "uncaught exception: {}",
                String::from_utf16_lossy(&value.to_utf16())
            ),
        }
    }
}

impl std::error::Error for RunError {}

/// A typed instruction found a value of another type. Verified front-end IR never does this;
/// hand-written IR can, by reading a local with `typed_get` that holds something else.
#[cold]
fn type_violation() -> RunError {
    RunError::InvalidOperation("typed operation on a value of another type")
}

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
    nums: Box<[f64]>,
    strs: Box<[Str]>,
    funcs: Box<[FuncInfo]>,
    names: HashMap<String, u32>,
    pool: Box<[u16]>,
    /// What `typeof` returns: `value::TYPE_NAMES`, in `pool`.
    type_names: [Str; 6],
    imports: Box<[(String, String)]>,
    /// Module globals: the first cells of the heap at every top-level call.
    globals: u32,
}

impl Program {
    pub fn new(module: Module) -> Result<Self, RunError> {
        verify(&module).map_err(RunError::InvalidIr)?;
        let lowered = load::lower(&module)?;
        Ok(Self {
            code: lowered.code.into(),
            operands: lowered.operands.into(),
            nums: lowered.nums.into(),
            strs: lowered.strs.into(),
            funcs: lowered.funcs.into(),
            names: lowered.names,
            pool: lowered.pool.into(),
            type_names: lowered.type_names,
            imports: lowered.imports.into(),
            globals: lowered.globals,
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

/// An active `try` region: where a `throw` resumes, and the frame it unwinds to.
#[derive(Clone, Copy)]
struct Catch {
    /// `frames.len()` when the region was entered; deeper frames are dropped.
    frames: u32,
    base: u32,
    top: u32,
    pc: u32,
    /// The frame slot that receives the thrown value.
    slot: u16,
}

/// Reusable execution state.
#[derive(Default)]
pub struct Vm {
    regs: Vec<Val>,
    frames: Vec<Frame>,
    /// Active `try` regions, innermost last, across all frames.
    handlers: Vec<Catch>,
    heap: Heap,
    links: Vec<Option<u32>>,
    host_args: Vec<Val>,
    counting: bool,
    stats: Stats,
}

/// `run_from` stopped
pub(crate) enum Exit {
    /// The outermost function returned
    Return(Val),
    /// Stopped before an instruction the threaded interpreter handles: continue there.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    Handback {
        pc: usize,
        base: usize,
        top: usize,
        steps: u64,
    },
}

/// Execution counters for one top-level call, collected when [Vm::set_counting] is on.
///
/// Counting runs a separately compiled copy of the interpreter loop, so a VM that is not
/// counting executes exactly the same code as a build without counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Bytecode instructions dispatched.
    pub instructions: u64,
    /// Number and string operations that skip type dispatch (`AddNum`, `JumpIfNotLessNum`, ...).
    pub typed_ops: u64,
    /// Operations that dispatch on their operands' types (`Add`, `Less`, `Truthy`, ...).
    pub generic_ops: u64,
    /// Type guards evaluated: parameter checks at entry and checked writes to typed locals.
    pub guards: u64,
    /// Guards that failed and moved execution into the generic copy of a function.
    pub guard_failures: u64,
    /// JS calls (direct and through function values).
    pub calls: u64,
    /// Calls into host functions.
    pub host_calls: u64,
}

impl Vm {
    pub fn new() -> Self {
        Self::default()
    }

    /// Turns execution counters on or off for later calls. See [Stats].
    pub fn set_counting(&mut self, on: bool) {
        self.counting = on;
    }

    /// Counters of the most recent call made while counting was on.
    pub fn stats(&self) -> Stats {
        self.stats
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
        self.heap.cells.resize(program.globals as usize, Val::Uninit);
        self.handlers.clear();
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
        let result = if self.counting {
            self.stats = Stats::default();
            self.run::<_, true>(program, func, host, limits)?
        } else {
            #[cfg(feature = "threaded")]
            {
                threaded::run_threaded(self, program, func, host, limits)?
            }

            #[cfg(not(feature = "threaded"))]
            {
                self.run::<_, false>(program, func, host, limits)?
            }
        };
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
    #[inline(always)]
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

    fn run<H: Host + ?Sized, const COUNT: bool>(
        &mut self,
        program: &Program,
        func: u32,
        host: &H,
        limits: Limits,
    ) -> Result<Val, RunError> {
        let info = &program.funcs[func as usize];
        match self.run_from::<_, COUNT, false>(
            program,
            host,
            limits,
            info.entry as usize,
            0,
            info.frame as usize,
            limits.steps,
        )? {
            Exit::Return(val) => Ok(val),
            Exit::Handback { .. } => unreachable!("HANDBACK is off"),
        }
    }

    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    fn run_from<H: Host + ?Sized, const COUNT: bool, const HANDBACK: bool>(
        &mut self,
        program: &Program,
        host: &H,
        limits: Limits,
        mut pc: usize,
        mut base: usize,
        mut top: usize,
        mut steps: u64,
    ) -> Result<Exit, RunError> {
        let code = &program.code[..];
        let ops = &program.operands[..];
        let pool = &program.pool[..];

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
        macro_rules! nums {
            ($a:expr, $b:expr) => {
                match (r!($a), r!($b)) {
                    (Val::Num(a), Val::Num(b)) => (a, b),
                    _ => return Err(type_violation()),
                }
            };
        }
        macro_rules! less {
            ($a:expr, $b:expr) => {
                match (r!($a), r!($b)) {
                    (Val::Num(a), Val::Num(b)) => a < b,
                    (Val::Str(a), Val::Str(b)) => {
                        let heap = &self.heap.strings;
                        slice(pool, heap, a) < slice(pool, heap, b)
                    }
                    (a, b) => num!(a) < num!(b),
                }
            };
        }
        macro_rules! count {
            ($field:ident) => {
                if COUNT {
                    self.stats.$field += 1;
                }
            };
        }
        macro_rules! jump {
            ($target:expr) => {{
                // A `usize` pc, not `as usize`: see the threaded `jump!`.
                let target: usize = $target;
                if target < pc {
                    tick!();
                }
                pc = target;
            }};
        }

        loop {
            #[cfg(feature = "threaded")]
            if HANDBACK && threaded::THREADED[code[pc].tag() as usize] {
                return Ok(Exit::Handback {
                    pc,
                    base,
                    top,
                    steps,
                });
            }

            let insn = code[pc];
            // Jump offsets count from the instruction itself.
            let here = pc;
            pc += 1;
            count!(instructions);
            match insn {
                Insn::Undef { dst } => r!(dst) = Val::Undefined,
                Insn::Null { dst } => r!(dst) = Val::Null,
                Insn::Bool { dst, value } => r!(dst) = Val::Bool(value),
                Insn::Num { dst, value } => r!(dst) = Val::Num(program.nums[value as usize]),
                Insn::Str { dst, value } => r!(dst) = Val::Str(program.strs[value as usize]),
                Insn::Fn { dst, func } => r!(dst) = Val::Fn(func),
                Insn::Move { dst, src } => r!(dst) = r!(src),
                Insn::Add { dst, a, b } => {
                    count!(generic_ops);
                    r!(dst) = match (r!(a), r!(b)) {
                        (Val::Num(a), Val::Num(b)) => Val::Num(a + b),
                        (a @ Val::Str(_), b) | (a, b @ Val::Str(_)) => {
                            self.heap.concat(pool, a, b)?
                        }
                        (a, b) => Val::Num(num!(a) + num!(b)),
                    }
                }
                Insn::AddNum { dst, a, b } => {
                    count!(typed_ops);
                    let (a, b) = nums!(a, b);
                    r!(dst) = Val::Num(a + b);
                }
                Insn::SubNum { dst, a, b } => {
                    count!(typed_ops);
                    let (a, b) = nums!(a, b);
                    r!(dst) = Val::Num(a - b);
                }
                Insn::MulNum { dst, a, b } => {
                    count!(typed_ops);
                    let (a, b) = nums!(a, b);
                    r!(dst) = Val::Num(a * b);
                }
                Insn::DivNum { dst, a, b } => {
                    count!(typed_ops);
                    let (a, b) = nums!(a, b);
                    r!(dst) = Val::Num(a / b);
                }
                Insn::LessNum { dst, a, b } => {
                    count!(typed_ops);
                    let (a, b) = nums!(a, b);
                    r!(dst) = Val::Bool(a < b);
                }
                Insn::NegNum { dst, src } => {
                    count!(typed_ops);
                    let Val::Num(n) = r!(src) else {
                        return Err(type_violation());
                    };
                    r!(dst) = Val::Num(-n);
                }
                Insn::AddStr { dst, a, b } => {
                    count!(typed_ops);
                    r!(dst) = self.heap.concat(pool, r!(a), r!(b))?;
                }
                Insn::Sub { dst, a, b } => {
                    count!(generic_ops);
                    arith!(dst, a, b, -)
                }
                Insn::Mul { dst, a, b } => {
                    count!(generic_ops);
                    arith!(dst, a, b, *)
                }
                Insn::Div { dst, a, b } => {
                    count!(generic_ops);
                    arith!(dst, a, b, /)
                }
                Insn::Less { dst, a, b } => {
                    count!(generic_ops);
                    r!(dst) = Val::Bool(less!(a, b));
                }
                Insn::Neg { dst, src } => {
                    count!(generic_ops);
                    r!(dst) = Val::Num(-num!(r!(src)));
                }
                Insn::Truthy { dst, src } => {
                    count!(generic_ops);
                    r!(dst) = Val::Bool(r!(src).truthy());
                }
                Insn::Not { dst, src } => {
                    count!(generic_ops);
                    r!(dst) = Val::Bool(!r!(src).truthy());
                }
                Insn::TypeOf { dst, src } => {
                    count!(generic_ops);
                    r!(dst) = Val::Str(program.type_names[type_index(r!(src))]);
                }
                Insn::LessEq { dst, a, b } => {
                    count!(generic_ops);
                    r!(dst) = Val::Bool(less_eq(pool, &self.heap.strings, r!(a), r!(b))?);
                }
                Insn::LessEqNum { dst, a, b } => {
                    count!(typed_ops);
                    let (a, b) = nums!(a, b);
                    r!(dst) = Val::Bool(a <= b);
                }
                Insn::Rem { dst, a, b } => {
                    count!(generic_ops);
                    arith!(dst, a, b, %)
                }
                Insn::RemNum { dst, a, b } => {
                    count!(typed_ops);
                    let (a, b) = nums!(a, b);
                    r!(dst) = Val::Num(a % b);
                }
                Insn::BitNot { dst, src } => {
                    count!(generic_ops);
                    r!(dst) = Val::Num(f64::from(!value::to_int32(num!(r!(src)))));
                }
                Insn::Pow { .. }
                | Insn::BitAnd { .. }
                | Insn::BitOr { .. }
                | Insn::BitXor { .. }
                | Insn::Shl { .. }
                | Insn::Shr { .. }
                | Insn::UShr { .. } => {
                    count!(generic_ops);
                    let (op, dst, a, b) = insn.numeric().expect("a numeric instruction");
                    let (a, b) = (num!(r!(a)), num!(r!(b)));
                    r!(dst) = Val::Num(value::numeric(op, a, b));
                }
                Insn::StrictEq { dst, a, b } => {
                    count!(generic_ops);
                    r!(dst) = Val::Bool(strict_eq(pool, &self.heap.strings, r!(a), r!(b)));
                }
                Insn::LooseEq { dst, a, b } => {
                    count!(generic_ops);
                    r!(dst) = Val::Bool(loose_eq(pool, &self.heap.strings, r!(a), r!(b))?);
                }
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
                Insn::InitGlobal { src, cell } | Insn::SetGlobal { src, cell } => {
                    let value = r!(src);
                    let Some(entry) = self.heap.cells.get_mut(cell as usize) else {
                        return Err(RunError::InvalidOperation("global out of range"));
                    };
                    if matches!(insn, Insn::InitGlobal { .. }) != matches!(entry, Val::Uninit) {
                        return Err(RunError::InvalidOperation(
                            "invalid initialization or assignment to a global",
                        ));
                    }
                    *entry = value;
                }
                Insn::GetGlobal { dst, cell } => {
                    let value = match self.heap.cells.get(cell as usize) {
                        Some(Val::Uninit) => {
                            return Err(RunError::InvalidOperation(
                                "global read before initialization",
                            ));
                        }
                        Some(value) => *value,
                        None => return Err(RunError::InvalidOperation("global out of range")),
                    };
                    r!(dst) = value;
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
                Insn::Closure { dst, caps } => {
                    // `[func, len, slots...]`
                    let func = ops[caps as usize];
                    let caps = caps + 1;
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
                Insn::Call { dst, args } => {
                    tick!();
                    count!(calls);
                    // `[func, len, slots...]`
                    let func = ops[args as usize];
                    (base, top, pc) = self.enter(
                        program, func, None, args + 1, base, top, pc, dst.into(), &limits,
                    )?;
                }
                Insn::CallValue { dst, args } => {
                    // `[callee, len, slots...]`
                    let callee = ops[args as usize];
                    let args = args + 1;
                    tick!();
                    count!(calls);
                    let (func, captures) = match r!(callee) {
                        Val::Fn(func) => (func, None),
                        Val::Closure(index) => {
                            let rec = self.heap.closures[index as usize];
                            (rec.func, Some(rec))
                        }
                        _ => return Err(RunError::InvalidOperation("value is not a function")),
                    };
                    (base, top, pc) = self.enter(
                        program, func, captures, args, base, top, pc, dst.into(), &limits,
                    )?;
                }
                Insn::HostCall { dst, args } => {
                    // `[import, len, slots...]`
                    let import = ops[args as usize];
                    let args = args + 1;
                    count!(host_calls);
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
                Insn::Jump { target } => jump!(target as usize),
                Insn::JumpIfNotLess { a, b, target: offset } => {
                    count!(generic_ops);
                    if !less!(a, b) {
                        jump!(target(here, offset.into()));
                    }
                }
                Insn::JumpIfNotLessNum { a, b, target: offset } => {
                    count!(typed_ops);
                    let (a, b) = nums!(a, b);
                    // Written as a partial comparison so NaN takes the jump.
                    if a.partial_cmp(&b) != Some(std::cmp::Ordering::Less) {
                        jump!(target(here, offset.into()));
                    }
                }
                Insn::Branch {
                    cond,
                    on_true,
                    on_false,
                } => jump!(target(
                    here,
                    if r!(cond).truthy() { on_true } else { on_false }.into()
                )),
                Insn::GuardOne {
                    ty,
                    val,
                    on_match,
                    on_other,
                } => {
                    let matched = matches!(
                        (r!(val), ty),
                        (_, Type::Value)
                            | (Val::Num(_), Type::Number)
                            | (Val::Str(_), Type::String)
                            | (Val::Bool(_), Type::Boolean)
                    );
                    count!(guards);
                    if !matched {
                        count!(guard_failures);
                    }
                    jump!(target(
                        here,
                        if matched { on_match } else { on_other }.into()
                    ));
                }
                Insn::TryEnter { slot, target } => self.handlers.push(Catch {
                    frames: self.frames.len() as u32,
                    base: base as u32,
                    top: top as u32,
                    pc: target,
                    slot,
                }),
                Insn::TryExit { count } => {
                    let keep = self.handlers.len().saturating_sub(usize::from(count));
                    self.handlers.truncate(keep);
                }
                Insn::Throw { src } => {
                    let value = r!(src);
                    let Some(handler) = self.handlers.pop() else {
                        return Err(RunError::Uncaught(self.export(program, value)));
                    };
                    // Unwind to the frame that entered the `try`.
                    self.frames.truncate(handler.frames as usize);
                    base = handler.base as usize;
                    top = handler.top as usize;
                    r!(handler.slot) = value;
                    pc = handler.pc as usize;
                }
                Insn::Return { src } => {
                    let value = r!(src);
                    match self.frames.pop() {
                        None => return Ok(Exit::Return(value)),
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
