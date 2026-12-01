//! Interpreter for verified Vela IR.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use vela_ir::{BlockId, Module, Op, Reg, Terminator, Type, VerifyError, verify};

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    String(Arc<[u16]>),
    Function(FunctionValue),
}

/// An opaque function value scoped to the execution that created it.
#[derive(Clone, Debug)]
pub struct FunctionValue {
    index: usize,
    execution: Arc<()>,
}

impl PartialEq for FunctionValue {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index && Arc::ptr_eq(&self.execution, &other.execution)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Self::String(value.encode_utf16().collect())
    }
}

impl Value {
    pub fn to_utf16(&self) -> Arc<[u16]> {
        match self {
            Self::String(value) => value.clone(),
            Self::Number(value) => ryu_js::Buffer::new()
                .format(*value)
                .encode_utf16()
                .collect(),
            Self::Function(_) => "[Function]".encode_utf16().collect(),
            Self::Undefined => "undefined".encode_utf16().collect(),
            Self::Null => "null".encode_utf16().collect(),
            Self::Boolean(true) => "true".encode_utf16().collect(),
            Self::Boolean(false) => "false".encode_utf16().collect(),
        }
    }

    fn number(&self) -> f64 {
        match self {
            Self::Undefined | Self::Function(_) => f64::NAN,
            Self::Null => 0.0,
            Self::Boolean(value) => u8::from(*value).into(),
            Self::Number(value) => *value,
            Self::String(value) => parse_number(value),
        }
    }

    fn truthy(&self) -> bool {
        match self {
            Self::Undefined | Self::Null => false,
            Self::Boolean(value) => *value,
            Self::Number(value) => *value != 0.0 && !value.is_nan(),
            Self::String(value) => !value.is_empty(),
            Self::Function(_) => true,
        }
    }

    fn matches(&self, ty: Type) -> bool {
        matches!(
            (self, ty),
            (_, Type::Value)
                | (Self::Number(_), Type::Number)
                | (Self::String(_), Type::String)
                | (Self::Boolean(_), Type::Boolean)
        )
    }
}

fn parse_number(units: &[u16]) -> f64 {
    let Ok(text) = String::from_utf16(units) else {
        return f64::NAN;
    };
    let text = text.trim_matches(|c| {
        matches!(c, '\u{0009}'..='\u{000D}' | ' ' | '\u{00A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}'
            | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FEFF}')
    });
    match text {
        "" => return 0.0,
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    if text.starts_with('0') {
        let bits = match text.as_bytes().get(1) {
            Some(b'x' | b'X') => 4,
            Some(b'o' | b'O') => 3,
            Some(b'b' | b'B') => 1,
            _ => 0,
        };
        if bits != 0 {
            return parse_radix(&text[2..], bits);
        }
    }
    if text
        .bytes()
        .all(|c| matches!(c, b'0'..=b'9' | b'.' | b'+' | b'-' | b'e' | b'E'))
    {
        text.parse().unwrap_or(f64::NAN)
    } else {
        f64::NAN
    }
}

fn parse_radix(text: &str, bits: u32) -> f64 {
    if text.is_empty() {
        return f64::NAN;
    }
    let (mut length, mut mantissa, mut round, mut sticky) = (0, 0u64, false, false);
    for c in text.chars() {
        let Some(digit) = c.to_digit(1 << bits) else {
            return f64::NAN;
        };
        for shift in (0..bits).rev() {
            let bit = (digit >> shift) & 1;
            if length == 0 && bit == 0 {
                continue;
            }
            length += 1;
            match length {
                1..=53 => mantissa = (mantissa << 1) | u64::from(bit),
                54 => round = bit != 0,
                _ => sticky |= bit != 0,
            }
        }
    }
    if length > 1024 {
        return f64::INFINITY;
    }
    if round && (sticky || mantissa & 1 != 0) {
        mantissa += 1;
    }
    (mantissa as f64) * 2.0_f64.powi((length - 53).max(0))
}

fn add(a: &Value, b: &Value) -> Value {
    if matches!(a, Value::String(_)) || matches!(b, Value::String(_)) {
        let left = a.to_utf16();
        let right = b.to_utf16();
        Value::String(left.iter().chain(right.iter()).copied().collect())
    } else {
        Value::Number(a.number() + b.number())
    }
}

pub trait Host {
    fn call(&self, module: &str, export: &str, args: &[Value]) -> Result<Value, String>;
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
    pub steps: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self { steps: 10_000_000 }
    }
}

