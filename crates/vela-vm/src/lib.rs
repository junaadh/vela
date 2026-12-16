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
mod interactive;
pub use interactive::{Inspection, Interactive};
mod late;
mod load;
mod snapshot;
mod table;
mod native;
#[cfg(feature = "threaded")]
mod threaded;
mod heap;
mod shape;
mod task;
mod value;

use std::cell::Cell;
use std::collections::HashMap;

/// The VM's own hash maps: foldhash, seeded per process, which hashes far faster than
/// the standard library's SipHash (interning property names is most of it).
pub(crate) type FastMap<K, V> = HashMap<K, V, foldhash::fast::RandomState>;
pub(crate) type FastSet<K> = std::collections::HashSet<K, foldhash::fast::RandomState>;
use std::fmt;
use vela_ir::{Module, Type, VerifyError, verify};

use load::{FuncInfo, Insn, target};
pub use load::StackFrame;
/// An arbitrary-precision integer: what a JavaScript BigInt crosses as.
pub use num_bigint::BigInt;
use heap::{ClassCall, ClosureRec, ErrorKind, Heap, number_units};

pub mod api;

/// `n` as JavaScript's `String(n)` writes it.
pub fn number_text(n: f64) -> String {
    let mut units = Vec::new();
    number_units(n, &mut units);
    String::from_utf16_lossy(&units)
}
pub use api::{
    Array, ArrayBuffer, Cx, Element, ElementKind, Function, Handle, Invocation, JsString, JsValue, Key, Kind, NativeFn,
    Object, Root, Throw, TypedArray, Unhosted, with_utf8,
};
use heap::bigint::Arith;
use table::Table;
use value::{
    Pool, Str, V, Val, less_eq, loose_eq, strict_eq, type_index, units,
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
    /// An object's own properties in order, copied out (or in) recursively.
    Object(Vec<(Box<[u16]>, Value)>),
    /// An array's elements, copied out (or in) recursively.
    Array(Vec<Value>),
    BigInt(BigInt),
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
            Self::Object(_) => ascii("[object Object]"),
            Self::Array(items) => {
                // Like `join`: `undefined` and `null` are empty.
                let mut out = Vec::new();
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(u16::from(b','));
                    }
                    if !matches!(item, Self::Undefined | Self::Null) {
                        out.extend(item.to_utf16());
                    }
                }
                out
            }
            Self::Boolean(b) => ascii(if *b { "true" } else { "false" }),
            Self::BigInt(n) => ascii(&n.to_string()),
        }
    }
}

pub trait Host {
    /// Resolves an import to a host-defined ID. Called once per import per execution.
    fn resolve(&self, module: &str, export: &str) -> Option<u32>;
    /// Calls export `id`: what it returns, or what it throws.
    fn call(&self, id: u32, cx: &mut Cx<'_>, args: &[JsValue]) -> Result<JsValue, Throw>;
    /// Whether export `id` is async: called through [Host::call_async], its caller gets a
    /// promise.
    fn is_async(&self, _id: u32) -> bool {
        false
    }
    /// Starts async export `id`. Its caller gets a new promise, which [Vm::settle] with
    /// `slot` settles later; until then the promise keeps an event loop alive. An error
    /// is thrown where it was called, as from [Host::call].
    fn call_async(&self, _id: u32, _cx: &mut Cx<'_>, _args: &[JsValue], _slot: u32) -> Result<(), Throw> {
        Err(Throw::error("not an async export"))
    }
    /// Whether the host asked the run to stop. Checked every few thousand steps; a run
    /// that sees it fails with [RunError::Interrupted].
    fn interrupted(&self) -> bool {
        false
    }
    /// Keeps `body`, a function's native code ([Cx::new_function]): the id [Host::native]
    /// gives it back by, or `None` when this host keeps none.
    fn add_native(&self, _body: NativeFn) -> Option<u32> {
        None
    }
    /// The body [Host::add_native] kept as `id`.
    fn native(&self, _id: u32) -> Option<NativeFn> {
        None
    }
}

/// A host behind a reference is a host: what lets the threaded interpreter, which holds
/// a `&dyn Host`, use code generic over `H: Host`.
impl<T: Host + ?Sized> Host for &T {
    fn resolve(&self, module: &str, export: &str) -> Option<u32> {
        (**self).resolve(module, export)
    }
    fn call(&self, id: u32, cx: &mut Cx<'_>, args: &[JsValue]) -> Result<JsValue, Throw> {
        (**self).call(id, cx, args)
    }
    fn is_async(&self, id: u32) -> bool {
        (**self).is_async(id)
    }
    fn call_async(&self, id: u32, cx: &mut Cx<'_>, args: &[JsValue], slot: u32) -> Result<(), Throw> {
        (**self).call_async(id, cx, args, slot)
    }
    fn interrupted(&self) -> bool {
        (**self).interrupted()
    }
    fn add_native(&self, body: NativeFn) -> Option<u32> {
        (**self).add_native(body)
    }
    fn native(&self, id: u32) -> Option<NativeFn> {
        (**self).native(id)
    }
}

/// A call's arguments: copied in, or values already in the heap.
#[derive(Clone, Copy)]
enum Params<'a> {
    Values(&'a [Value]),
    Vals(&'a [Val]),
}

/// The most steps a run takes from the budget at a time: how many may pass before it
/// notices an interrupt.
const FUEL: u64 = 1 << 16;

/// What a run whose main module still awaits at its top level ends with, once nothing
/// is left to settle it (Node's exit code 13).
pub const UNSETTLED_TOP_LEVEL_AWAIT: &str = "Detected unsettled top-level await";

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
    /// An `InvalidOperation` told with what it was about: the property it read, the value
    /// it called. `error` is the plain message, which decides how it is caught.
    Detailed {
        error: &'static str,
        message: String,
    },
    /// A `throw` no `try` caught. `summary` is "Name: message" when it is an `Error`.
    Uncaught {
        value: Value,
        summary: Option<String>,
    },
    /// `error`, with the JavaScript stack where it happened, innermost frame first.
    Traced {
        error: Box<RunError>,
        frames: Vec<StackFrame>,
    },
    /// More than `Limits::heap_bytes` stayed live after a collection.
    HeapLimit,
    /// The host asked the run to stop ([Host::interrupted]).
    Interrupted,
    /// An `Error` a host function threw ([Throw::Error]).
    Thrown {
        kind: api::ErrorKind,
        message: String,
    },
    /// The program ended itself with this exit code (Node's `process.exit`): it unwinds
    /// every frame, and no `try` catches it.
    Exit(i32),
}

impl RunError {
    /// The code a program ended itself with ([RunError::Exit]), through a trace.
    pub fn exit_code(&self) -> Option<i32> {
        match self {
            RunError::Exit(code) => Some(*code),
            RunError::Traced { error, .. } => error.exit_code(),
            _ => None,
        }
    }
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
            Self::Detailed { message, .. } => f.write_str(message),
            Self::StepLimit => write!(f, "execution step limit exceeded"),
            Self::CallLimit => write!(f, "call depth limit exceeded"),
            Self::HeapLimit => write!(f, "heap limit exceeded"),
            Self::Interrupted => write!(f, "execution interrupted"),
            Self::Exit(code) => write!(f, "the program exited with code {code}"),
            Self::Thrown { kind, message } => write!(f, "{}: {message}", kind.heap().name()),
            Self::Uncaught {
                summary: Some(summary),
                ..
            } => write!(f, "uncaught {summary}"),
            Self::Uncaught { value, .. } => write!(
                f,
                "uncaught exception: {}",
                String::from_utf16_lossy(&value.to_utf16())
            ),
            Self::Traced { error, .. } => error.fmt(f),
        }
    }
}

impl std::error::Error for RunError {}

impl RunError {
    /// The JavaScript error class this error is caught as, if it can be.
    pub fn kind(&self) -> Option<&'static str> {
        match self {
            Self::Traced { error, .. } => error.kind(),
            error => catchable(error).map(ErrorKind::name),
        }
    }

    /// Where it happened, innermost frame first; empty when unknown.
    pub fn frames(&self) -> &[StackFrame] {
        match self {
            Self::Traced { frames, .. } => frames,
            _ => &[],
        }
    }

    /// The error without its trace.
    pub fn inner(&self) -> &RunError {
        match self {
            Self::Traced { error, .. } => error.inner(),
            error => error,
        }
    }
}

/// Most frames a trace keeps.
/// V8's default `Error.stackTraceLimit`.
const TRACE_FRAMES: usize = 10;

/// Source compiled by `eval` / `Function` / a dynamic `require`, keyed by the path their
/// stack frames name. `sourceLine` reads it: that path is not a file on disk for `eval`,
/// and a required file's frames are in the wrapper, not the file itself.
static EVAL_SOURCES: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, String>>> =
    std::sync::OnceLock::new();

/// Remember `text` as the source of stack frames named `path`.
pub fn note_eval_source(path: &str, text: &str) {
    let sources = EVAL_SOURCES.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    if let Ok(mut sources) = sources.lock() {
        sources.insert(path.to_string(), text.to_string());
    }
}

/// Line `line` (1-based) of an `eval` source registered under `path`.
pub fn eval_source_line(path: &str, line: usize) -> Option<String> {
    let sources = EVAL_SOURCES.get()?.lock().ok()?;
    let text = sources.get(path)?;
    text.lines().nth(line.checked_sub(1)?).map(str::to_string)
}

/// `frames` as JavaScript's `stack` shows them, a line per frame after `header`.
fn stack_text(header: &str, frames: &[StackFrame]) -> String {
    let mut text = header.to_string();
    for frame in frames {
        text.push_str("\n    at ");
        text.push_str(&frame.describe(&frame.file));
    }
    text
}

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
    /// Most bytes the heap may keep live. Checked after each collection, which runs well
    /// before the heap reaches this.
    pub heap_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            steps: 10_000_000,
            call_depth: 10_000,
            heap_bytes: 1 << 30,
        }
    }
}

/// How deeply objects may nest when they cross the embedding boundary. Deeper (or
/// cyclic) objects fail the conversion.
const MAX_DEPTH: usize = 64;

/// A verified module lowered to bytecode. Immutable and reusable across executions.
pub struct Program {
    /// Cells: a function read lazily from bytes ([load::Lazy]) is written in when it first
    /// runs, while the run reads the rest. A `Cell<Insn>` reads as an `Insn` does.
    code: Box<[Cell<Insn>]>,
    operands: Table<u32>,
    nums: Table<f64>,
    bigints: Table<BigInt>,
    strs: Box<[Str]>,
    /// Cells: one left for later ([FuncInfo::LATER]) is set when its code comes.
    funcs: Table<Cell<FuncInfo>>,
    names: FastMap<String, u32>,
    pool: Box<[u16]>,
    imports: Table<(String, String)>,
    /// The id of the first of `imports`: the others are its neighbours.
    import_base: u32,
    /// Module globals: the first cells of the heap at every top-level call.
    globals: u32,
    atoms: Box<[Box<[u16]>]>,
    atom_ids: FastMap<Box<[u16]>, u32>,
    sites: Box<[load::Site]>,
    /// The debug tables, whole: read when first asked for (see [Program::debug]).
    debug: std::sync::OnceLock<load::DebugInfo>,
    /// Until then, those of what was lowered onto a lazily read base.
    own_debug: load::DebugInfo,
    empty_args: u32,
    /// Per function, what JavaScript sees of it as a value.
    fn_meta: Box<[heap::FnMeta]>,
    /// What of a base read from bytes is still to read.
    lazy: Option<load::Lazy>,
    /// Global function-id offset: 0 for the main program, >0 for dynamically loaded programs.
    pub(crate) func_base: u32,
    /// Heap-allocated string constants for dynamically loaded programs (empty for main program).
    pub(crate) dyn_strs: Table<Val>,
    /// For code loaded at runtime: how much of `code` is filled, and each file's debug
    /// tables, with the pc its code starts at.
    filled: Cell<usize>,
    files: std::cell::RefCell<Vec<(u32, load::DebugInfo)>>,
    /// For code loaded at runtime: where each function starts, in order, and its frame.
    /// Elsewhere `funcs` is in that order.
    frames: std::cell::RefCell<Vec<(u32, u32)>>,
    /// For dynamic programs, pointer to the main program owning the shared pool.
    pool_owner: Option<*const Program>,
}

/// Functions lowered once and shared by programs lowered after them ([Program::link]):
/// the prelude, which every program that uses a built-in needs.
#[derive(Clone)]
pub struct Base {
    lowered: load::Lowered,
    /// Each function's name and capture count, for checking calls to it.
    externs: Vec<(String, u32)>,
}

/// Bytes that do not read as Vela bytecode, met while running.
const UNREADABLE: RunError = RunError::InvalidOperation("the embedded bytecode does not read");

impl Base {
    pub fn new(module: Module) -> Result<Self, RunError> {
        verify(&module).map_err(RunError::InvalidIr)?;
        let lowered = load::lower(&module)?;
        let externs = module.functions.iter().map(|function| (function.name.clone(), function.captures)).collect();
        Ok(Self { lowered, externs })
    }

    /// It as bytes, for [Base::from_bytes] in the same build of Vela: how the prelude,
    /// lowered when Vela is built, is embedded in it.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = snapshot::Writer::default();
        out.out.extend_from_slice(SNAPSHOT_MAGIC);
        if self.lowered.lazy.is_some() {
            let mut whole = self.lowered.clone();
            whole.read_whole().expect("bytes that read once read whole");
            whole.put(&mut out);
        } else {
            self.lowered.put(&mut out);
        }
        out.len(self.externs.len());
        for (name, captures) in &self.externs {
            out.str(name);
            out.u32(*captures);
        }
        out.out
    }

    /// What [Base::to_bytes] wrote; `None` for other bytes. Only what linking needs is
    /// read now: each function's code is read from `bytes` when it first runs, the debug
    /// tables when a trace needs them.
    pub fn from_bytes(bytes: &'static [u8]) -> Option<Self> {
        let mut input = snapshot::Reader { input: bytes.strip_prefix(SNAPSHOT_MAGIC)? };
        let lowered = load::Lowered::get(&mut input)?;
        let externs = input.list(|input| Some((input.string()?, input.u32()?)))?;
        input.input.is_empty().then_some(Self { lowered, externs })
    }
}

/// What a [Base::to_bytes] snapshot starts with.
const SNAPSHOT_MAGIC: &[u8] = b"vela-base\x01";

impl Program {
    /// Whether the program has a function named `name` to call.
    pub fn has_function(&self, name: &str) -> bool {
        self.names.contains_key(name)
    }