struct FunctionIndex {
    function: usize,
    blocks: HashMap<BlockId, usize>,
}

#[derive(Default)]
struct Arena {
    execution: Arc<()>,
    cells: Vec<Option<Value>>,
    closures: Vec<Closure>,
}

struct Closure {
    function: String,
    cells: Vec<usize>,
}

pub struct Program {
    module: Module,
    functions: HashMap<String, FunctionIndex>,
}

impl Program {
    pub fn new(module: Module) -> Result<Self, RunError> {
        verify(&module).map_err(RunError::InvalidIr)?;
        let functions = module
            .functions
            .iter()
            .enumerate()
            .map(|(function, item)| {
                let blocks = item
                    .blocks
                    .iter()
                    .enumerate()
                    .map(|(index, block)| (block.id, index))
                    .collect();
                (item.name.clone(), FunctionIndex { function, blocks })
            })
            .collect();
        Ok(Self { module, functions })
    }

    pub fn call(
        &self,
        name: &str,
        args: &[Value],
        host: &impl Host,
        limits: Limits,
    ) -> Result<Value, RunError> {
        let mut steps = limits.steps;
        let mut execution = Execution {
            arena: Arena::default(),
            host,
            steps: &mut steps,
        };
        self.execute(name, args.to_vec(), Vec::new(), &mut execution, 0)
    }

    fn execute(
        &self,
        name: &str,
        mut args: Vec<Value>,
        captures: Vec<usize>,
        execution: &mut Execution<'_, impl Host>,
        depth: usize,
    ) -> Result<Value, RunError> {
        if depth >= 128 {
            return Err(RunError::CallLimit);
        }
        let index = self
            .functions
            .get(name)
            .ok_or_else(|| RunError::UnknownFunction(name.into()))?;
        let function = &self.module.functions[index.function];
        let mut block = &function.blocks[0];
        args.resize(block.params.len(), Value::Undefined);
        let mut registers = HashMap::<Reg, Value>::new();
        let mut locals: HashMap<u32, usize> = (0..).zip(captures).collect();
        loop {
            registers.clear();
            registers.extend(block.params.iter().map(|(reg, _)| *reg).zip(args.drain(..)));
            for instruction in &block.instructions {
                tick(execution.steps)?;
                let get = |reg: &Reg| &registers[reg];
                let collect = |args: &[Reg]| args.iter().map(|reg| get(reg).clone()).collect();
                let cell = |slot| {
                    locals.get(slot).copied().ok_or(RunError::InvalidOperation(
                        "local slot used before declaration",
                    ))
                };
                let number = |reg| {
                    let value = get(reg);
                    check_coercion(value)?;
                    Ok::<_, RunError>(value.number())
                };
                let value = match &instruction.op {
                    Op::ConstNumber(value) => Value::Number(*value),
                    Op::ConstString(value) => Value::String(Arc::from(value.as_slice())),
                    Op::ConstBoolean(value) => Value::Boolean(*value),
                    Op::Undefined => Value::Undefined,
                    Op::Null => Value::Null,
                    Op::ToValue(reg) => get(reg).clone(),
                    Op::NumberAdd(a, b) => {
                        let (Value::Number(a), Value::Number(b)) = (get(a), get(b)) else {
                            unreachable!("verified number operands")
                        };
                        Value::Number(a + b)
                    }
                    Op::StringAdd(a, b) => {
                        let (Value::String(a), Value::String(b)) = (get(a), get(b)) else {
                            unreachable!("verified string operands")
                        };
                        Value::String(a.iter().chain(b.iter()).copied().collect())
                    }
                    Op::JsAdd(a, b) => {
                        check_coercion(get(a))?;
                        check_coercion(get(b))?;
                        add(get(a), get(b))
                    }
                    Op::JsSub(a, b) => Value::Number(number(a)? - number(b)?),
                    Op::JsMul(a, b) => Value::Number(number(a)? * number(b)?),
                    Op::JsDiv(a, b) => Value::Number(number(a)? / number(b)?),
                    Op::JsLess(a, b) => Value::Boolean(match (get(a), get(b)) {
                        (Value::String(a), Value::String(b)) => a < b,
                        _ => number(a)? < number(b)?,
                    }),
                    Op::Truthy(reg) => Value::Boolean(get(reg).truthy()),
                    Op::JsNeg(reg) => Value::Number(-number(reg)?),
                    Op::LocalDeclare(slot) => {
                        let id = execution.arena.cells.len();
                        execution.arena.cells.push(None);
                        locals.insert(*slot, id);
                        Value::Undefined
                    }
                    Op::LocalInit(slot, reg) | Op::LocalSet(slot, reg) => {
                        let entry = &mut execution.arena.cells[cell(slot)?];
                        if matches!(instruction.op, Op::LocalInit(..)) != entry.is_none() {
                            return Err(RunError::InvalidOperation(
                                "invalid initialization or assignment to a local",
                            ));
                        }
                        let value = get(reg).clone();
                        *entry = Some(value.clone());
                        value
                    }
                    Op::LocalGet(slot) => execution.arena.cells[cell(slot)?].clone().ok_or(
                        RunError::InvalidOperation("local variable read before initialization"),
                    )?,
                    Op::Closure { function, captures } => {
                        let cells = captures.iter().map(cell).collect::<Result<_, _>>()?;
                        let index = execution.arena.closures.len();
                        execution.arena.closures.push(Closure {
                            function: function.clone(),
                            cells,
                        });
                        Value::Function(FunctionValue {
                            index,
                            execution: execution.arena.execution.clone(),
                        })
                    }
                    Op::CallValue { callee, args } => {
                        let Value::Function(callee) = get(callee) else {
                            return Err(RunError::InvalidOperation("value is not a function"));
                        };
                        if !Arc::ptr_eq(&callee.execution, &execution.arena.execution) {
                            return Err(RunError::InvalidOperation(
                                "function value belongs to another execution",
                            ));
                        }
                        let closure = &execution.arena.closures[callee.index];
                        self.execute(
                            &closure.function.clone(),
                            collect(args),
                            closure.cells.clone(),
                            execution,
                            depth + 1,
                        )?
                    }
                    Op::Call { function, args } => {
                        self.execute(function, collect(args), Vec::new(), execution, depth + 1)?
                    }
                    Op::HostCall {
                        module,
                        export,
                        args,
                    } => {
                        let args: Vec<_> = collect(args);
                        execution
                            .host
                            .call(module, export, &args)
                            .map_err(|message| RunError::Host {
                                module: module.clone(),
                                export: export.clone(),
                                message,
                            })?
                    }
                };
                registers.insert(instruction.dst, value);
            }
            tick(execution.steps)?;
            let target = match &block.terminator {
                Terminator::Return(reg) => return Ok(registers[reg].clone()),
                Terminator::Jump(target) => target,
                Terminator::Branch {
                    condition,
                    on_true,
                    on_false,
                } => {
                    if registers[condition].truthy() {
                        on_true
                    } else {
                        on_false
                    }
                }
                Terminator::Guard {
                    ty,
                    values,
                    on_match,
                    on_other,
                } => {
                    if values.iter().all(|reg| registers[reg].matches(*ty)) {
                        on_match
                    } else {
                        on_other
                    }
                }
            };
            args.extend(target.args.iter().map(|reg| registers[reg].clone()));
            block = &function.blocks[index.blocks[&target.block]];
        }
    }
}

struct Execution<'a, H> {
    arena: Arena,
    host: &'a H,
    steps: &'a mut u64,
}

fn check_coercion(value: &Value) -> Result<(), RunError> {
    if matches!(value, Value::Function(_)) {
        return Err(RunError::InvalidOperation(
            "function coercion is outside the prototype",
        ));
    }
    Ok(())
}

fn tick(steps: &mut u64) -> Result<(), RunError> {
    *steps = steps.checked_sub(1).ok_or(RunError::StepLimit)?;
    Ok(())
}