    pub(crate) fn pool(&self) -> Pool<'_> {
        if let Some(owner) = self.pool_owner {
            // SAFETY: dynamic programs live in `Vm::dynamic_programs` and are only
            // executed while the main `Program` (`owner`) is alive on the call stack.
            return unsafe { &*owner }.pool();
        }
        Pool {
            units: &self.pool,
            strs: &self.strs,
            atoms: &self.atoms,
            atom_ids: &self.atom_ids,
            fns: &self.fn_meta,
        }
    }

    #[inline(always)]
    pub(crate) fn is_local_func(&self, func: u32) -> Option<u32> {
        let local = func.checked_sub(self.func_base)?;
        if (local as usize) < self.funcs.len() {
            Some(local)
        } else {
            None
        }
    }

    pub fn new(module: Module) -> Result<Self, RunError> {
        verify(&module).map_err(RunError::InvalidIr)?;
        Ok(Self::from_lowered(load::lower(&module)?))
    }

    /// `module` lowered after `base`, whose functions its code calls and names: the
    /// prelude, lowered once for every program (see [Base]).
    pub fn link(base: &Base, module: Module) -> Result<Self, RunError> {
        let linked = base.externs.iter().map(|(name, captures)| (name.as_str(), *captures));
        vela_ir::verify_linked(&module, linked).map_err(RunError::InvalidIr)?;
        Ok(Self::from_lowered(load::lower_onto(base.lowered.clone(), &module)?))
    }

    /// [Program::link], with a base of its own: nothing copied.
    pub fn link_owned(base: Base, module: Module) -> Result<Self, RunError> {
        let linked = base.externs.iter().map(|(name, captures)| (name.as_str(), *captures));
        vela_ir::verify_linked(&module, linked).map_err(RunError::InvalidIr)?;
        Ok(Self::from_lowered(load::lower_onto(base.lowered, &module)?))
    }

    /// Reads function `func`'s code from the bytes the base came from: its
    /// [Insn::Undecoded] ran.
    #[cold]
    #[inline(never)]
    pub(crate) fn read_function(&self, func: u32) -> Result<(), RunError> {
        let lazy = self.lazy.as_ref().ok_or(UNREADABLE)?;
        let func = func as usize;
        if func >= lazy.functions as usize {
            return Err(UNREADABLE);
        }
        let start = self.funcs[func].get().entry as usize;
        let end = match self.funcs.get(func + 1) {
            Some(next) if func + 1 < lazy.functions as usize => next.get().entry as usize,
            _ => lazy.code_len as usize,
        };
        let mut cells = self.code.get(start..end).ok_or(UNREADABLE)?.iter();
        lazy.read_code(func, end - start, |insn| {
            if let Some(cell) = cells.next() {
                cell.set(insn);
            }
        })
        .ok_or(UNREADABLE)
    }

    /// Every function's code read, for a listing of all of it.
    pub(crate) fn read_all(&self) {
        let Some(lazy) = &self.lazy else { return };
        for func in 0..lazy.functions {
            let entry = self.funcs[func as usize].get().entry as usize;
            if matches!(self.code.get(entry).map(Cell::get), Some(Insn::Undecoded { .. })) {
                let _ = self.read_function(func);
            }
        }
    }

    /// Where the code came from, for traces: the base's tables read the first time.
    pub(crate) fn debug(&self) -> &load::DebugInfo {
        self.debug.get_or_init(|| {
            let Some(lazy) = &self.lazy else { return self.own_debug.clone() };
            let mut debug = lazy.read_debug().unwrap_or_else(|| lazy.blank_debug(&self.funcs));
            debug.append(&self.own_debug);
            debug
        })
    }

    /// What a trace shows for the code at `pc`.
    fn frame(&self, pc: usize) -> Option<StackFrame> {
        self.with_debug(pc, |debug, pc| debug.frame(pc))
    }

    /// The source name of local `slot` in the function holding `pc`.
    fn local_name(&self, pc: usize, slot: u16) -> Option<String> {
        self.with_debug(pc, |debug, pc| debug.local_name(pc, slot).map(str::to_owned))
    }

    /// `read` with the debug tables for the code at `pc`, and `pc` as they count it.
    fn with_debug<R>(&self, pc: usize, read: impl FnOnce(&load::DebugInfo, usize) -> Option<R>) -> Option<R> {
        if self.pool_owner.is_none() {
            return read(self.debug(), pc);
        }
        let files = self.files.borrow();
        let file = files.partition_point(|&(start, _)| start as usize <= pc).checked_sub(1)?;
        let (start, debug) = &files[file];
        read(debug, pc - *start as usize)
    }

    /// An empty program for code loaded at runtime, whose functions start at global id
    /// `func_base` and imports at `import_base`: with room for much more than `first`,
    /// which is added to it next, or for that alone if it needs more (or if the system
    /// will not set so much aside).
    fn runtime(main: *const Program, func_base: u32, import_base: u32, first: &Added) -> Result<Self, RunError> {
        let sized = |roomy: bool| {
            let room = |usual: usize, needed: usize| if roomy { usual.max(needed) } else { needed };
            Some(Self {
                code: table::blank_code(room(1 << 24, first.code.len()))?,
                operands: Table::with_room(room(1 << 24, first.operands.len()))?,
                nums: Table::with_room(room(1 << 20, first.nums.len()))?,
                bigints: Table::with_room(room(1 << 16, first.bigints.len()))?,
                strs: Box::new([]),
                funcs: Table::with_room(room(1 << 20, first.funcs.len()))?,
                names: FastMap::default(),
                pool: Box::new([]),
                imports: Table::with_room(room(1 << 16, first.imports.len()))?,
                import_base,
                globals: 0,
                atoms: Box::new([]),
                atom_ids: FastMap::default(),
                sites: Box::new([]),
                debug: std::sync::OnceLock::new(),
                own_debug: load::DebugInfo::default(),
                empty_args: first.empty_args,
                fn_meta: Box::new([]),
                lazy: None,
                func_base,
                dyn_strs: Table::with_room(room(1 << 22, first.strs.len()))?,
                filled: Cell::new(0),
                files: Default::default(),
                frames: Default::default(),
                pool_owner: Some(main),
            })
        };
        sized(true)
            .or_else(|| sized(false))
            .ok_or(RunError::InvalidOperation("no memory for the code to load"))
    }

    /// Whether `added` fits in what is left of a [Program::runtime].
    fn has_room(&self, added: &Added) -> bool {
        added.code.len() <= self.code.len() - self.filled.get()
            && added.operands.len() <= self.operands.room()
            && added.nums.len() <= self.nums.room()
            && added.bigints.len() <= self.bigints.room()
            && added.funcs.len() <= self.funcs.room()
            && added.imports.len() <= self.imports.room()
            && added.strs.len() <= self.dyn_strs.room()
    }

    /// Adds a file's code to a [Program::runtime] with room for it. Code of it may be
    /// running: nothing there moves or changes. With `instead`, the last function of
    /// `added` is that one of the program's, which was left for later.
    fn add(&self, mut added: Added, instead: Option<u32>) {
        let start = self.filled.get();
        load::Shift {
            code: start as u32,
            operands: self.operands.len() as u32,
            nums: self.nums.len() as u32,
            strs: self.dyn_strs.len() as u32,
            bigints: self.bigints.len() as u32,
        }
        .apply(&mut added.code, &mut added.funcs);
        for (cell, &insn) in self.code[start..].iter().zip(&added.code) {
            cell.set(insn);
        }
        self.filled.set(start + added.code.len());
        self.operands.push_all(added.operands);
        self.nums.push_all(added.nums);
        self.bigints.push_all(added.bigints);
        self.imports.push_all(added.imports);
        self.dyn_strs.push_all(added.strs);
        self.files.borrow_mut().push((start as u32, added.debug));
        let here = added.funcs.iter().filter(|info| info.entry != FuncInfo::LATER);
        self.frames.borrow_mut().extend(here.map(|info| (info.entry, info.frame)));
        if let Some(local) = instead
            && let Some(info) = added.funcs.pop()
        {
            self.funcs[local as usize].set(info);
        }
        self.funcs.push_all(added.funcs.into_iter().map(Cell::new).collect());
    }

    /// The frame size of the function holding `pc`.
    fn frame_at(&self, pc: usize) -> Option<u32> {
        if self.pool_owner.is_none() {
            let func = self.funcs.partition_point(|info| info.get().entry as usize <= pc);
            return Some(self.funcs.get(func.checked_sub(1)?)?.get().frame);
        }
        let frames = self.frames.borrow();
        let func = frames.partition_point(|&(entry, _)| entry as usize <= pc);
        Some(frames.get(func.checked_sub(1)?)?.1)
    }

    fn from_lowered(lowered: load::Lowered) -> Self {
        // Without a lazy base, the tables are whole already.
        let (debug, own_debug) = match lowered.lazy {
            Some(_) => (std::sync::OnceLock::new(), lowered.debug),
            None => (std::sync::OnceLock::from(lowered.debug), load::DebugInfo::default()),
        };
        Self {
            code: lowered.code.into_iter().map(Cell::new).collect(),
            operands: lowered.operands.into(),
            nums: lowered.nums.into(),
            bigints: lowered.bigints.into(),
            strs: lowered.strs.into(),
            funcs: lowered.funcs.into_iter().map(Cell::new).collect::<Vec<_>>().into(),
            names: lowered.names,
            pool: lowered.pool.into(),
            imports: lowered.imports.into(),
            globals: lowered.globals,
            atoms: lowered.atoms.into(),
            atom_ids: lowered.atom_ids,
            sites: lowered.sites.into(),
            debug,
            own_debug,
            empty_args: lowered.empty_args,
            fn_meta: lowered.meta.into(),
            lazy: lowered.lazy,
            func_base: 0,
            import_base: 0,
            dyn_strs: Vec::new().into(),
            filled: Cell::new(0),
            files: Default::default(),
            frames: Default::default(),
            pool_owner: None,
        }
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

/// A file loaded at runtime, for [Program::add]. Its functions, imports and property sites
/// have their ids already; the rest counts from the file's own start.
struct Added {
    code: Vec<Insn>,
    operands: Vec<u32>,
    nums: Vec<f64>,
    bigints: Vec<BigInt>,
    funcs: Vec<FuncInfo>,
    imports: Vec<(String, String)>,
    strs: Vec<Val>,
    debug: load::DebugInfo,
    empty_args: u32,
}

#[derive(Clone, Copy)]
pub(crate) struct Frame {
    pub(crate) ret_pc: u32,
    pub(crate) base: u32,
    pub(crate) top: u32,
    /// Caller-relative slot receiving the return value.
    pub(crate) dst: u32,
}

/// An active `try` region: where a `throw` resumes, and the frame it unwinds to.
/// The class a `catch` sees for an error the VM raised, or `None` when JavaScript code
/// cannot catch it: resource limits, and errors that mean the program or the VM is broken.
pub(crate) fn catchable(error: &RunError) -> Option<ErrorKind> {
    match error {
        RunError::Detailed { error, .. } => catchable(&RunError::InvalidOperation(error)),
        RunError::Host { .. } => Some(ErrorKind::Error),
        // V8's stack overflow: a RangeError JavaScript may catch.
        RunError::CallLimit => Some(ErrorKind::RangeError),
        RunError::Thrown { kind, .. } => Some(kind.heap()),
        RunError::InvalidOperation(message) => match *message {
            "local variable read before initialization"
            | "global read before initialization"
            | "invalid initialization or assignment to a local"
            | "invalid initialization or assignment to a global"
            | "is not defined" => Some(ErrorKind::ReferenceError),
            "invalid array length"
            | "array too long"
            | "string too long"
            | "toFixed() digits out of range"
            | "toString() radix must be between 2 and 36"
            | heap::bigint::DIVISION_BY_ZERO
            | heap::bigint::NEGATIVE_EXPONENT
            | heap::bigint::TOO_BIG => Some(ErrorKind::RangeError),
            "'in' needs an object on the right"
            | heap::PRIVATE_MEMBER
            | "cannot read properties of undefined or null"
            | "cannot set properties of undefined or null"
            | "Cannot convert undefined or null to object"
            | "cannot delete this property"
            | "class constructor called without new"
            | "cannot assign to a read-only property"
            | "cannot add a property to a non-extensible object"
            | "cannot redefine a non-configurable property"
            | "cannot convert a Symbol value to a string"
            | "cannot convert a Symbol value to a number"
            | "cannot set a property that has only a getter"
            | "spreading an object with an own getter is unsupported"
            | "defineProperty needs an object"
            | "attributes on array elements are unsupported"
            | "assignment to a constant"
            | "cannot create a property on a primitive"
            | "named properties on arrays are unsupported"
            | "right side of instanceof is not callable"
            | "a prototype must be an object or null"
            | "cyclic prototype chain"
            | "right side of instanceof has no prototype object"
            | "unsupported array method"
            | "unsupported string method"
            | "value is not a constructor"
            | "value is not a function"
            | "value is not an array"
            | "value is not iterable"
            | heap::bigint::MIX
            | heap::bigint::TO_NUMBER
            | heap::bigint::UNSIGNED_SHIFT
            | heap::bigint::TO_BIGINT => Some(ErrorKind::TypeError),
            _ => None,
        },
        _ => None,
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Catch {
    /// `frames.len()` when the region was entered; deeper frames are dropped.
    pub(crate) frames: u32,
    pub(crate) base: u32,
    pub(crate) top: u32,
    pub(crate) pc: u32,
    /// The frame slot that receives the thrown value.
    pub(crate) slot: u16,
}

/// Reusable execution state.
#[derive(Default)]
pub struct Vm {
    /// During an editor preview only bootstrap functions may execute.
    preview_functions: Option<usize>,
    regs: Vec<Val>,
    frames: Vec<Frame>,
    /// Active `try` regions, innermost last, across all frames.
    handlers: Vec<Catch>,
    /// Reused buffer for a closure's captured cells.
    scratch: Vec<u32>,
    /// The program's named property sites with this call's inline caches.
    sites: Vec<load::Site>,
    /// The sites whose cache was filled since the caches were last emptied, each once:
    /// what `flush_caches` empties. A program (the prelude and Node's library with it)
    /// has far more sites than a run fills, and the prelude changes attributes often
    /// while it starts.
    filled: Vec<u32>,
    heap: Heap,
    links: Vec<Option<u32>>,
    host_args: Vec<Val>,
    /// A built-in method's arguments.
    native_args: Vec<Val>,
    /// The receiver of the call being entered, for the callee's `this` instruction.
    this_arg: Val,
    /// The function being entered, for the callee's `callee` instruction. Set only for
    /// functions that read it (`FuncInfo::callee`).
    callee: Val,
    /// How the running generator was last resumed, for `resume.mode`.
    resume_mode: Val,
    /// The frames on the stacks that running generators swapped out.
    outer_depth: usize,
    counting: bool,
    stats: Stats,
    /// The instruction that raised the error being handled. The `match` loop sets it
    /// for every instruction, the threaded handlers only when they fail.
    fault_pc: usize,
    /// The frames of an uncaught error's `stack` (`throw_value`), for when nothing on
    /// the stack says where it came from.
    uncaught_frames: Vec<StackFrame>,
    /// A fused compare-and-branch whose operator call (on an object operand) returned:
    /// its pc. The result is in the frame's last register, the loader's move temporary,
    /// which nothing uses between the return and the branch.
    pub(crate) operator_result: Option<usize>,
    /// A method call whose callee came from a getter: its pc, the callee in the frame's
    /// last register (as for `operator_result`).
    pub(crate) getter_result: Option<usize>,
    /// Steps left of the run's budget, beyond those the running interpreter took.
    budget: u64,
    /// The host's handles are good while this stays the same: it moves on whenever
    /// JavaScript runs and whenever a host call returns (see [api]).
    epoch: u32,
    /// Counts fresh heaps, so that a root from an earlier one is refused.
    run: u32,
    /// Tells this VM's roots from another's (see `api::Root`).
    id: u32,
    /// The arguments of the host call in progress, as handles.
    host_values: Vec<JsValue>,
    /// A value a host function threw, on its way to the `catch` (see `HOST_THROW`).
    thrown: Option<Val>,
    /// The host's field keys, by id (see `api::Key`).
    keys: Vec<api::KeyCache>,
    /// How many host calls into JavaScript (`Cx::call`) are running, one inside another.
    nesting: u32,
    /// The generators that were running when the innermost host call into JavaScript
    /// began: a return or a throw at the bottom of its stack does not leave them.
    task_floor: usize,
    /// What a call into JavaScript from a host call threw, on its way out of it (see
    /// `NESTED_THROW`).
    nested_thrown: Option<Val>,
    /// The code loaded at runtime (`eval`, `Function`, `require`): one program, which each
    /// file is added to, and another whenever that one is full.
    /// Each `Box<Program>` has a stable heap address for the lifetime of the run (only cleared on a new run).
    dynamic_programs: Vec<Box<Program>>,
    /// Pointer to the active main program while running.
    main_program: Option<*const Program>,
    // Register offset of this invocation, including reentrant and runtime imports.
    entry_base: usize,
    // A resumed frame owned by a different program starts mid-function.
    resume_at: Option<(usize, usize)>,
    /// Next global function id for dynamically loaded programs.
    next_dynamic_func: u32,
    /// The functions of that code which are compiled when they are first called.
    late: late::Late,
    /// The host of the innermost running `run_any`, for calls across programs.
    active_host: Option<*const (dyn Host + 'static)>,
    /// Outer program call stacks saved across nested/foreign calls, for complete stack traces.
    saved_call_stacks: Vec<(*const Program, Vec<u32>)>,
}

/// The error that carries a value thrown out of a host's call into JavaScript
/// (`Vm::nested_thrown`) to that call.
const NESTED_THROW: &str = "a value thrown out of a host's call";

/// The program's function that calls a function for the host (`vela_front::APPLY`).
const APPLY: &str = "@apply";

/// The program's function that functions with native bodies are closures of
/// (`vela_front::NATIVE`): it hands its callee, `this`, `new.target` and arguments to
/// [NATIVE_MODULE].
pub(crate) const NATIVE: &str = "@native";

/// The import `NATIVE` calls, which the VM links itself (to [NATIVE_LINK]) and answers
/// with the body the host keeps ([Host::native]).
const NATIVE_MODULE: &str = "vela:native";
const NATIVE_LINK: u32 = u32::MAX;

/// The native stack a host call into JavaScript leaves for what it runs: with less, it is
/// a RangeError, as in V8 (each nested call takes some of the native stack, with the
/// host's own frames between).
const NEST_STACK: usize = 256 * 1024;

/// What a call into JavaScript from a host call sets aside: the state of the run it
/// interrupts, put back when it returns.
struct Interrupted {
    frames: Vec<Frame>,
    handlers: Vec<Catch>,
    outer_depth: usize,
    task_floor: usize,
    this_arg: Val,
    callee: Val,
    resume_mode: Val,
    fault_pc: usize,
    operator_result: Option<usize>,
    getter_result: Option<usize>,
    pending: Option<heap::Pending>,
    uncaught_frames: Vec<StackFrame>,
}

/// The error that carries a host's thrown value (`Vm::thrown`) to the `catch`.
const HOST_THROW: &str = "a value the host threw";

/// The code the prelude's `objectOperator` knows an operator by.
const LOOSE_EQ: f64 = 8.0;

/// For an operator instruction: its code for `objectOperator`, its operands (a unary
/// operator's twice) and where its result goes (`None` for a fused compare-and-branch).
fn operator_operands(insn: Insn) -> Option<(f64, u16, u16, Option<u16>)> {
    Some(match insn {
        Insn::Add { dst, a, b } => (0.0, a, b, Some(dst)),
        Insn::Sub { dst, a, b } => (1.0, a, b, Some(dst)),
        Insn::Mul { dst, a, b } => (2.0, a, b, Some(dst)),
        Insn::Div { dst, a, b } => (3.0, a, b, Some(dst)),
        Insn::Rem { dst, a, b } => (4.0, a, b, Some(dst)),
        Insn::Pow { dst, a, b } => (5.0, a, b, Some(dst)),
        Insn::Less { dst, a, b } => (6.0, a, b, Some(dst)),
        Insn::JumpIfNotLess { a, b, .. } => (6.0, a, b, None),
        Insn::LessEq { dst, a, b } => (7.0, a, b, Some(dst)),
        Insn::Greater { dst, a, b } => (21.0, a, b, Some(dst)),
        Insn::JumpIfNotGreater { a, b, .. } => (21.0, a, b, None),
        Insn::GreaterEq { dst, a, b } => (22.0, a, b, Some(dst)),
        Insn::LooseEq { dst, a, b } => (LOOSE_EQ, a, b, Some(dst)),
        Insn::Neg { dst, src } => (9.0, src, src, Some(dst)),
        Insn::BitNot { dst, src } => (10.0, src, src, Some(dst)),
        Insn::ToNumber { dst, src } => (17.0, src, src, Some(dst)),
        Insn::ToNumeric { dst, src } => (18.0, src, src, Some(dst)),
        Insn::Inc { dst, src } => (19.0, src, src, Some(dst)),
        Insn::Dec { dst, src } => (20.0, src, src, Some(dst)),
        Insn::BitAnd { dst, a, b } => (11.0, a, b, Some(dst)),
        Insn::BitOr { dst, a, b } => (12.0, a, b, Some(dst)),
        Insn::BitXor { dst, a, b } => (13.0, a, b, Some(dst)),
        Insn::Shl { dst, a, b } => (14.0, a, b, Some(dst)),
        Insn::Shr { dst, a, b } => (15.0, a, b, Some(dst)),
        Insn::UShr { dst, a, b } => (16.0, a, b, Some(dst)),
        _ => return None,
    })
}

/// `run_from` stopped
pub(crate) enum Exit {
    /// The outermost function returned
    Return(Val),
    /// Stopped before an instruction the threaded interpreter handles: continue there.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    Handback { pc: usize, base: usize, top: usize },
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
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
        Self {
            id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            ..Self::default()
        }
    }

    /// This VM's id, which its roots carry.
    pub fn id(&self) -> u32 {
        self.id
    }

    /// Collects garbage at every safe point instead of when the heap has grown: slow, for
    /// testing that every live value is reachable from the roots.
    pub fn set_gc_stress(&mut self, on: bool) {
        self.heap.stress = on;
    }

    /// Collections during the most recent call.
    pub fn collections(&self) -> u64 {
        self.heap.collections
    }

    /// Turns execution counters on or off for later calls. See [Stats].
    pub fn set_counting(&mut self, on: bool) {
        self.counting = on;
    }

    /// Counters of the most recent call made while counting was on.
    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// Calls `name` in a fresh heap: what an earlier call made is gone.
    pub fn call(
        &mut self,
        program: &Program,
        name: &str,
        args: &[Value],
        host: &impl Host,
        limits: Limits,
    ) -> Result<Value, RunError> {
        let result = self.invoke(program, name, Params::Values(args), host, limits, true)?;
        self.export(program, result, 0)
    }

    /// Starts a program for an event loop: calls `name` (its entry) in a fresh heap and
    /// keeps the result, which [Vm::result] reads once the loop is done. The step budget
    /// is for the whole run, the loop's turns included.
    pub fn start(
        &mut self,
        program: &Program,
        name: &str,
        args: &[Value],
        host: &impl Host,
        limits: Limits,
    ) -> Result<(), RunError> {
        let result = self.invoke(program, name, Params::Values(args), host, limits, true)?;
        self.heap.set_held(result);
        Ok(())
    }

    /// Calls `name` in the heap the last [Vm::start] made, as an event loop's turns do.
    pub fn call_in_run(
        &mut self,
        program: &Program,
        name: &str,
        args: &[Value],
        host: &impl Host,
        limits: Limits,
    ) -> Result<Value, RunError> {
        let result = self.invoke(program, name, Params::Values(args), host, limits, false)?;
        self.export(program, result, 0)
    }

    /// [Vm::call_in_run] with one more argument after `args`: the value the last throw
    /// nothing caught left ([RunError::Uncaught] carries a copy), itself, so that the
    /// host's loop can hand it to JavaScript (Node's 'uncaughtException'). `undefined`
    /// when there is none, or it was handed on already.
    pub fn call_with_uncaught(
        &mut self,
        program: &Program,
        name: &str,
        args: &[Value],
        host: &impl Host,
        limits: Limits,
    ) -> Result<Value, RunError> {
        let mut vals = Vec::with_capacity(args.len() + 1);
        for arg in args {
            vals.push(self.import(program, arg, 0)?);
        }
        vals.push(self.heap.take_uncaught());
        let result = self.invoke(program, name, Params::Vals(&vals), host, limits, false)?;
        self.export(program, result, 0)
    }

    /// The result [Vm::start] kept. With a top-level `await` (`vela_ir::ASYNC_ENTRY`) it
    /// is the promise of the main module's completion value (in a one-element array, so a
    /// thenable is not followed): that value once it settled.
    pub fn result(&self, program: &Program) -> Result<Value, RunError> {
        self.export(program, self.completion(program)?, 0)
    }

    fn completion(&self, program: &Program) -> Result<Val, RunError> {
        let held = self.heap.held();
        if !program.has_function(vela_ir::ASYNC_ENTRY) {
            return Ok(held);
        }
        match self.heap.settled(held) {
            None => Err(RunError::InvalidOperation(UNSETTLED_TOP_LEVEL_AWAIT)),
            Some(Ok(boxed)) => {
                let value = self.heap.element(boxed, Val::num(0.0)).unwrap_or(Val::UNDEFINED);
                Ok(value)
            }
            Some(Err(reason)) => Err(RunError::Uncaught {
                value: self.export(program, reason, 0)?,
                summary: None,
            }),
        }
    }

    /// Promises from a host's async functions not settled yet. Each keeps a loop alive
    /// unless [Vm::adjust_unref_host] said it belongs to an `unref`'d handle.
    pub fn pending_host_promises(&self) -> usize {
        self.heap.pending_host_promises()
    }

    /// How many pending host calls must not keep the loop alive.
    pub fn unref_host_ops(&self) -> i32 {
        self.heap.unref_host
    }

    /// `delta` is negative when a pending host call becomes `unref`'d and positive when
    /// that call settles or is `ref`'d again. The stored count is how many to ignore.
    pub fn adjust_unref_host(&mut self, delta: i32) {
        self.heap.unref_host = (self.heap.unref_host - delta).max(0);
    }

    /// Whether a timer that keeps the loop alive (one not `unref`'d) is scheduled.
    pub fn timers_alive(&self) -> bool {
        self.heap.loop_alive()
    }

    /// When the next timer is due, if one is scheduled.
    pub fn next_timer(&mut self) -> Option<std::time::Instant> {
        self.heap.next_timer()
    }

    /// Calls `name`; `fresh` resets the heap (and the step budget) first.
    fn invoke(
        &mut self,
        program: &Program,
        name: &str,
        args: Params<'_>,
        host: &impl Host,
        limits: Limits,
        fresh: bool,
    ) -> Result<Val, RunError> {
        let func = *program
            .names
            .get(name)
            .ok_or_else(|| RunError::UnknownFunction(name.into()))?;
        let info = program.funcs[func as usize].get();
        if info.captures != 0 {
            return Err(RunError::InvalidOperation(
                "a closure body cannot be called directly",
            ));
        }
        if fresh {
            self.heap.reset(program.globals);
            // Cached structures die with the heap: start from the program's empty caches.
            self.sites.clear();
            self.sites.extend_from_slice(&program.sites);
            self.filled.clear();
            self.links.clear();
            self.links.extend(
                program
                    .imports
                    .iter()
                    .map(|(module, export)| {
                        if module == NATIVE_MODULE {
                            Some(NATIVE_LINK)
                        } else {
                            host.resolve(module, export)
                        }
                    }),
            );
            self.budget = limits.steps;
            self.run = self.run.wrapping_add(1);
            self.dynamic_programs.clear();
            self.late = late::Late::default();
            self.saved_call_stacks.clear();
            self.next_dynamic_func = program.funcs.len() as u32;
            self.main_program = Some(program as *const Program);
            if self.counting {
                self.stats = Stats::default();
            }
        }
        // JavaScript runs: the host's handles are spent.
        self.epoch = self.epoch.wrapping_add(1);
        self.handlers.clear();
        self.frames.clear();
        self.outer_depth = 0;
        let frame = info.frame as usize;
        if self.regs.len() < frame {
            self.regs.resize(frame, Val::UNDEFINED);
        }
        self.regs[..info.locals as usize].fill(Val::UNINIT);
        let fixed = info.params as usize - usize::from(info.rest);
        let count = match args {
            Params::Values(values) => values.len(),
            Params::Vals(vals) => vals.len(),
        };
        let mut params = Vec::with_capacity(count);
        for i in 0..count {
            params.push(match args {
                Params::Values(values) => self.import(program, &values[i], 0)?,
                Params::Vals(vals) => vals[i],
            });
        }
        for i in 0..fixed {
            self.regs[info.locals as usize + i] = params.get(i).copied().unwrap_or(Val::UNDEFINED);
        }
        if info.rest {
            let rest = params.get(fixed..).unwrap_or_default().to_vec();
            self.regs[info.locals as usize + fixed] = self.heap.new_array(rest.into_iter())?;
        }
        self.run_any(program, func, host, limits, 0)
    }

    /// Runs `func`, its frame at `base` with its arguments in place, in the interpreter
    /// this VM uses.
    fn run_any<H: Host>(&mut self, program: &Program, func: u32, host: &H, limits: Limits, base: usize) -> Result<Val, RunError> {
        let prev_host = self.active_host;
        let dyn_host: &dyn Host = host;
        // SAFETY: only dereferenced while this call (which borrows `host`) is running.
        self.active_host = Some(unsafe {
            std::mem::transmute::<*const (dyn Host + '_), *const (dyn Host + 'static)>(dyn_host as *const dyn Host)
        });
        let result = self.run_any_inner(program, func, host, limits, base);
        self.active_host = prev_host;
        result
    }

    fn run_any_inner<H: Host>(&mut self, program: &Program, func: u32, host: &H, limits: Limits, base: usize) -> Result<Val, RunError> {
        let prev_base = std::mem::replace(&mut self.entry_base, base);
        let prev_main = self.main_program;
        if program.func_base == 0 {
            self.main_program = Some(program as *const Program);
            if self.next_dynamic_func == 0 {
                self.next_dynamic_func = program.funcs.len() as u32;
            }
        }
        let result = if self.preview_functions.is_some() {
            // Route every preview call through the checked frame entry below.
            self.run::<_, false>(program, func, host, limits, base)
        } else if self.counting {
            self.run::<_, true>(program, func, host, limits, base)
        } else {
            #[cfg(feature = "threaded")]
            {
                threaded::run_threaded(self, program, func, host, limits, base)
            }

            #[cfg(not(feature = "threaded"))]
            {
                self.run::<_, false>(program, func, host, limits, base)
            }
        };
        self.entry_base = prev_base;
        self.main_program = prev_main;
        result
    }

    fn run_any_dyn(&mut self, program: &Program, func: u32, host: &dyn Host, limits: Limits, base: usize) -> Result<Val, RunError> {
        let prev_host = self.active_host;
        // SAFETY: as in `run_any`.
        self.active_host = Some(unsafe {
            std::mem::transmute::<*const (dyn Host + '_), *const (dyn Host + 'static)>(host as *const dyn Host)
        });
        let prev_base = std::mem::replace(&mut self.entry_base, base);
        let prev_main = self.main_program;
        if program.func_base == 0 {
            self.main_program = Some(program as *const Program);
            if self.next_dynamic_func == 0 {
                self.next_dynamic_func = program.funcs.len() as u32;
            }
        }
        let result = {
            #[cfg(feature = "threaded")]
            {
                threaded::run_threaded(self, program, func, host, limits, base)
            }
            #[cfg(not(feature = "threaded"))]
            {
                struct DynHost<'a>(&'a dyn Host);
                impl Host for DynHost<'_> {
                    fn resolve(&self, module: &str, name: &str) -> Option<u32> { self.0.resolve(module, name) }
                    fn call(&self, id: u32, cx: &mut Cx, args: &[JsValue]) -> Result<JsValue, Throw> { self.0.call(id, cx, args) }
                    fn is_async(&self, id: u32) -> bool { self.0.is_async(id) }
                    fn call_async(&self, id: u32, cx: &mut Cx, args: &[JsValue], slot: u32) -> Result<(), Throw> { self.0.call_async(id, cx, args, slot) }
                    fn interrupted(&self) -> bool { self.0.interrupted() }
                    fn add_native(&self, body: NativeFn) -> Option<u32> { self.0.add_native(body) }
                    fn native(&self, id: u32) -> Option<NativeFn> { self.0.native(id) }
                }
                self.run::<_, false>(program, func, &DynHost(host), limits, base)
            }
        };
        self.entry_base = prev_base;
        self.main_program = prev_main;
        self.active_host = prev_host;
        result
    }

    pub(crate) fn main_program_ref<'a>(&self, current: &'a Program) -> &'a Program {
        if current.func_base == 0 {
            current
        } else if let Some(ptr) = self.main_program {
            // SAFETY: `main_program` is set for the lifetime of the active `run_any`.
            unsafe { &*ptr }
        } else {
            current
        }
    }

    /// Resolves a global function id to its owning program pointer and local function index.
    fn resolve_foreign(&self, current: &Program, global_func: u32) -> Result<(*const Program, u32), RunError> {
        let main = self.main_program_ref(current);
        if (global_func as usize) < main.funcs.len() {
            return Ok((main as *const Program, global_func));
        }
        for prog in &self.dynamic_programs {
            if let Some(local) = prog.is_local_func(global_func) {
                return Ok((&**prog as *const Program, local));
            }
        }
        Err(RunError::InvalidOperation("function out of range"))
    }

    /// Calls a function belonging to a different `Program` (main <-> dynamic) with
    /// explicit argument values, returning its result or propagating JS throws via `HOST_THROW`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn call_foreign_values(
        &mut self,
        current: &Program,
        host: &dyn Host,
        limits: Limits,
        top: usize,
        global_func: u32,
        callee: Val,
        captures: Option<ClosureRec>,
        this: Val,
        values: &[Val],
    ) -> Result<Val, RunError> {
        if stacker::remaining_stack().is_some_and(|left| left < NEST_STACK) {
            return Err(RunError::CallLimit);
        }
        let (target_ptr, local_func) = self.resolve_foreign(current, global_func)?;
        // SAFETY: `target_ptr` points either to the live main `Program` or to a `Box<Program>`
        // inside `self.dynamic_programs`, which is append-only during a run and never moves its
        // boxed allocations.
        let mut target_ref: &Program = unsafe { &*target_ptr };
        let mut local_func = local_func;
        let compiled = self.compiled(target_ref, global_func)?;
        if compiled != global_func {
            let (moved, local) = self.resolve_foreign(current, compiled)?;
            // SAFETY: as above.
            (target_ref, local_func) = (unsafe { &*moved }, local);
        }
        let info = target_ref.funcs[local_func as usize].get();
        let base = top;
        let locals = info.locals as usize;
        let end = base + info.frame as usize;
        if self.regs.len() < end {
            let grown = end.max(self.regs.len() * 2);
            self.regs.resize(grown, Val::UNDEFINED);
        }
        self.regs[base..base + locals].fill(Val::UNINIT);
        if let Some(rec) = captures {
            let caps = self
                .heap
                .captures(rec)
                .ok_or(RunError::InvalidOperation("closure out of range"))?;
            for (i, &cell) in caps.iter().enumerate() {
                self.regs[base + i] = Val::cell(cell);
            }
        }
        let params = base + locals;
        let fixed = info.params as usize - usize::from(info.rest);
        for i in 0..fixed {
            self.regs[params + i] = values.get(i).copied().unwrap_or(Val::UNDEFINED).unhole();
        }
        if info.rest {
            let rest = values.get(fixed..).unwrap_or_default();
            self.regs[params + fixed] = self.heap.new_array(rest.iter().map(|v| v.unhole()))?;
        }
        let saved = Interrupted {
            frames: std::mem::take(&mut self.frames),
            handlers: std::mem::take(&mut self.handlers),
            outer_depth: self.outer_depth,
            task_floor: self.task_floor,
            this_arg: self.this_arg,
            callee: self.callee,
            resume_mode: self.resume_mode,
            fault_pc: self.fault_pc,
            operator_result: self.operator_result.take(),
            getter_result: self.getter_result.take(),
            pending: self.heap.pending.take(),
            uncaught_frames: std::mem::take(&mut self.uncaught_frames),
        };
        self.this_arg = this;
        if info.callee {
            self.callee = callee;
        }
        self.outer_depth += saved.frames.len() + 1;
        self.task_floor = self.heap.tasks.running.len();
        self.nesting += 1;
        // The frames above are this program's callers. The function making the foreign
        // call is the one running, so it has no frame yet: its call instruction is
        // `fault_pc` (the threaded handlers set it before they get here). Without it,
        // a stack captured in the other program never shows `eval` / `new Function` /
        // a required file.
        let mut outer_pcs = Vec::with_capacity(saved.frames.len() + 1);
        outer_pcs.push(self.fault_pc as u32);
        outer_pcs.extend(saved.frames.iter().rev().map(|f| f.ret_pc.saturating_sub(1)));
        self.saved_call_stacks.push((current as *const Program, outer_pcs));
        let result = self.run_any_dyn(target_ref, local_func, host, limits, base);
        self.saved_call_stacks.pop();
        self.nesting -= 1;
        self.frames = saved.frames;
        self.handlers = saved.handlers;
        self.outer_depth = saved.outer_depth;
        self.task_floor = saved.task_floor;
        self.this_arg = saved.this_arg;
        self.callee = saved.callee;
        self.resume_mode = saved.resume_mode;
        self.fault_pc = saved.fault_pc;
        self.operator_result = saved.operator_result;
        self.getter_result = saved.getter_result;
        self.heap.pending = saved.pending;
        self.uncaught_frames = saved.uncaught_frames;
        match result {
            Ok(val) => Ok(val),
            Err(error) if matches!(error.inner(), RunError::InvalidOperation(m) if *m == NESTED_THROW) => {
                let thrown = self.nested_thrown.take().unwrap_or(Val::UNDEFINED);
                self.thrown = Some(thrown);
                Err(RunError::InvalidOperation(HOST_THROW))
            }
            Err(error) => Err(error),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn call_foreign_args(
        &mut self,
        current: &Program,
        host: &dyn Host,
        limits: Limits,
        base: usize,
        top: usize,
        global_func: u32,
        callee: Val,
        captures: Option<ClosureRec>,
        this: Val,
        args: u32,
    ) -> Result<Val, RunError> {
        let argc = current.operands[args as usize] as usize;
        let argv = &current.operands[args as usize + 1..args as usize + 1 + argc];
        let values: Vec<Val> = argv.iter().map(|&slot| self.regs[base + slot as usize]).collect();
        self.call_foreign_values(current, host, limits, top, global_func, callee, captures, this, &values)
    }

    /// Calls host export `id` with `host_args`: its result, or for an async export a new
    /// promise (see [Host::call_async]). What it throws comes back as the error that
    /// throws it.
    pub(crate) fn host_call<H: Host>(
        &mut self,
        program: &Program,
        host: &H,
        id: u32,
        top: usize,
        limits: Limits,
    ) -> Result<Val, RunError> {
        let vals = std::mem::take(&mut self.host_args);
        let mut args = std::mem::take(&mut self.host_values);
        args.clear();
        let epoch = self.epoch;
        args.extend(vals.iter().map(|&val| JsValue { val, epoch }));
        let result = if id == NATIVE_LINK {
            self.native_call(program, host, &vals, limits, top)
        } else if host.is_async(id) {
            match self.heap.new_host_promise() {
                Ok((promise, slot)) => {
                    let mut cx = Cx {
                        vm: self,
                        program,
                        inside: Some(api::Inside { host, limits, top }),
                    };
                    match host.call_async(id, &mut cx, &args, slot) {
                        Ok(()) => Ok(promise),
                        Err(thrown) => {
                            self.heap.release_host_promise(slot);
                            Err(thrown)
                        }
                    }
                }
                Err(error) => Err(Throw::Vm(error)),
            }
        } else {
            let mut cx = Cx {
                vm: self,
                program,
                inside: Some(api::Inside { host, limits, top }),
            };
            host.call(id, &mut cx, &args).and_then(|value| cx.val(value))
        };
        self.host_args = vals;
        self.host_values = args;
        // The call's handles are spent.
        self.epoch = self.epoch.wrapping_add(1);
        result.map_err(|thrown| self.throw(thrown))
    }

    /// A call of a function with a native body: `vals` is `[callee, this, new.target,
    /// arguments]`, from `NATIVE`; the callee's one captured cell holds its body's id.
    fn native_call<H: Host>(
        &mut self,
        program: &Program,
        host: &H,
        vals: &[Val],
        limits: Limits,
        top: usize,
    ) -> Result<Val, Throw> {
        let broken = || Throw::Vm(RunError::InvalidOperation("a native function without its body"));
        let [callee, this, new_target, list] = vals[..] else {
            return Err(broken());
        };
        let V::Closure(index) = callee.unpack() else {
            return Err(broken());
        };
        let rec = self.heap.closure(index).ok_or_else(broken)?;
        let cell = *self.heap.captures(rec).and_then(|cells| cells.first()).ok_or_else(broken)?;
        let id = self.heap.cell_mut(cell).and_then(|value| value.as_num()).ok_or_else(broken)? as u32;
        let body = host.native(id).ok_or_else(broken)?;
        let V::Array(list) = list.unpack() else {
            return Err(broken());
        };
        let epoch = self.epoch;
        let args: Vec<JsValue> = self.heap.elements(list).iter().map(|&val| JsValue { val, epoch }).collect();
        let handle = |val| JsValue { val, epoch };
        let call = Invocation {
            callee: handle(callee),
            this: handle(this),
            new_target: handle(new_target),
            args: &args,
        };
        let mut cx = Cx {
            vm: self,
            program,
            inside: Some(api::Inside { host, limits, top }),
        };
        body(&mut cx, call).and_then(|value| cx.val(value))
    }

    /// The error that throws `thrown` where the host was called.
    fn throw(&mut self, thrown: Throw) -> RunError {
        match thrown {
            Throw::Error { kind, message } => RunError::Thrown { kind, message },
            Throw::Value(value) if value.epoch == self.epoch.wrapping_sub(1) || value.epoch == self.epoch => {
                self.thrown = Some(value.val);
                RunError::InvalidOperation(HOST_THROW)
            }
            Throw::Value(_) => RunError::InvalidOperation("a handle used after the scope that made it: root it to keep it"),
            Throw::Vm(error) => error,
        }
    }

    /// The host's access to the heap between runs: handles from it are good until
    /// JavaScript runs again.
    pub fn cx<'a>(&'a mut self, program: &'a Program) -> Cx<'a> {
        Cx {
            vm: self,
            program,
            inside: None,
        }
    }

    /// Calls `callee` with `this` and `args` from inside a host call, whose caller's frame
    /// ends at `top`: JavaScript runs in frames above it, and the host call goes on once
    /// the callee returns. What the callee returns, or (`Err`) what it throws, as
    /// JavaScript would see it; errors JavaScript cannot catch (limits, interrupts) end
    /// the call and the run.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn call_nested<H: Host>(
        &mut self,
        program: &Program,
        host: &H,
        limits: Limits,
        top: usize,
        callee: Val,
        this: Val,
        args: &[Val],
    ) -> Result<Result<Val, Val>, RunError> {
        if stacker::remaining_stack().is_some_and(|left| left < NEST_STACK) {
            let error = self.heap.error_value(program.pool(), ErrorKind::RangeError, "Maximum call stack size exceeded")?;
            return Ok(Err(error));
        }
        let main_prog = self.main_program_ref(program);
        let func = *main_prog
            .names
            .get(APPLY)
            .ok_or(RunError::InvalidOperation("a program without its apply function"))?;
        let info = main_prog.funcs[func as usize].get();
        let list = self.heap.new_array(args.iter().copied())?;
        // `APPLY(callee, this, list)`, in a frame above the caller's.
        let (base, locals) = (top, info.locals as usize);
        let end = base + info.frame as usize;
        if self.regs.len() < end {
            self.regs.resize(end, Val::UNDEFINED);
        }
        self.regs[base..base + locals].fill(Val::UNINIT);
        self.regs[base + locals..base + locals + 3].copy_from_slice(&[callee, this, list]);
        let saved = Interrupted {
            frames: std::mem::take(&mut self.frames),
            handlers: std::mem::take(&mut self.handlers),
            outer_depth: self.outer_depth,
            task_floor: self.task_floor,
            this_arg: self.this_arg,
            callee: self.callee,
            resume_mode: self.resume_mode,
            fault_pc: self.fault_pc,
            operator_result: self.operator_result.take(),
            getter_result: self.getter_result.take(),
            pending: self.heap.pending.take(),
            uncaught_frames: std::mem::take(&mut self.uncaught_frames),
        };
        // The interrupted frames count against the call depth.
        self.outer_depth += saved.frames.len() + 1;
        self.task_floor = self.heap.tasks.running.len();
        self.nesting += 1;
        // JavaScript runs: the host's handles are spent.
        self.epoch = self.epoch.wrapping_add(1);
        let result = self.run_any(main_prog, func, host, limits, base);
        self.nesting -= 1;
        self.frames = saved.frames;
        self.handlers = saved.handlers;
        self.outer_depth = saved.outer_depth;
        self.task_floor = saved.task_floor;
        self.this_arg = saved.this_arg;
        self.callee = saved.callee;
        self.resume_mode = saved.resume_mode;
        self.fault_pc = saved.fault_pc;
        self.operator_result = saved.operator_result;
        self.getter_result = saved.getter_result;
        self.heap.pending = saved.pending;
        self.uncaught_frames = saved.uncaught_frames;
        match result {
            Ok(value) => Ok(Ok(value)),
            Err(error) if matches!(error.inner(), RunError::InvalidOperation(message) if *message == NESTED_THROW) => {
                Ok(Err(self.nested_thrown.take().unwrap_or(Val::UNDEFINED)))
            }
            Err(error) => Err(error),
        }
    }

    /// Calls `function` with `this` and `args` in the heap the last [Vm::start] made,
    /// through the program's `apply` function (`vela_front::APPLY`). The result is a
    /// handle for the scope after the call; a throw no `catch` caught is the error.
    #[allow(clippy::too_many_arguments)]
    pub fn call_function(
        &mut self,
        program: &Program,
        apply: &str,
        function: JsValue,
        this: JsValue,
        args: &[JsValue],
        host: &impl Host,
        limits: Limits,
    ) -> Result<JsValue, RunError> {
        let stale = |value: &JsValue| value.epoch != self.epoch;
        if stale(&function) || stale(&this) || args.iter().any(stale) {
            return Err(RunError::InvalidOperation("a handle used after the scope that made it: root it to keep it"));
        }
        let list = self.heap.new_array(args.iter().map(|arg| arg.val))?;
        let vals = [function.val, this.val, list];
        let result = self.invoke(program, apply, Params::Vals(&vals), host, limits, false)?;
        Ok(JsValue {
            val: result,
            epoch: self.epoch,
        })
    }

    /// Settles host promise `slot` with what `settle` makes in the heap: fulfilled with
    /// its value, or rejected with what it throws. Runs no JavaScript.
    pub fn settle_with(
        &mut self,
        program: &Program,
        slot: u32,
        settle: impl FnOnce(&mut Cx<'_>) -> Result<JsValue, Throw>,
    ) -> Result<(), RunError> {
        let promise = self.heap.host_promise(slot);
        self.heap.release_host_promise(slot);
        let mut cx = self.cx(program);
        let outcome = settle(&mut cx).and_then(|value| cx.val(value));
        match outcome {
            Ok(value) => self.heap.promise_fulfill(promise, value),
            Err(Throw::Error { kind, message }) => {
                let reason = self.heap.error_value(program.pool(), kind.heap(), &message)?;
                self.heap.promise_reject(promise, reason);
            }
            Err(Throw::Value(value)) if value.epoch == self.epoch => self.heap.promise_reject(promise, value.val),
            Err(Throw::Value(_)) => {
                return Err(RunError::InvalidOperation("a handle used after the scope that made it: root it to keep it"));
            }
            Err(Throw::Vm(error)) => return Err(error),
        }
        Ok(())
    }

    /// More steps, when the ones a run took from the budget are spent: at most `FUEL`,
    /// so that an interrupt is noticed soon. Cold, so the interpreters' step counting
    /// stays a decrement and a branch.
    #[cold]
    #[inline(never)]
    pub(crate) fn refuel<H: Host>(&mut self, host: &H) -> Result<u64, RunError> {
        if host.interrupted() {
            return Err(RunError::Interrupted);
        }
        if self.budget == 0 {
            return Err(RunError::StepLimit);
        }
        // Nested interpreters reserve fuel until they return. A deep chain of
        // host callbacks must not tie up a whole FUEL block at each level.
        let block = if self.nesting == 0 { FUEL } else { 64 };
        let fuel = self.budget.min(block);
        self.budget -= fuel;
        Ok(fuel - 1)
    }

    fn import(&mut self, program: &Program, value: &Value, depth: usize) -> Result<Val, RunError> {
        Ok(match value {
            Value::Object(properties) => {
                if depth > MAX_DEPTH {
                    return Err(RunError::InvalidOperation("object nested too deeply"));
                }
                let object = self.heap.new_object(properties.len())?;
                for (name, value) in properties {
                    let value = self.import(program, value, depth + 1)?;
                    let name = self.heap.alloc_str(name)?;
                    let atom = self.heap.key(program.pool(), name)?;
                    self.heap.set(program.pool(), object, atom, value)?;
                }
                object
            }
            Value::Array(items) => {
                if depth > MAX_DEPTH {
                    return Err(RunError::InvalidOperation("array nested too deeply"));
                }
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    values.push(self.import(program, item, depth + 1)?);
                }
                self.heap.new_array(values.into_iter())?
            }
            Value::Undefined => Val::UNDEFINED,
            Value::Null => Val::NULL,
            Value::Boolean(b) => Val::bool(*b),
            Value::Number(n) => Val::num_canonical(*n),
            Value::BigInt(n) => self.heap.bigint(n.clone()),
            Value::String(units) => self.heap.alloc_str(units)?,
            Value::Function => {
                return Err(RunError::InvalidOperation(
                    "function values cannot cross executions",
                ));
            }
        })
    }

    fn export(&self, program: &Program, value: Val, depth: usize) -> Result<Value, RunError> {
        Ok(match value.unpack() {
            V::Object(index) => {
                if depth > MAX_DEPTH {
                    return Err(RunError::InvalidOperation("object nested too deeply or cyclic"));
                }
                let pool = program.pool();
                let mut properties = Vec::new();
                for (atom, value) in self.heap.properties(index) {
                    if self.heap.is_symbol_atom(atom) {
                        continue;
                    }
                    let name = self.heap.atoms.name(pool, atom).into();
                    properties.push((name, self.export(program, value, depth + 1)?));
                }
                Value::Object(properties)
            }
            V::Array(index) => {
                if depth > MAX_DEPTH {
                    return Err(RunError::InvalidOperation("object nested too deeply or cyclic"));
                }
                let items = self.heap.elements(index).iter();
                Value::Array(
                    items
                        .map(|&item| self.export(program, item, depth + 1))
                        .collect::<Result<_, _>>()?,
                )
            }
            V::Undefined | V::Uninit | V::Cell(_) => Value::Undefined,
            V::Null => Value::Null,
            V::Bool(b) => Value::Boolean(b),
            V::Num(n) => Value::Number(n),
            V::Str(s) => Value::String(units(program.pool(), &self.heap, s).into()),
            V::Fn(_) | V::Closure(_) => Value::Function,
            V::BigInt(_) => Value::BigInt(self.heap.big(value).map(|n| n.into_owned()).unwrap_or_default()),
            V::Symbol(_) => {
                return Err(RunError::InvalidOperation("a symbol cannot be passed to the host"));
            }
        })
    }

    /// Pushes a frame for `callee`. Arguments are read from the caller's frame at `base`.
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    fn enter(
        &mut self,
        program: &Program,
        callee: u32,
        function: Val,
        captures: Option<ClosureRec>,
        this: Val,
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
        if self.preview_functions.is_some_and(|end| callee as usize >= end) {
            return Err(RunError::InvalidOperation("preview would execute user code"));
        }
        let callee = self.compiled(program, callee)?;
        let Some(local) = program.is_local_func(callee) else {
            // A function of another program (code from `eval`/`Function`, or the main
            // program called from such code): run it to completion, as a nested call.
            let host = self.active_host.ok_or(RunError::InvalidOperation("function out of range"))?;
            // SAFETY: `active_host` is set for the duration of the enclosing `run_any`.
            let host: &dyn Host = unsafe { &*host };
            let val = self.call_foreign_args(
                program, host, *limits, base, top, callee, function, captures, this, args,
            )?;
            self.regs[base + dst as usize] = val;
            return Ok((base, top, ret_pc));
        };
        self.this_arg = this;
        let info = program.funcs[local as usize].get();
        if info.callee {
            self.callee = function;
        }
        let new_base = top;
        let new_top = new_base + info.frame as usize;
        if self.regs.len() < new_top {
            let grown = new_top.max(self.regs.len() * 2);
            self.regs.resize(grown, Val::UNDEFINED);
        }
        let locals = info.locals as usize;
        self.regs[new_base..new_base + locals].fill(Val::UNINIT);
        if let Some(rec) = captures {
            let caps = self
                .heap
                .captures(rec)
                .ok_or(RunError::InvalidOperation("closure out of range"))?;
            for (i, &cell) in caps.iter().enumerate() {
                self.regs[new_base + i] = Val::cell(cell);
            }
        }
        let argc = program.operands[args as usize] as usize;
        let argv = &program.operands[args as usize + 1..args as usize + 1 + argc];
        let params = new_base + locals;
        let fixed = info.params as usize - usize::from(info.rest);
        for i in 0..fixed {
            self.regs[params + i] = match argv.get(i) {
                Some(&slot) => self.regs[base + slot as usize],
                None => Val::UNDEFINED,
            };
        }
        if info.rest {
            let extra = argv.get(fixed..).unwrap_or_default();
            let regs = &self.regs;
            let rest = self
                .heap
                .new_array(extra.iter().map(|&slot| regs[base + slot as usize]))?;
            self.regs[params + fixed] = rest;
        }
        self.frames.push(Frame {
            ret_pc: ret_pc as u32,
            base: base as u32,
            top: top as u32,
            dst,
        });
        Ok((new_base, new_top, info.entry as usize))
    }

    /// Enters `callee` (a function, or a class's constructor) with receiver `this` and
    /// `values` as its arguments. `args` is an empty operand list for `enter`.
    #[allow(clippy::too_many_arguments)]
    fn enter_spread(
        &mut self,
        program: &Program,
        callee: Val,
        this: Val,
        values: &[Val],
        args: u32,
        base: usize,
        top: usize,
        ret_pc: usize,
        dst: u32,
        limits: &Limits,
    ) -> Result<(usize, usize, usize), RunError> {
        let callee = self.heap.constructor(callee).unwrap_or(callee);
        let (func, captures) = match callee.unpack() {
            V::Fn(func) => (func, None),
            V::Closure(index) => {
                let rec = self
                    .heap
                    .closure(index)
                    .ok_or(RunError::InvalidOperation("closure out of range"))?;
                (rec.func, Some(rec))
            }
            _ => return Err(RunError::InvalidOperation("value is not a function")),
        };
        let func = self.compiled(program, func)?;
        if program.is_local_func(func).is_none() {
            if self.frames.len() >= limits.call_depth {
                return Err(RunError::CallLimit);
            }
            let host = self.active_host.ok_or(RunError::InvalidOperation("function out of range"))?;
            // SAFETY: as in `enter`.
            let host: &dyn Host = unsafe { &*host };
            let values = values.to_vec();
            let val = self.call_foreign_values(
                program, host, *limits, top, func, callee, captures, this, &values,
            )?;
            self.regs[base + dst as usize] = val;
            return Ok((base, top, ret_pc));
        }
        let frame = self.enter(program, func, callee, captures, this, args, base, top, ret_pc, dst, limits)?;
        let local = program
            .is_local_func(func)
            .ok_or(RunError::InvalidOperation("function out of range"))?;
        let info = program.funcs[local as usize].get();
        let params = frame.0 + info.locals as usize;
        let fixed = info.params as usize - usize::from(info.rest);
        for (i, &value) in values.iter().take(fixed).enumerate() {
            self.regs[params + i] = value.unhole();
        }
        if info.rest {
            let rest = values.get(fixed..).unwrap_or_default();
            self.regs[params + fixed] = self.heap.new_array(rest.iter().map(|value| value.unhole()))?;
        }
        Ok(frame)
    }

    fn run<H: Host, const COUNT: bool>(
        &mut self,
        program: &Program,
        func: u32,
        host: &H,
        limits: Limits,
        base: usize,
    ) -> Result<Val, RunError> {
        let info = program.funcs[func as usize].get();
        let (mut pc, mut top) = self.resume_at.take().unwrap_or((info.entry as usize, base + info.frame as usize));
        let mut base = base;
        let mut steps = 0;
        let result = loop {
            match self.run_from::<_, COUNT, false>(
                program, host, limits, pc, base, top, &mut steps,
            ) {
                Ok(Exit::Return(val)) => break Ok(val),
                Ok(Exit::Handback { .. }) => unreachable!("HANDBACK is off"),
                Err(error) => match self.catch(program, error, &limits) {
                    Ok(resume) => (pc, base, top) = resume,
                    Err(error) => break Err(error),
                },
            }
        };
        // What the run took from the budget and did not spend goes back.
        self.budget += steps;
        result
    }

    /// Resumes at the innermost `catch` after an error the VM raised itself, which
    /// receives an Error object for it: the pc, base and top to continue from. Errors
    /// JavaScript cannot catch (limits, broken invariants) and errors outside any `try`
    /// end the call.
    pub(crate) fn catch(
        &mut self,
        program: &Program,
        error: RunError,
        limits: &Limits,
    ) -> Result<(usize, usize, usize), RunError> {
        if matches!(&error, RunError::InvalidOperation(message) if *message == NESTED_THROW) {
            return Err(error);
        }
        if let Some(call) = self.accessor_call(&error) {
            return self.resume_accessor(program, call, limits);
        }
        if matches!(&error, RunError::InvalidOperation(message) if *message == heap::SPREAD_GETTERS) {
            return self.spread_with_getters(program, limits);
        }
        if matches!(&error, RunError::InvalidOperation(message) if *message == HOST_THROW) {
            let value = self.thrown.take().unwrap_or(Val::UNDEFINED);
            return self.throw_value(program, value);
        }
        self.operator_result = None;
        self.getter_result = None;
        self.heap.pending = None;
        let error = self.detail(program, error);
        let mut frames = self.trace(program, self.fault_pc);
        let parsed = std::mem::take(&mut self.uncaught_frames);
        if frames.is_empty() && matches!(error, RunError::Uncaught { .. }) {
            frames = parsed;
        }
        let traced = |error: RunError, frames: Vec<StackFrame>| {
            if frames.is_empty() {
                error
            } else {
                RunError::Traced {
                    error: Box::new(error),
                    frames,
                }
            }
        };
        let Some(kind) = catchable(&error) else {
            return Err(traced(error, frames));
        };
        // Uncaught in a generator: it ends, and the error goes on where it was resumed.
        let handler = loop {
            if let Some(handler) = self.handlers.pop() {
                break Some(handler);
            }
            if self.leave_task().is_none() {
                // Out of a host's call into JavaScript: back to the host as an error
                // object, as a `catch` would see it.
                if self.nesting > 0 {
                    break None;
                }
                return Err(traced(error, frames));
            }
        };
        let message = match &error {
            RunError::Thrown { message, .. } => message.clone(),
            RunError::CallLimit => "Maximum call stack size exceeded".to_string(),
            error => error.to_string(),
        };
        let value = self.heap.error_value(program.pool(), kind, &message)?;
        // The header comes when `stack` is first read, as for any error.
        if !self.heap.set_stack_frames(program.pool(), value, &stack_text("", &frames))? {
            let header = format!("{}: {message}", kind.name());
            self.heap
                .set_named(program.pool(), value, "stack", &stack_text(&header, &frames))?;
        }
        let Some(handler) = handler else {
            self.nested_thrown = Some(value);
            return Err(RunError::InvalidOperation(NESTED_THROW));
        };
        self.frames.truncate(handler.frames as usize);
        let (base, top) = (handler.base as usize, handler.top as usize);
        self.regs[base + handler.slot as usize] = value;
        Ok((handler.pc as usize, base, top))
    }

    /// Throws `value`: continues at the innermost `catch`. A generator it leaves ends,
    /// and the throw goes on where it was resumed.
    fn throw_value(&mut self, program: &Program, value: Val) -> Result<(usize, usize, usize), RunError> {
        loop {
            if let Some(handler) = self.handlers.pop() {
                // Unwind to the frame that entered the `try`.
                self.frames.truncate(handler.frames as usize);
                let (base, top) = (handler.base as usize, handler.top as usize);
                self.regs[base + handler.slot as usize] = value;
                return Ok((handler.pc as usize, base, top));
            }
            if self.leave_task().is_none() {
                // Out of a host's call into JavaScript: back to the host, as it is.
                if self.nesting > 0 {
                    self.nested_thrown = Some(value);
                    return Err(RunError::InvalidOperation(NESTED_THROW));
                }
                self.heap.set_uncaught(value);
                let summary = self.heap.error_summary(program.pool(), value)?;
                // Where nothing on the stack says where it came from (a rejection), the
                // error's own `stack`, which Node prints.
                if summary.is_some() {
                    let stack = self.heap.stack_text(program.pool(), value)?;
                    self.uncaught_frames = stack.map(|stack| StackFrame::parse_stack(&stack)).unwrap_or_default();
                }
                return Err(match self.export(program, value, 0) {
                    Ok(value) => RunError::Uncaught { value, summary },
                    // Cyclic or deeply nested own properties (such as AssertionError.actual =
                    // Object.prototype) must not hide the error itself when we already have
                    // its summary.
                    Err(_) if summary.is_some() => RunError::Uncaught { value: Value::Undefined, summary },
                    Err(error) => error,
                });
            }
        }
    }

    /// Ends the running generator, whose frame returned or threw: back on the stack that
    /// resumed it. The resumption, as the frame a return goes back to; `None` when no
    /// generator is running.
    fn leave_task(&mut self) -> Option<Frame> {
        // Below the floor: generators a host call into JavaScript interrupted.
        if self.heap.tasks.running.len() <= self.task_floor {
            return None;
        }
        let index = self.heap.tasks.running.pop()?;
        let task = &mut self.heap.tasks.items[index as usize];
        std::mem::swap(&mut self.regs, &mut task.regs);
        std::mem::swap(&mut self.frames, &mut task.frames);
        std::mem::swap(&mut self.handlers, &mut task.handlers);
        self.outer_depth -= task.depth as usize;
        let resumer = task.resumer;
        self.heap.tasks.finish(index);
        (resumer.ret_pc != u32::MAX).then_some(resumer)
    }

    /// `suspend`: hands `value` to whoever resumed the running generator, or on its first
    /// suspension to its caller, moving its frame to a stack of its own. Where to go on.
    fn suspend(
        &mut self,
        program_base: u32,
        value: Val,
        dst: u16,
        pc: usize,
        base: usize,
        top: usize,
    ) -> Result<Option<(usize, usize, usize)>, RunError> {
        if self.frames.is_empty()
            && self.heap.tasks.running.len() > self.task_floor
            && let Some(index) = self.heap.tasks.running.pop()
        {
            // At the bottom of its own stack: swap back to the resumer's.
            let task = &mut self.heap.tasks.items[index as usize];
            std::mem::swap(&mut self.regs, &mut task.regs);
            std::mem::swap(&mut self.frames, &mut task.frames);
            std::mem::swap(&mut self.handlers, &mut task.handlers);
            self.outer_depth -= task.depth as usize;
            task.pc = pc as u32;
            task.dst = dst;
            task.top = top as u32;
            task.state = task::TaskState::Suspended;
            let resumer = task.resumer;
            if resumer.ret_pc == u32::MAX {
                return Ok(None);
            }
            let (base, top) = (resumer.base as usize, resumer.top as usize);
            self.regs[base + resumer.dst as usize] = value;
            return Ok(Some((resumer.ret_pc as usize, base, top)));
        }
        let frame = self.frames.pop();
        if frame.is_none() && self.nesting == 0 {
            return Err(RunError::InvalidOperation("the outermost function cannot suspend"));
        }
        let index = self
            .heap
            .new_task(value)
            .ok_or(RunError::InvalidOperation("a suspended frame needs a new object"))?;
        let task = &mut self.heap.tasks.items[index as usize];
        task.program_base = program_base;
        task.regs.extend_from_slice(&self.regs[base..top]);
        // Its `try` regions go with it, to the bottom of the new stack.
        let depth = self.frames.len();
        let first = self
            .handlers
            .iter()
            .rposition(|handler| frame.is_some() && handler.frames as usize <= depth)
            .map_or(0, |at| at + 1);
        task.handlers.extend(self.handlers.drain(first..).map(|handler| Catch {
            frames: 0,
            base: handler.base - base as u32,
            top: handler.top - base as u32,
            ..handler
        }));
        task.top = (top - base) as u32;
        task.pc = pc as u32;
        task.dst = dst;
        // A cross-program call has its caller on the outer interpreter stack.
        let Some(frame) = frame else { return Ok(None) };
        let (base, top) = (frame.base as usize, frame.top as usize);
        self.regs[base + frame.dst as usize] = value;
        Ok(Some((frame.ret_pc as usize, base, top)))
    }

    /// `resume` with operands `[generator, value, mode]` at `args`: runs the generator's
    /// frame on its own stack until it suspends, returns or throws. Anything else (not a
    /// generator, running, done, or ended before it started) goes to the prelude's
    /// `resumeGenerator`, which knows what JavaScript does then.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn resume_step(
        &mut self,
        program: &Program,
        args: u32,
        dst: u16,
        pc: usize,
        base: usize,
        top: usize,
        limits: &Limits,
    ) -> Result<(usize, usize, usize), RunError> {
        let at = args as usize;
        let reg = |slot: u32| self.regs.get(base + slot as usize).copied().unwrap_or(Val::UNDEFINED);
        let (generator, value, mode) = (reg(program.operands[at]), reg(program.operands[at + 1]), reg(program.operands[at + 2]));
        if self.frames.len() + self.outer_depth >= limits.call_depth {
            return Err(RunError::CallLimit);
        }
        let index = self.heap.task_of(generator);
        // An async function's task (its owner is its promise) resumes only in its own
        // modes, from `await`'s reaction: after a fulfillment (3) or a rejection (4). Its
        // first suspension is at an `await`, so `Start` is as good as `Suspended`. An
        // async generator's resumes from `await` too, and from its queue in modes 5, 6
        // and 7 (`next`, `throw`, `return`); a generator's only in 0, 1 and 2.
        let number = mode.as_num().unwrap_or(-1.0);
        let awaited = number == heap::RESUME_FULFILLED || number == heap::RESUME_REJECTED;
        let queued = (5.0..=7.0).contains(&number);
        let is_async = self.heap.is_promise(generator);
        let asynchronous = self.heap.is_async_generator_task(index);
        let allowed = match (is_async, asynchronous) {
            (true, _) => awaited,
            (false, true) => awaited || queued,
            (false, false) => !awaited && !queued,
        };
        let resumable = allowed
            && self
                .heap
                .tasks
                .items
                .get(index as usize)
                .is_some_and(|task| match task.state {
                    task::TaskState::Suspended => true,
                    // `return` or `throw` before the first `next` ends it without running it.
                    task::TaskState::Start => is_async || number == 0.0 || number == 5.0,
                    _ => false,
                });
        let mode = if awaited {
            Val::num(if number == heap::RESUME_REJECTED { 1.0 } else { 0.0 })
        } else if queued {
            Val::num(number - 5.0)
        } else {
            mode
        };
        if !resumable {
            let helper = self.heap.intrinsic(heap::RESUME_GENERATOR);
            let args = [generator, value, mode];
            // `enter_spread` gives (base, top, pc); `resume` gives (pc, base, top).
            let (base, top, pc) =
                self.enter_spread(program, helper, Val::UNDEFINED, &args, program.empty_args, base, top, pc, dst.into(), limits)?;
            return Ok((pc, base, top));
        }
        let owner = self.heap.tasks.items[index as usize].program_base;
        if owner == program.func_base {
            return self.resume(index, value, mode, dst, pc, base, top);
        }
        // A task outlives the call that created it. Its saved PC and handlers
        // refer to the original program, not the prelude resuming the promise.
        let target_ptr: *const Program = match self
            .dynamic_programs
            .iter()
            .find(|p| p.func_base == owner)
        {
            Some(p) => &**p as *const Program,
            None if owner == 0 => self.main_program_ref(program) as *const Program,
            None => return Err(RunError::InvalidOperation("missing task program")),
        };
        // SAFETY: `target_ptr` points to the live main `Program` or a `Box<Program>` in
        // `self.dynamic_programs`, which is append-only during the run.
        let target: &Program = unsafe { &*target_ptr };
        let host = self.active_host.ok_or(RunError::InvalidOperation("missing task host"))?;
        let saved_mode = self.resume_mode;
        let saved_pc = self.fault_pc;
        let (start, _, end) = self.resume(index, value, mode, dst, u32::MAX as usize, base, top)?;
        self.resume_at = Some((start, end));
        self.nesting += 1;
        // SAFETY: the active host outlives the enclosing interpreter invocation.
        let result = self.run_any_dyn(target, 0, unsafe { &*host }, *limits, 0);
        self.nesting -= 1;
        self.resume_mode = saved_mode;
        self.fault_pc = saved_pc;
        match result {
            Ok(result) => self.regs[base + dst as usize] = result,
            Err(error) if matches!(error.inner(), RunError::InvalidOperation(m) if *m == NESTED_THROW) => {
                self.thrown = self.nested_thrown.take();
                return Err(RunError::InvalidOperation(HOST_THROW));
            }
            Err(error) => return Err(error),
        }
        Ok((pc, base, top))
    }

    /// Runs task `index`, which is suspended, sending `value` with `mode`.
    #[allow(clippy::too_many_arguments)]
    fn resume(
        &mut self,
        index: u32,
        value: Val,
        mode: Val,
        dst: u16,
        pc: usize,
        base: usize,
        top: usize,
    ) -> Result<(usize, usize, usize), RunError> {
        let task = &mut self.heap.tasks.items[index as usize];
        task.resumer = Frame {
            ret_pc: pc as u32,
            base: base as u32,
            top: top as u32,
            dst: dst.into(),
        };
        std::mem::swap(&mut self.regs, &mut task.regs);
        std::mem::swap(&mut self.frames, &mut task.frames);
        std::mem::swap(&mut self.handlers, &mut task.handlers);
        let own_top = task.top as usize;
        task.top = top as u32;
        task.depth = (task.frames.len() + 1) as u32;
        self.outer_depth += task.depth as usize;
        task.state = task::TaskState::Running;
        let (resume_pc, slot) = (task.pc as usize, task.dst as usize);
        self.heap.tasks.running.push(index);
        self.regs[slot] = value;
        self.resume_mode = mode;
        Ok((resume_pc, 0, own_top))
    }

    /// When operator `insn` meets an object operand: the prelude function that applies
    /// it, its arguments (the operator's code and the operands), and the caller-relative
    /// slot for the result (the frame's last register for a fused compare-and-branch).
    pub(crate) fn object_operation(
        &self,
        insn: Insn,
        base: usize,
        top: usize,
    ) -> Option<(Val, [Val; 3], u32)> {
        let (code, a, b, dst) = operator_operands(insn)?;
        let reg = |slot: u16| self.regs.get(base + slot as usize).copied().unwrap_or(Val::UNDEFINED);
        let (a, b) = (reg(a), reg(b));
        let helper = self.heap.object_operator(a, b, code == LOOSE_EQ)?;
        let dst = dst.map_or((top - base - 1) as u32, u32::from);
        Some((helper, [Val::num(code), a, b], dst))
    }

    /// The getter or setter call a failed property access needs, when that is why it
    /// failed.
    pub(crate) fn accessor_call(&mut self, error: &RunError) -> Option<heap::Pending> {
        match error {
            RunError::InvalidOperation(message) if *message == heap::ACCESSOR_CALL => self.heap.pending.take(),
            _ => None,
        }
    }

    /// When the current instruction (at `fault_pc`) is an operator meeting an object
    /// operand: enters the prelude's `objectOperator` and gives the new frame. Out of
    /// line, so the `match` loop stays small.
    #[cold]
    #[inline(never)]
    fn enter_operator(
        &mut self,
        program: &Program,
        base: usize,
        top: usize,
        pc: usize,
        limits: &Limits,
    ) -> Result<Option<(usize, usize, usize)>, RunError> {
        let insn = program.code[self.fault_pc].get();
        let Some((helper, args, dst)) = self.object_operation(insn, base, top) else {
            return Ok(None);
        };
        self.enter_spread(program, helper, Val::UNDEFINED, &args, program.empty_args, base, top, pc, dst, limits)
            .map(Some)
    }

    /// A method call's callee on an inline cache miss: a getter's result when the call is
    /// back after one ran (see `catch`), or looked up and cached. Out of line, so the
    /// `match` loop stays small.
    #[cold]
    #[inline(never)]
    fn method_callee(&mut self, pool: Pool<'_>, site: usize, target: Val, here: usize, top: usize) -> Result<Val, RunError> {
        if let Some(callee) = self.take_getter_result(here, top) {
            return Ok(callee);
        }
        let (callee, ic) = self.heap.get(pool, target, self.sites[site].atom)?;
        if let Some(ic) = ic {
            self.cache(site, ic);
        }
        Ok(callee)
    }

    /// When a property access (the instruction at `fault_pc`) failed because it met a
    /// getter or setter: enters it, as if the instruction had made the call, and gives
    /// where to continue. A read or native's result lands in its register, a setter's in
    /// the frame's last one (unused), and a method call comes back to itself to make the
    /// call with the getter's result. The interpreters' fast paths never see accessors:
    /// they fail into `catch`, which comes here.
    fn resume_accessor(
        &mut self,
        program: &Program,
        call: heap::Pending,
        limits: &Limits,
    ) -> Result<(usize, usize, usize), RunError> {
        let here = self.fault_pc;
        let base = self.frames.last().map_or(self.entry_base, |frame| frame.top as usize);
        let frame = program.frame_at(here).unwrap_or(0) as usize;
        let top = base + frame;
        let scratch = (frame as u32).saturating_sub(1);
        let (dst, ret) = match program.code.get(here).map(Cell::get) {
            Some(
                Insn::GetProp { dst, .. }
                | Insn::GetIndex { dst, .. }
                | Insn::HasProp { dst, .. }
                | Insn::Native { dst, .. }
                | Insn::InstanceOf { dst, .. },
            ) => (u32::from(dst), here + 1),
            Some(Insn::SetProp { .. } | Insn::SetIndex { .. }) => (scratch, here + 1),
            Some(Insn::CallMethod { .. } | Insn::CallMethodSpread { .. }) => {
                self.getter_result = Some(here);
                (scratch, here)
            }
            _ => return Err(RunError::InvalidOperation(heap::ACCESSOR_CALL)),
        };
        let args = call.args();
        // `catch` gives (pc, base, top); `enter_spread` gives (base, top, pc).
        let (base, top, pc) =
            self.enter_spread(program, call.function, call.this, args, program.empty_args, base, top, ret, dst, limits)?;
        Ok((pc, base, top))
    }

    /// Enters the accessor `call` an instruction met, from the threaded handlers: its
    /// result goes to `dst` of the current frame (`base`..`top`), and the run goes on at
    /// `ret`. Gives (pc, base, top).
    #[allow(clippy::too_many_arguments)]
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    pub(crate) fn enter_accessor(
        &mut self,
        program: &Program,
        call: heap::Pending,
        dst: u32,
        ret: usize,
        base: usize,
        top: usize,
        limits: &Limits,
    ) -> Result<(usize, usize, usize), RunError> {
        let args = call.args();
        let (base, top, pc) =
            self.enter_spread(program, call.function, call.this, args, program.empty_args, base, top, ret, dst, limits)?;
        Ok((pc, base, top))
    }

    /// When object spread or rest (the `CopyProps` at `fault_pc`) met a getter: calls the
    /// prelude's `copyDataProperties(target, source, excluded)` instead, whose result
    /// (`target`) lands where the instruction's would. Getters run in key order, as in
    /// JavaScript.
    #[cold]
    #[inline(never)]
    fn spread_with_getters(&mut self, program: &Program, limits: &Limits) -> Result<(usize, usize, usize), RunError> {
        let here = self.fault_pc;
        let Some(Insn::CopyProps { dst, args }) = program.code.get(here).map(Cell::get) else {
            return Err(RunError::InvalidOperation(heap::SPREAD_GETTERS));
        };
        let base = self.frames.last().map_or(self.entry_base, |frame| frame.top as usize);
        let frame = program.frame_at(here).unwrap_or(0) as usize;
        let top = base + frame;
        let ops = &program.operands;
        let at = args as usize;
        let reg = |slot: u32| self.regs.get(base + slot as usize).copied().unwrap_or(Val::UNDEFINED);
        let (target, src) = (reg(ops[at]), reg(ops[at + 1]));
        let pool = program.pool();
        let excluded: Vec<u32> = ops[at + 3..at + 3 + ops[at + 2] as usize].to_vec();
        let mut names = Vec::with_capacity(excluded.len());
        for atom in excluded {
            let name = self.heap.atoms.name(pool, atom).to_vec();
            names.push(self.heap.alloc_str(&name)?);
        }
        let excluded = self.heap.new_array(names.into_iter())?;
        let helper = self.heap.intrinsics[heap::COPY_PROPERTIES];
        let args = [target, src, excluded];
        // `catch` gives (pc, base, top); `enter_spread` gives (base, top, pc).
        let (base, top, pc) = self.enter_spread(
            program,
            helper,
            Val::UNDEFINED,
            &args,
            program.empty_args,
            base,
            top,
            here + 1,
            u32::from(dst),
            limits,
        )?;
        Ok((pc, base, top))
    }

    /// Empties every inline cache, after an attribute change they may not see.
    #[cold]
    #[inline(never)]
    pub(crate) fn flush_caches(&mut self) {
        for &site in &self.filled {
            self.sites[site as usize].ic = heap::Ic::EMPTY;
        }
        self.filled.clear();
        self.heap.caches_stale = false;
    }

    /// Fills site `site`'s inline cache with `ic`, noting it for `flush_caches`.
    #[inline]
    pub(crate) fn cache(&mut self, site: usize, ic: heap::Ic) {
        if let Some(entry) = self.sites.get_mut(site) {
            if entry.ic.shape == heap::Ic::EMPTY.shape {
                self.filled.push(site as u32);
            }
            entry.ic = ic;
        }
    }

    /// The callee a getter gave the method call at `pc`, once.
    pub(crate) fn take_getter_result(&mut self, pc: usize, top: usize) -> Option<Val> {
        if self.getter_result != Some(pc) {
            return None;
        }
        self.getter_result = None;
        self.regs.get(top - 1).copied()
    }

    /// The result of the operator call a fused compare-and-branch at `pc` made, once.
    pub(crate) fn take_operator_result(&mut self, pc: usize, top: usize) -> Option<Val> {
        if self.operator_result != Some(pc) {
            return None;
        }
        self.operator_result = None;
        self.regs.get(top - 1).copied()
    }

    /// `error` told with what it was about, from the instruction that raised it and its
    /// operands: which property a read was after, what the called value was. Called while
    /// the failing frame is still the newest, so its registers are still there.
    fn detail(&mut self, program: &Program, error: RunError) -> RunError {
        let RunError::InvalidOperation(plain) = error else {
            return error;
        };
        let Some(message) = self.detail_message(program, plain) else {
            return error;
        };
        RunError::Detailed {
            error: plain,
            message,
        }
    }

    fn detail_message(&mut self, program: &Program, plain: &'static str) -> Option<String> {
        let insn = program.code.get(self.fault_pc)?.get();
        // Callee frames start at their caller's `top`.
        let base = self.frames.last().map_or(self.entry_base, |frame| frame.top as usize);
        let reg = |slot: u32| {
            self.regs
                .get(base + slot as usize)
                .copied()
                .unwrap_or(Val::UNDEFINED)
        };
        let ops = &program.operands;
        let op = |at: u32| ops.get(at as usize).copied().unwrap_or(0);
        // A dynamic program's site index is offset into `Vm::sites`. The main program's
        // sites are copied there at the start of the run, so the same table answers both.
        let site = |at: u32| {
            self.sites
                .get(at as usize)
                .copied()
                .or_else(|| program.sites.get(at as usize).copied())
        };
        let name = |site: load::Site| String::from_utf16_lossy(self.heap.atoms.name(program.pool(), site.atom));
        let show = |value: Val| self.describe(program, value);
        let message = match (plain, insn) {
            ("cannot read properties of undefined or null", Insn::GetProp { site: at, .. }) => {
                let site = site(at)?;
                let object = show(reg(site.obj.into()));
                format!("cannot read properties of {object} (reading '{}')", name(site))
            }
            ("cannot read properties of undefined or null", Insn::CallMethod { args, .. }) => {
                let site = site(op(args))?;
                let object = show(reg(site.obj.into()));
                format!("cannot read properties of {object} (reading '{}')", name(site))
            }
            ("cannot read properties of undefined or null", Insn::GetIndex { obj, key, .. }) => {
                let (object, key) = (show(reg(obj.into())), show(reg(key.into())));
                format!("cannot read properties of {object} (reading {key})")
            }
            ("cannot set properties of undefined or null", Insn::SetProp { site: at, .. }) => {
                let site = site(at)?;
                let object = show(reg(site.obj.into()));
                format!("cannot set properties of {object} (setting '{}')", name(site))
            }
            ("cannot set properties of undefined or null", Insn::SetIndex { obj, key, .. }) => {
                let (object, key) = (show(reg(obj.into())), show(reg(key.into())));
                format!("cannot set properties of {object} (setting {key})")
            }
            (
                "value is not a function",
                Insn::CallValue { args, .. }
                | Insn::CallThis { args, .. }
                | Insn::CallSpread { args, .. },
            ) => format!("{} is not a function", show(reg(op(args)))),
            ("value is not a function", Insn::CallMethod { args, .. }) => {
                let found = site(op(args))?;
                let object = show(reg(found.obj.into()));
                format!("{object} has no method '{}'", name(found))
            }
            (
                "unsupported array method" | "unsupported string method",
                Insn::CallMethod { args, .. },
            ) => {
                let site = site(op(args))?;
                let object = show(reg(site.obj.into()));
                format!("{object} has no method '{}'", name(site))
            }
            (
                "local variable read before initialization",
                Insn::GetLocal { slot, .. } | Insn::GetCell { slot, .. },
            )
            | (
                "invalid initialization or assignment to a local",
                Insn::SetLocal { slot, .. } | Insn::SetCell { slot, .. },
            ) => {
                let name = program.local_name(self.fault_pc, slot)?;
                format!("cannot access '{name}' before initialization")
            }
            ("value is not a constructor", Insn::NewObjectProto { callee, .. }) if callee != load::NO_CALLEE => {
                format!("{} is not a constructor", show(reg(callee.into())))
            }
            ("value is not iterable", Insn::IterLen { src, .. } | Insn::ArrayExtend { src, .. }) => {
                format!("{} is not iterable", show(reg(src.into())))
            }
            _ => return None,
        };
        Some(message)
    }


    /// `value` in an error message: `undefined`, `5`, `"text"`, `an object`.
    fn describe(&self, program: &Program, value: Val) -> String {
        match value.unpack() {
            V::Undefined | V::Uninit => "undefined".into(),
            V::Null => "null".into(),
            V::Bool(b) => b.to_string(),
            V::Num(n) => {
                let mut text = Vec::new();
                number_units(n, &mut text);
                String::from_utf16_lossy(&text)
            }
            V::Str(s) => {
                let text = String::from_utf16_lossy(units(program.pool(), &self.heap, s));
                let short: String = text.chars().take(24).collect();
                let more = if short.len() < text.len() { "..." } else { "" };
                format!("{short:?}{more}")
            }
            V::Fn(_) | V::Closure(_) => "a function".into(),
            V::Object(_) if self.heap.constructor(value).is_some() => "a class".into(),
            V::Object(_) | V::Cell(_) => "an object".into(),
            V::Array(_) => "an array".into(),
            V::Symbol(_) => "a symbol".into(),
            V::BigInt(_) => "a BigInt".into(),
        }
    }

    /// The JavaScript stack at `pc`: its frame, then each caller's call site. Frames of
    /// the prelude are left out.
    fn trace(&mut self, program: &Program, pc: usize) -> Vec<StackFrame> {
        let callers = self.frames.iter().rev().map(|frame| (frame.ret_pc as usize).saturating_sub(1));
        let mut frames: Vec<StackFrame> = std::iter::once(pc)
            .chain(callers)
            .filter_map(|pc| program.frame(pc))
            .take(TRACE_FRAMES)
            .collect();
        if frames.len() < TRACE_FRAMES {
            for &(prog_ptr, ref pcs) in self.saved_call_stacks.iter().rev() {
                // SAFETY: `prog_ptr` is pushed by `call_foreign_values` while that `Program`
                // is alive on the call stack and popped before it returns.
                let outer = unsafe { &*prog_ptr };
                for &outer_pc in pcs {
                    if frames.len() >= TRACE_FRAMES {
                        break;
                    }
                    if let Some(frame) = outer.frame(outer_pc as usize) {
                        frames.push(frame);
                    }
                }
                if frames.len() >= TRACE_FRAMES {
                    break;
                }
            }
        }
        self.async_frames(program, &mut frames);
        frames
    }

    /// The async part of a stack trace, as V8 gives it: from the promise of the async
    /// function the running job resumed (or of the reaction it runs), each pending
    /// promise's one reaction, while it leads on: an `await` (`at async f`, where it
    /// waits), `Promise.all` and its kin (`at async Promise.all (index 0)`), or a
    /// reaction that passes the outcome on.
    fn async_frames(&mut self, program: &Program, frames: &mut Vec<StackFrame>) {
        let pool = program.pool();
        let Some(mut promise) = self.heap.async_trace_start(pool) else {
            return;
        };
        // A chain cannot loop (a promise resolved with itself rejects), but a bound keeps
        // a bug from hanging the trace.
        for _ in 0..10_000 {
            if frames.len() >= TRACE_FRAMES {
                return;
            }
            let Some(step) = self.heap.async_trace_step(pool, promise) else {
                return;
            };
            promise = match step {
                heap::AsyncStep::Await { pc, next } => {
                    if let Some(mut frame) = program.frame((pc as usize).saturating_sub(1)) {
                        frame.function = format!("async {}", frame.function);
                        frames.push(frame);
                    }
                    match next {
                        Some(next) => next,
                        None => return,
                    }
                }
                heap::AsyncStep::Executing { next } | heap::AsyncStep::Forward { next } => next,
                heap::AsyncStep::Combination { which, index, next } => {
                    let name = ["all", "allSettled", "any"].get(which as usize).copied().unwrap_or("all");
                    frames.push(StackFrame {
                        function: format!("async Promise.{name}"),
                        file: format!("index {index}"),
                        line: 0,
                        column: 0,
                        len: 0,
                    });
                    next
                }
            };
        }
    }

    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    fn run_from<H: Host, const COUNT: bool, const HANDBACK: bool>(
        &mut self,
        program: &Program,
        host: &H,
        limits: Limits,
        mut pc: usize,
        mut base: usize,
        mut top: usize,
        steps: &mut u64,
    ) -> Result<Exit, RunError> {
        let code = &program.code[..];
        let pool = program.pool();

        macro_rules! r {
            ($slot:expr) => {
                self.regs[base + $slot as usize]
            };
        }
        macro_rules! tick {
            () => {
                *steps = match steps.checked_sub(1) {
                    Some(left) => left,
                    None => self.refuel(host)?,
                }
            };
        }
        macro_rules! arith {
            ($dst:expr, $a:expr, $b:expr, $op:tt, $arith:expr) => {{
                let (a, b) = (r!($a), r!($b));
                r!($dst) = match (a.unpack(), b.unpack()) {
                    (V::Num(a), V::Num(b)) => Val::num(a $op b),
                    _ => {
                        objects!();
                        self.heap.operate(pool, $arith, a, b)?
                    }
                };
            }};
        }
        // An operator meeting an object operand: the prelude converts it and applies the
        // operator, in a call whose result lands where the instruction's would.
        macro_rules! objects {
            () => {
                if let Some(frame) = self.enter_operator(program, base, top, pc, &limits)? {
                    tick!();
                    (base, top, pc) = frame;
                    continue;
                }
            };
        }
        macro_rules! nums {
            ($a:expr, $b:expr) => {
                match (r!($a).as_num(), r!($b).as_num()) {
                    (Some(a), Some(b)) => (a, b),
                    _ => return Err(type_violation()),
                }
            };
        }
        macro_rules! less {
            ($a:expr, $b:expr) => {{
                let (a, b) = (r!($a), r!($b));
                match (a.as_num(), b.as_num()) {
                    (Some(a), Some(b)) => a < b,
                    _ => value::less(pool, &self.heap, a, b, false)?,
                }
            }};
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
            // Between instructions every value is in a register: a safe point.
            if self.heap.due() {
                self.heap.collect(&self.regs[..top], limits.heap_bytes)?;
            }
            #[cfg(feature = "threaded")]
            if HANDBACK && threaded::THREADED[code[pc].get().tag() as usize] {
                return Ok(Exit::Handback { pc, base, top });
            }

            // Taken each time: a call may have loaded code, and its operands with it.
            let ops = &program.operands[..];
            let insn = code[pc].get();
            // Jump offsets count from the instruction itself.
            let here = pc;
            self.fault_pc = here;
            pc += 1;
            count!(instructions);
            match insn {
                // First run of a function read lazily: its code, then it.
                Insn::Undecoded { func } => {
                    program.read_function(func)?;
                    pc = here;
                }
                Insn::Undef { dst } => r!(dst) = Val::UNDEFINED,
                Insn::Null { dst } => r!(dst) = Val::NULL,
                Insn::Bool { dst, value } => r!(dst) = Val::bool(value),
                Insn::Num { dst, value } => r!(dst) = Val::num(program.nums[value as usize]),
                Insn::Str { dst, value } => {
                    r!(dst) = if !program.dyn_strs.is_empty() {
                        program.dyn_strs[value as usize]
                    } else {
                        Val::str(value)
                    };
                }
                Insn::Fn { dst, func } => r!(dst) = Val::function(func),
                Insn::Move { dst, src } => r!(dst) = r!(src),
                Insn::Add { dst, a, b } => {
                    count!(generic_ops);
                    let (a, b) = (r!(a), r!(b));
                    if !(a.is_num() && b.is_num()) {
                        objects!();
                    }
                    r!(dst) = match (a.unpack(), b.unpack()) {
                        (V::Num(x), V::Num(y)) => Val::num(x + y),
                        // An object converts to a string first, so it concatenates too.
                        (V::Str(_) | V::Object(_) | V::Array(_), _)
                        | (_, V::Str(_) | V::Object(_) | V::Array(_)) => {
                            self.heap.concat(pool, a, b)?
                        }
                        _ => self.heap.operate(pool, Arith::Add, a, b)?,
                    }
                }
                Insn::AddNum { dst, a, b } => {
                    count!(typed_ops);
                    let (a, b) = nums!(a, b);
                    r!(dst) = Val::num(a + b);
                }
                Insn::SubNum { dst, a, b } => {
                    count!(typed_ops);
                    let (a, b) = nums!(a, b);
                    r!(dst) = Val::num(a - b);
                }
                Insn::MulNum { dst, a, b } => {
                    count!(typed_ops);
                    let (a, b) = nums!(a, b);
                    r!(dst) = Val::num(a * b);
                }
                Insn::DivNum { dst, a, b } => {
                    count!(typed_ops);
                    let (a, b) = nums!(a, b);
                    r!(dst) = Val::num(a / b);
                }
                Insn::LessNum { dst, a, b } => {
                    count!(typed_ops);
                    let (a, b) = nums!(a, b);
                    r!(dst) = Val::bool(a < b);
                }
                Insn::NegNum { dst, src } => {
                    count!(typed_ops);
                    let Some(n) = r!(src).as_num() else {
                        return Err(type_violation());
                    };
                    r!(dst) = Val::num(-n);
                }
                Insn::AddStr { dst, a, b } => {
                    count!(typed_ops);
                    r!(dst) = self.heap.concat(pool, r!(a), r!(b))?;
                }
                Insn::Sub { dst, a, b } => {
                    count!(generic_ops);
                    arith!(dst, a, b, -, Arith::Sub)
                }
                Insn::Mul { dst, a, b } => {
                    count!(generic_ops);
                    arith!(dst, a, b, *, Arith::Mul)
                }
                Insn::Div { dst, a, b } => {
                    count!(generic_ops);
                    arith!(dst, a, b, /, Arith::Div)
                }
                Insn::Less { dst, a, b } => {
                    count!(generic_ops);
                    if !(r!(a).is_num() && r!(b).is_num()) {
                        objects!();
                    }
                    r!(dst) = Val::bool(less!(a, b));
                }
                Insn::Greater { dst, a, b } => {
                    count!(generic_ops);
                    if !(r!(a).is_num() && r!(b).is_num()) {
                        objects!();
                    }
                    r!(dst) = Val::bool(less!(b, a));
                }
                Insn::Neg { dst, src } => {
                    count!(generic_ops);
                    if !r!(src).is_num() {
                        objects!();
                    }
                    let value = r!(src);
                    r!(dst) = match value.as_num() {
                        Some(n) => Val::num(-n),
                        None => self.heap.operate(pool, Arith::Neg, value, value)?,
                    };
                }
                Insn::Truthy { dst, src } => {
                    count!(generic_ops);
                    r!(dst) = Val::bool(r!(src).truthy());
                }
                Insn::Not { dst, src } => {
                    count!(generic_ops);
                    r!(dst) = Val::bool(!r!(src).truthy());
                }
                Insn::TypeOf { dst, src } => {
                    count!(generic_ops);
                    let value = r!(src);
                    // A class is an object that is `"function"`.
                    let name = if self.heap.constructor(value).is_some() {
                        5
                    } else {
                        type_index(value) as u32
                    };
                    r!(dst) = Val::str(value::TYPE_NAME_IDS + name);
                }
                Insn::LessEq { dst, a, b } => {
                    count!(generic_ops);
                    if !(r!(a).is_num() && r!(b).is_num()) {
                        objects!();
                    }
                    r!(dst) = Val::bool(less_eq(pool, &self.heap, r!(a), r!(b))?);
                }
                Insn::GreaterEq { dst, a, b } => {
                    count!(generic_ops);
                    if !(r!(a).is_num() && r!(b).is_num()) {
                        objects!();
                    }
                    r!(dst) = Val::bool(less_eq(pool, &self.heap, r!(b), r!(a))?);
                }
                Insn::LessEqNum { dst, a, b } => {
                    count!(typed_ops);
                    let (a, b) = nums!(a, b);
                    r!(dst) = Val::bool(a <= b);
                }
                Insn::Rem { dst, a, b } => {
                    count!(generic_ops);
                    arith!(dst, a, b, %, Arith::Rem)
                }
                Insn::RemNum { dst, a, b } => {
                    count!(typed_ops);
                    let (a, b) = nums!(a, b);
                    r!(dst) = Val::num(a % b);
                }
                Insn::BitNot { dst, src } => {
                    count!(generic_ops);
                    if !r!(src).is_num() {
                        objects!();
                    }
                    let value = r!(src);
                    r!(dst) = match value.as_num() {
                        Some(n) => Val::num(f64::from(!value::to_int32(n))),
                        None => self.heap.operate(pool, Arith::BitNot, value, value)?,
                    };
                }
                Insn::ToNumber { dst, src }
                | Insn::ToNumeric { dst, src }
                | Insn::Inc { dst, src }
                | Insn::Dec { dst, src } => {
                    count!(generic_ops);
                    let value = r!(src);
                    if !value.is_num() {
                        objects!();
                    }
                    let op = match insn {
                        Insn::ToNumber { .. } => Arith::ToNumber,
                        Insn::ToNumeric { .. } => Arith::ToNumeric,
                        Insn::Inc { .. } => Arith::Inc,
                        _ => Arith::Dec,
                    };
                    r!(dst) = match value.as_num() {
                        Some(n) => Val::num(op.number(n, 0.0)),
                        None => self.heap.operate(pool, op, value, value)?,
                    };
                }
                Insn::BigInt { dst, value } => {
                    let n = program.bigints[value as usize].clone();
                    r!(dst) = self.heap.bigint(n);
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
                    if !(r!(a).is_num() && r!(b).is_num()) {
                        objects!();
                    }
                    let (a, b) = (r!(a), r!(b));
                    r!(dst) = match (a.as_num(), b.as_num()) {
                        (Some(x), Some(y)) => Val::num(value::numeric(op, x, y)),
                        _ => self.heap.operate(pool, Arith::of(op), a, b)?,
                    };
                }
                Insn::StrictEq { dst, a, b } => {
                    count!(generic_ops);
                    r!(dst) = Val::bool(strict_eq(pool, &self.heap, r!(a), r!(b)));
                }
                Insn::LooseEq { dst, a, b } => {
                    count!(generic_ops);
                    if !(r!(a).is_num() && r!(b).is_num()) {
                        objects!();
                    }
                    r!(dst) = Val::bool(loose_eq(pool, &self.heap, r!(a), r!(b))?);
                }
                Insn::Clear { slot } => r!(slot) = Val::UNINIT,
                Insn::InitLocal { slot, src } => {
                    if r!(slot) != Val::UNINIT {
                        return Err(RunError::InvalidOperation(
                            "invalid initialization or assignment to a local",
                        ));
                    }
                    r!(slot) = r!(src);
                }
                Insn::SetLocal { slot, src } => {
                    if r!(slot) == Val::UNINIT {
                        return Err(RunError::InvalidOperation(
                            "invalid initialization or assignment to a local",
                        ));
                    }
                    r!(slot) = r!(src);
                }
                Insn::GetLocal { dst, slot } => {
                    let value = r!(slot);
                    if value == Val::UNINIT {
                        return Err(RunError::InvalidOperation(
                            "local variable read before initialization",
                        ));
                    }
                    r!(dst) = value;
                }
                Insn::NewCell { slot } => r!(slot) = self.heap.new_cell(),
                Insn::InitCell { slot, src } | Insn::SetCell { slot, src } => {
                    let V::Cell(cell) = r!(slot).unpack() else {
                        return Err(RunError::InvalidOperation(
                            "local slot used before declaration",
                        ));
                    };
                    let value = self.regs[base + src as usize];
                    let Some(entry) = self.heap.cell_mut(cell) else {
                        return Err(RunError::InvalidOperation("cell out of range"));
                    };
                    if matches!(insn, Insn::InitCell { .. }) != (*entry == Val::UNINIT) {
                        return Err(RunError::InvalidOperation(
                            "invalid initialization or assignment to a local",
                        ));
                    }
                    *entry = value;
                }
                Insn::InitGlobal { src, cell } | Insn::SetGlobal { src, cell } => {
                    let value = r!(src);
                    let Some(entry) = self.heap.cell_mut(cell) else {
                        return Err(RunError::InvalidOperation("global out of range"));
                    };
                    if matches!(insn, Insn::InitGlobal { .. }) != (*entry == Val::UNINIT) {
                        return Err(RunError::InvalidOperation(
                            "invalid initialization or assignment to a global",
                        ));
                    }
                    *entry = value;
                }
                Insn::GetGlobal { dst, cell } => {
                    let value = match self.heap.cell_mut(cell) {
                        Some(value) if *value == Val::UNINIT => {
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
                    let V::Cell(cell) = r!(slot).unpack() else {
                        return Err(RunError::InvalidOperation(
                            "local slot used before declaration",
                        ));
                    };
                    let Some(&mut value) = self.heap.cell_mut(cell) else {
                        return Err(RunError::InvalidOperation("cell out of range"));
                    };
                    if value == Val::UNINIT {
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
                    let mut cells = std::mem::take(&mut self.scratch);
                    cells.clear();
                    for &slot in &ops[caps as usize + 1..caps as usize + 1 + len as usize] {
                        let V::Cell(cell) = r!(slot).unpack() else {
                            return Err(RunError::InvalidOperation(
                                "local slot used before declaration",
                            ));
                        };
                        cells.push(cell);
                    }
                    let closure = self.heap.new_closure(func, &cells);
                    self.scratch = cells;
                    r!(dst) = closure?;
                }
                Insn::Call { dst, args } => {
                    tick!();
                    count!(calls);
                    // `[func, len, slots...]`
                    let func = ops[args as usize];
                    (base, top, pc) = self.enter(
                        program,
                        func,
                        Val::function(func),
                        None,
                        Val::UNDEFINED,
                        args + 1,
                        base,
                        top,
                        pc,
                        dst.into(),
                        &limits,
                    )?;
                }
                Insn::CallValue { dst, args } => {
                    // `[callee, len, slots...]`
                    let callee = ops[args as usize];
                    let args = args + 1;
                    tick!();
                    count!(calls);
                    // A class called without `new`: a `TypeError`, but for the built-in
                    // classes that allow it (`String(x)`, `Error(message)`).
                    let value = r!(callee);
                    let class = self.heap.constructor(value);
                    if class.is_some() {
                        match self.heap.class_call(value) {
                            None => {
                                return Err(RunError::InvalidOperation(
                                    "class constructor called without new",
                                ));
                            }
                            Some(ClassCall::Construct) => {
                                let at = args as usize;
                                let mut values = vec![value];
                                for &slot in &ops[at + 1..at + 1 + ops[at] as usize] {
                                    values.push(r!(slot));
                                }
                                let helper = self.heap.intrinsics[heap::CONSTRUCT];
                                (base, top, pc) = self.enter_spread(
                                    program,
                                    helper,
                                    Val::UNDEFINED,
                                    &values,
                                    program.empty_args,
                                    base,
                                    top,
                                    pc,
                                    dst.into(),
                                    &limits,
                                )?;
                                continue;
                            }
                            Some(ClassCall::Constructor) => {}
                        }
                    }
                    let (func, captures) = match class.unwrap_or(value).unpack() {
                        V::Fn(func) => (func, None),
                        V::Closure(index) => {
                            let rec = self
                                .heap
                                .closure(index)
                                .ok_or(RunError::InvalidOperation("closure out of range"))?;
                            (rec.func, Some(rec))
                        }
                        _ => return Err(RunError::InvalidOperation("value is not a function")),
                    };
                    (base, top, pc) = self.enter(
                        program,
                        func,
                        class.unwrap_or(value),
                        captures,
                        Val::UNDEFINED,
                        args,
                        base,
                        top,
                        pc,
                        dst.into(),
                        &limits,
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
                        let (module, export) = &program.imports[(import - program.import_base) as usize];
                        RunError::Host {
                            module: module.clone(),
                            export: export.clone(),
                            message,
                        }
                    };
                    let Some(id) = self.links[import as usize] else {
                        return Err(host_error("unknown host export".into()));
                    };
                    r!(dst) = self.host_call(program, host, id, top, limits)?;
                }
                Insn::NewObject { dst } => r!(dst) = self.heap.new_object(0)?,
                Insn::GetProp { dst, site: index } => {
                    let site = self.sites[index as usize];
                    let target = r!(site.obj);
                    r!(dst) = match self.heap.get_cached(target, site.ic) {
                        Some(value) => value,
                        None => {
                            let (value, ic) = self.heap.get(pool, target, site.atom)?;
                            if let Some(ic) = ic {
                                self.cache(index as usize, ic);
                            }
                            value
                        }
                    };
                }
                Insn::SetProp { src, site: index } => {
                    let site = self.sites[index as usize];
                    let (target, value) = (r!(site.obj), r!(src));
                    if self.heap.set_cached(target, site.ic, value).is_none() {
                        let ic = self.heap.set(pool, target, site.atom, value)?;
                        self.cache(index as usize, ic);
                    }
                }
                Insn::GetIndex { dst, obj, key } => {
                    r!(dst) = self.heap.get_index(pool, r!(obj), r!(key))?;
                }
                Insn::SetIndex { obj, key, src } => {
                    self.heap.set_index(pool, r!(obj), r!(key), r!(src))?;
                }
                Insn::HasProp { dst, key, obj } => {
                    let atom = self.heap.key(pool, r!(key))?;
                    r!(dst) = Val::bool(self.heap.has(pool, r!(obj), atom)?);
                }
                Insn::NewArray { dst, items } => {
                    // `[len, slots...]`
                    let len = ops[items as usize] as usize;
                    let slots = &ops[items as usize + 1..items as usize + 1 + len];
                    let regs = &self.regs;
                    r!(dst) = self
                        .heap
                        .new_array(slots.iter().map(|&slot| regs[base + slot as usize]))?;
                }
                Insn::IterLen { dst, src } => {
                    r!(dst) = Val::num(self.heap.iter_len(pool, r!(src))?);
                }
                Insn::CallMethod { dst, args } => {
                    // `[site, len, slots...]`
                    let index = ops[args as usize] as usize;
                    let args = args + 1;
                    let site = self.sites[index];
                    let target = r!(site.obj);
                    let argc = ops[args as usize] as usize;
                    self.native_args.clear();
                    for &slot in &ops[args as usize + 1..args as usize + 1 + argc] {
                        self.native_args.push(self.regs[base + slot as usize]);
                    }
                    let builtin =
                        self.heap
                            .call_builtin(pool, target, site.atom, &self.native_args)?;
                    if let Some(value) = builtin {
                        r!(dst) = value;
                    } else {
                        let callee = match self.heap.get_cached(target, site.ic) {
                            Some(value) => value,
                            None => self.method_callee(pool, index, target, here, top)?,
                        };
                        tick!();
                        count!(calls);
                        let is_class_call = matches!(self.heap.class_call(callee), Some(ClassCall::Constructor));
                        let callee = if is_class_call {
                            self.heap.constructor(callee).unwrap_or(callee)
                        } else {
                            callee
                        };
                        let (func, captures) = match callee.unpack() {
                            V::Fn(func) => (func, None),
                            V::Closure(index) => {
                                let rec = self
                                    .heap
                                    .closure(index)
                                    .ok_or(RunError::InvalidOperation("closure out of range"))?;
                                (rec.func, Some(rec))
                            }
                            _ => return Err(RunError::InvalidOperation("value is not a function")),
                        };
                        (base, top, pc) = self.enter(
                            program,
                            func,
                            callee,
                            captures,
                            if is_class_call { Val::UNDEFINED } else { target },
                            args,
                            base,
                            top,
                            pc,
                            dst.into(),
                            &limits,
                        )?;
                    }
                }
                Insn::CallThis { dst, args } => {
                    // `[callee, this, len, slots...]`
                    let callee = r!(ops[args as usize]);
                    let this = r!(ops[args as usize + 1]);
                    tick!();
                    count!(calls);
                    // `new` and `super()` armed this receiver. `Error.call(this)` did not:
                    // `Error()` makes a new error and leaves `this` alone.
                    let armed = self.heap.take_construct_receiver(this);
                    if !armed && self.heap.class_call(callee) == Some(ClassCall::Construct) {
                        let at = args as usize + 2;
                        let mut values = vec![callee];
                        for &slot in &ops[at + 1..at + 1 + ops[at] as usize] {
                            values.push(r!(slot));
                        }
                        let helper = self.heap.intrinsics[heap::CONSTRUCT];
                        (base, top, pc) = self.enter_spread(
                            program,
                            helper,
                            Val::UNDEFINED,
                            &values,
                            program.empty_args,
                            base,
                            top,
                            pc,
                            dst.into(),
                            &limits,
                        )?;
                        continue;
                    }
                    let callee = self.heap.constructor(callee).unwrap_or(callee);
                    let (func, captures) = match callee.unpack() {
                        V::Fn(func) => (func, None),
                        V::Closure(index) => {
                            let rec = self
                                .heap
                                .closure(index)
                                .ok_or(RunError::InvalidOperation("closure out of range"))?;
                            (rec.func, Some(rec))
                        }
                        _ => return Err(RunError::InvalidOperation("value is not a function")),
                    };
                    (base, top, pc) = self.enter(
                        program,
                        func,
                        callee,
                        captures,
                        this,
                        args + 2,
                        base,
                        top,
                        pc,
                        dst.into(),
                        &limits,
                    )?;
                }
                Insn::This { dst } => r!(dst) = self.this_arg,
                Insn::Callee { dst } => r!(dst) = self.callee,
                Insn::ResumeMode { dst } => r!(dst) = self.resume_mode,
                Insn::Suspend { dst, src } => {
                    let value = r!(src);
                    let Some(next) = self.suspend(program.func_base, value, dst, pc, base, top)? else {
                        return Ok(Exit::Return(value));
                    };
                    (pc, base, top) = next;
                }
                Insn::Resume { dst, args } => {
                    (pc, base, top) = self.resume_step(program, args, dst, pc, base, top, &limits)?;
                }
                Insn::Native { dst, args } => {
                    // `[native, len, slots...]`
                    let at = args as usize;
                    let len = ops[at + 1] as usize;
                    self.native_args.clear();
                    for &slot in &ops[at + 2..at + 2 + len] {
                        self.native_args.push(self.regs[base + slot as usize]);
                    }
                    let args = std::mem::take(&mut self.native_args);
                    let value = native::call(&mut self.heap, pool, ops[at], &args);
                    self.native_args = args;
                    r!(dst) = value?;
                    if self.heap.caches_stale {
                        self.flush_caches();
                    }
                }
                Insn::Stack { dst } => {
                    let text = stack_text("", &self.trace(program, here));
                    let units: Vec<u16> = text.encode_utf16().collect();
                    r!(dst) = self.heap.alloc_str(&units)?;
                }
                Insn::Intrinsics { dst, args } => {
                    // `[len, slots...]`
                    let at = args as usize;
                    let len = (ops[at] as usize).min(self.heap.intrinsics.len());
                    for i in 0..len {
                        self.heap.intrinsics[i] = r!(ops[at + 1 + i]);
                    }
                    r!(dst) = Val::UNDEFINED;
                }
                Insn::CopyProps { dst, args } => {
                    // `[target, src, count, atoms...]`
                    let at = args as usize;
                    let (target, src) = (r!(ops[at]), r!(ops[at + 1]));
                    let excluded = &ops[at + 3..at + 3 + ops[at + 2] as usize];
                    self.heap.copy_props(pool, target, src, excluded)?;
                    r!(dst) = target;
                }
                Insn::ArrayPush { dst, array, value } => {
                    let (target, value) = (r!(array), r!(value));
                    self.heap.append_elements(target, &[value])?;
                    r!(dst) = target;
                }
                Insn::ArrayExtend { dst, array, src } => {
                    let (target, src) = (r!(array), r!(src));
                    let mut values = std::mem::take(&mut self.native_args);
                    values.clear();
                    let result = self
                        .heap
                        .spread_values(pool, src, &mut values)
                        .and_then(|()| self.heap.append_elements(target, &values));
                    self.native_args = values;
                    result?;
                    r!(dst) = target;
                }
                Insn::CallSpread { dst, args } => {
                    // `[callee, this, array, 0]`
                    let at = args as usize;
                    let (callee, this, array) = (r!(ops[at]), r!(ops[at + 1]), r!(ops[at + 2]));
                    tick!();
                    count!(calls);
                    let mut values = std::mem::take(&mut self.native_args);
                    values.clear();
                    let spread_res = self.heap.spread_values(pool, array, &mut values);
                    if let Err(err) = spread_res {
                        self.native_args = values;
                        return Err(err);
                    }
                    let armed = self.heap.take_construct_receiver(this);
                    if !armed && self.heap.class_call(callee) == Some(ClassCall::Construct) {
                        values.insert(0, callee);
                        let helper = self.heap.intrinsics[heap::CONSTRUCT];
                        let entered = self.enter_spread(
                            program, helper, Val::UNDEFINED, &values, program.empty_args,
                            base, top, pc, dst.into(), &limits,
                        );
                        self.native_args = values;
                        (base, top, pc) = entered?;
                        continue;
                    }
                    let resolved = self.heap.constructor(callee).unwrap_or(callee);
                    let foreign = match resolved.unpack() {
                        V::Fn(f) if program.is_local_func(f).is_none() => Some((f, None)),
                        V::Closure(idx) => self
                            .heap
                            .closure(idx)
                            .filter(|r| program.is_local_func(r.func).is_none())
                            .map(|r| (r.func, Some(r))),
                        _ => None,
                    };
                    if let Some((f, caps)) = foreign {
                        let vals = values.clone();
                        self.native_args = values;
                        let val = self.call_foreign_values(
                            program, host, limits, top, f, resolved, caps, this, &vals,
                        )?;
                        r!(dst) = val;
                    } else {
                        let entered = self.enter_spread(
                            program, callee, this, &values, args + 3, base, top, pc, dst.into(),
                            &limits,
                        );
                        self.native_args = values;
                        (base, top, pc) = entered?;
                    }
                }
                Insn::CallMethodSpread { dst, args } => {
                    // `[site, array, 0]`
                    let at = args as usize;
                    let index = ops[at] as usize;
                    let site = self.sites[index];
                    let (target, array) = (r!(site.obj), r!(ops[at + 1]));
                    let mut values = std::mem::take(&mut self.native_args);
                    values.clear();
                    let builtin = self
                        .heap
                        .spread_values(pool, array, &mut values)
                        .and_then(|()| self.heap.call_builtin(pool, target, site.atom, &values));
                    let result = match builtin {
                        Err(error) => Err(error),
                        Ok(Some(value)) => {
                            r!(dst) = value;
                            Ok(None)
                        }
                        Ok(None) => self.method_callee(pool, index, target, here, top).and_then(|callee| {
                            *steps = match steps.checked_sub(1) {
                                Some(left) => left,
                                None => self.refuel(host)?,
                            };
                            let resolved = self.heap.constructor(callee).unwrap_or(callee);
                            let foreign = match resolved.unpack() {
                                V::Fn(f) if program.is_local_func(f).is_none() => Some((f, None)),
                                V::Closure(idx) => self
                                    .heap
                                    .closure(idx)
                                    .filter(|r| program.is_local_func(r.func).is_none())
                                    .map(|r| (r.func, Some(r))),
                                _ => None,
                            };
                            if let Some((f, caps)) = foreign {
                                let vals = values.clone();
                                let val = self.call_foreign_values(
                                    program, host, limits, top, f, resolved, caps, target, &vals,
                                )?;
                                r!(dst) = val;
                                Ok(None)
                            } else {
                                self.enter_spread(
                                    program, callee, target, &values, args + 2, base, top, pc,
                                    dst.into(), &limits,
                                )
                                .map(Some)
                            }
                        }),
                    };
                    self.native_args = values;
                    if let Some(frame) = result? {
                        count!(calls);
                        (base, top, pc) = frame;
                    }
                }
                Insn::NewObjectProto { dst, proto, callee } => {
                    if callee != load::NO_CALLEE && !self.heap.constructible(pool, r!(callee)) {
                        return Err(RunError::InvalidOperation("value is not a constructor"));
                    }
                    let prototype = if callee != load::NO_CALLEE { self.heap.instance_proto(r!(proto)) } else { r!(proto) };
                    r!(dst) = self.heap.new_object_proto(prototype)?;
                    if callee != load::NO_CALLEE {
                        self.heap.constructing = Some((r!(dst), r!(callee)));
                        self.heap.construct_call = true;
                        self.heap.note_ctor(r!(dst), r!(callee));
                    }
                }
                Insn::MakeClass { dst, ctor } => r!(dst) = self.heap.make_class(r!(ctor))?,
                Insn::ConstructResult { dst, value, obj } => {
                    self.heap.constructing = None;
                    self.heap.construct_call = false;
                    r!(dst) = match r!(value).unpack() {
                        V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_) => r!(value),
                        _ => r!(obj),
                    };
                }
                Insn::InstanceOf { dst, value, class } => {
                    r!(dst) = Val::bool(self.heap.instance_of(pool, r!(value), r!(class))?);
                }
                Insn::Jump { target } => jump!(target as usize),
                Insn::JumpIfNotLess { a, b, target: offset } => {
                    count!(generic_ops);
                    let less = match (r!(a).as_num(), r!(b).as_num()) {
                        (Some(x), Some(y)) => x < y,
                        _ => match self.take_operator_result(here, top) {
                            Some(result) => result.truthy(),
                            None => {
                                // A call on an object operand comes back to this instruction,
                                // which then takes its result.
                                if self.object_operation(insn, base, top).is_some() {
                                    self.operator_result = Some(here);
                                    pc = here;
                                    objects!();
                                }
                                less!(a, b)
                            }
                        },
                    };
                    if !less {
                        jump!(target(here, offset.into()));
                    }
                }
                Insn::JumpIfNotGreater { a, b, target: offset } => {
                    count!(generic_ops);
                    let greater = match (r!(a).as_num(), r!(b).as_num()) {
                        (Some(x), Some(y)) => x > y,
                        _ => match self.take_operator_result(here, top) {
                            Some(result) => result.truthy(),
                            None => {
                                if self.object_operation(insn, base, top).is_some() {
                                    self.operator_result = Some(here);
                                    pc = here;
                                    objects!();
                                }
                                less!(b, a)
                            }
                        },
                    };
                    if !greater {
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
                        (r!(val).unpack(), ty),
                        (_, Type::Value)
                            | (V::Num(_), Type::Number)
                            | (V::Str(_), Type::String)
                            | (V::Bool(_), Type::Boolean)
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
                    (pc, base, top) = self.throw_value(program, value)?;
                }
                Insn::Return { src } => {
                    let value = r!(src);
                    // At the bottom of a generator's stack: back to the one that resumed it.
                    match self.frames.pop().or_else(|| self.leave_task()) {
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
