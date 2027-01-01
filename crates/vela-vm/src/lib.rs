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

mod atoms;
mod cache;
mod dis;
mod fault;
pub use fault::Fault;
pub use heap::{Collection, HeapStatistics};
mod ieee754;
mod immediate;
mod interactive;
pub use interactive::{Inspection, Interactive};
mod late;
pub use late::Waiting;
mod load;
mod snapshot;
mod sort;
mod switch;
mod table;
pub mod tier;
mod names;
mod native;
mod quick;
mod random;
#[cfg(feature = "threaded")]
mod threaded;
mod report;
pub use report::{Report, Reported};
mod written;
#[cfg(all(feature = "pairs", feature = "threaded"))]
pub mod pairs;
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
use vela_ir::{Module, Shown, Type, VerifyError, verify};

use heap::direct::{ArrayIterPull, Direct, Each, Entry, helper_slot};
use load::{FuncInfo, Insn, target};
pub use load::StackFrame;
/// An arbitrary-precision integer: what a JavaScript BigInt crosses as.
pub use num_bigint::BigInt;
pub use vela_ir::{HostText, NATIVES_SYNTAX, Packed};
pub use value::{Wide, run_while, utf8_text};
/// `std::time::Instant`, or on WebAssembly the host's clock.
pub use vela_sys::clock::Instant;
use heap::{ClassCall, ClosureRec, Conversion, ErrorKind, Heap, Hint, number_units};

pub mod api;

/// `n` as JavaScript's `String(n)` writes it.
pub fn number_text(n: f64) -> String {
    let mut units = Vec::new();
    number_units(n, &mut units);
    String::from_utf16_lossy(&units)
}
pub use quick::{Code as QuickCode, Quick};
pub use api::{
    Arguments, Array, ArrayBuffer, Cx, Element, ElementKind, FastGet, FastGetter, Function, Handle, Invocation, JsString, JsValue, Key, Kind, Loaded, NativeFn,
    Object, Root, Throw, TypedArray, Unhosted, ViewInfo, WeakRoot, with_utf8,
};
use heap::bigint::Arith;
use table::Table;
use value::{
    Pool, Str, V, Val, less_eq, loose_eq, strict_eq, units,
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
    /// Whether the host has something to do with the heap though the run goes on. Checked where
    /// [Host::interrupted] is.
    fn asked(&self) -> bool {
        false
    }
    /// Does it: like [Host::call], between two instructions of the program. An error ends the run.
    fn attend(&self, _cx: &mut Cx<'_>) -> Result<(), RunError> {
        Ok(())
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
    fn asked(&self) -> bool {
        (**self).asked()
    }
    fn attend(&self, cx: &mut Cx<'_>) -> Result<(), RunError> {
        (**self).attend(cx)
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
    /// What the program, its host or the VM did wrong.
    Fault(Fault),
    CallLimit,
    /// A fault told with what it was about: the property it read, the value it called.
    Detailed {
        fault: Fault,
        message: String,
    },
    /// A `throw` no `try` caught. `summary` is "Name: message" when it is an `Error`.
    Uncaught {
        value: Value,
        summary: Option<String>,
        /// What a report shows of it: where it was thrown, and the rest once the event
        /// loop's handlers let it end the program.
        report: Option<Box<Report>>,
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
    /// Keeps `report`, made once nothing handled the uncaught error, and takes the summary
    /// line from its `stack`.
    pub fn use_report(&mut self, made: Report) {
        match self {
            RunError::Uncaught { summary, report, .. } => {
                if let Some(summary) = summary
                    && let Some(header) = made.errors.first().and_then(|error| stack_header(&error.stack, summary))
                {
                    *summary = header;
                }
                let thrown = report.take().and_then(|report| report.thrown);
                *report = Some(Box::new(Report { thrown, ..made }));
            }
            RunError::Traced { error, .. } => error.use_report(made),
            _ => {}
        }
    }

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
            Self::Fault(fault) => fault.fmt(f),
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

/// So that `ok_or(Fault::X)?` makes a `RunError`, which has to be dropped, only on failure.
impl From<Fault> for RunError {
    #[inline]
    fn from(fault: Fault) -> RunError {
        RunError::Fault(fault)
    }
}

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

/// V8's default `Error.stackTraceLimit`.
const TRACE_FRAMES: usize = 10;

thread_local! {
    /// Text compiled at runtime (`eval`, `Function`, a file `require` found), by the path its
    /// stack frames name, which for `eval` is no file.
    static EVAL_SOURCES: std::cell::RefCell<HashMap<String, (std::sync::Arc<str>, Shift)>> = Default::default();
}

/// How far from its place in the text code is said to be: `columns` for line `first`, counted
/// from 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shift {
    pub lines: i32,
    pub columns: i32,
    pub first: u32,
}

/// Remember `text` as the source of stack frames named `path`, which say places `offset` from
/// those in it.
pub fn note_eval_source(path: &str, text: &std::sync::Arc<str>, offset: Shift) {
    EVAL_SOURCES.with_borrow_mut(|sources| match sources.get_mut(path) {
        Some(known) if std::sync::Arc::ptr_eq(&known.0, text) && known.1 == offset => {}
        Some(known) => *known = (text.clone(), offset),
        None => {
            sources.insert(path.to_string(), (text.clone(), offset));
        }
    });
}

thread_local! {
    static MAPS_SOURCES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether stack frames say places in what a source map names, not in the code that ran.
pub fn map_sources(on: bool) {
    MAPS_SOURCES.set(on);
}

/// The text a stack frame named `path` is a place in, if that is not what the file has.
pub fn frame_source(path: &str) -> Option<(std::sync::Arc<str>, Shift)> {
    eval_source(path).filter(|(text, _)| !(MAPS_SOURCES.get() && text.contains("sourceMappingURL=")))
}

/// The text registered under `path` with [note_eval_source], and its offset.
pub fn eval_source(path: &str) -> Option<(std::sync::Arc<str>, Shift)> {
    EVAL_SOURCES.with_borrow(|sources| sources.get(path).cloned())
}

/// Line `line` (1-based) of an `eval` source registered under `path`.
pub fn eval_source_line(path: &str, line: usize) -> Option<String> {
    eval_place(path, line).map(|(text, _)| text)
}

/// [eval_source_line], and how many columns further on its places are said to be.
pub fn eval_place(path: &str, line: usize) -> Option<(String, i32)> {
    let (text, shift) = eval_source(path)?;
    let own = line.checked_add_signed(-(shift.lines as isize))?.checked_sub(1)?;
    let columns = if own == shift.first as usize { shift.columns } else { 0 };
    text.lines().nth(own).map(|line| (line.to_string(), columns))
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

/// Static per-site info memoized across captures since the host called in.
struct SiteMemo {
    default_id: u32,
    /// Called without a receiver: a method is then shown without its class.
    bare_id: u32,
    /// The function it is in, by its global id. `None` for what the VM runs itself.
    func: Option<u32>,
    /// A built-in's: shown when it is what the program called.
    built_in: bool,
    /// Function name for method frames (empty if anonymous).
    fn_name: Box<str>,
    /// Pre-looked-up atoms of `fn_name` and its last `.` segment.
    fn_atoms: [Option<u32>; 2],
    file: Box<str>,
    line: u32,
    column: u32,
    len: u32,
    is_async: bool,
    is_eval: bool,
}

/// What a trace shows of a call site.
#[derive(Clone, Copy)]
enum Traced {
    /// The [SiteMemo] with this index.
    Site(u32),
    /// See [Shown::Helper].
    Helper,
    /// See [Shown::Native].
    Native,
    /// See [Shown::Next]: its frame.
    Next(u32),
    /// The loop of an iterator's method.
    Loop(Each),
}

/// A built-in on the stack.
enum Called<'a> {
    /// `own`: called through a value, so by no choice of the library's.
    Site { program: &'a Program, made: bool, idx: u32, receiver: ReceiverSource<'a>, own: bool },
    /// The work of a `next`, with that one's frame. `half`: its caller may be the `next`.
    Pull { frame: u32, half: bool },
    /// The `next` that runs this task, a generator's.
    Next(u32, heap::FrameRecord),
    /// One that has no frame of its own, as the VM does its work.
    Unentered(heap::FrameRecord),
}

impl Called<'_> {
    /// Whether it has a frame though another built-in called it.
    fn is_own(&self) -> bool {
        matches!(self, Called::Site { own: true, .. } | Called::Pull { half: false, .. } | Called::Next(..))
    }
}

/// Two-level stack-frame memo: `(func_base, pc, made, is_async)` -> static site info,
/// then `(site_idx, receiver_type, method_atom)` -> heap frame record id.
#[derive(Default)]
struct StackMemo {
    known: FastMap<(u32, usize, bool, bool), Traced>,
    entries: Vec<SiteMemo>,
    methods: FastMap<(u32, heap::ReceiverTypeKey, Option<u32>), u32>,
}

/// A typed instruction found a value of another type. Verified front-end IR never does this;
/// hand-written IR can, by reading a local with `typed_get` that holds something else.
#[cold]
fn type_violation() -> RunError {
    RunError::Fault(Fault::TypeViolation)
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

/// A verified module lowered to bytecode, reusable across executions. What a run loads as it
/// goes (`require`, `eval`) is added after it, so that calls between files are calls within
/// a program: the first run that loads anything takes the room for that ([Program::open]).
pub struct Program {
    /// Cells: a function read lazily from bytes ([load::Lazy]) is written in when it first
    /// runs, while the run reads the rest. A `Cell<Insn>` reads as an `Insn` does.
    code: Box<[Cell<Insn>]>,
    operands: Table<u32>,
    nums: Table<f64>,
    bigints: Table<BigInt>,
    /// The module's string constants. Those after them are in `dyn_strs`.
    strs: Vec<Str>,
    /// Cells: one left for later ([FuncInfo::LATER]) is set when its code comes.
    funcs: Table<Cell<FuncInfo>>,
    names: names::Names,
    pool: Vec<u16>,
    imports: Table<(String, String)>,
    /// The id of the first of `imports`: the others are its neighbours.
    import_base: u32,
    /// Module globals: the first cells of the heap at every top-level call.
    globals: u32,
    atoms: atoms::AtomTable,
    sites: Vec<load::Site>,
    /// How many of `sites` are the base's: the prelude's own code, whose calls of an array's
    /// or a string's built-in methods mean those, whatever a program put in their place.
    prelude_sites: usize,
    /// The debug tables, whole: read when first asked for (see [Program::debug]).
    debug: std::sync::OnceLock<load::DebugInfo>,
    /// Until then, those of what was lowered onto a lazily read base.
    own_debug: load::DebugInfo,
    /// Per function, what JavaScript sees of it as a value.
    fn_meta: Vec<heap::FnMeta>,
    /// What of a base read from bytes is still to read.
    lazy: Option<load::Lazy>,
    /// Global function-id offset: 0 for the main program, >0 for those made when it had no
    /// room for more.
    pub(crate) func_base: u32,
    /// String constants of code loaded at runtime, on the heap of the run that loaded it.
    pub(crate) dyn_strs: Table<Val>,
    /// How much of `code` is the module's own, with the [TRAMPOLINE_CODE], and how many of
    /// `funcs`. The rest of both was loaded at runtime.
    own_code: usize,
    own_funcs: usize,
    /// Whether a call clears every variable (see [Program::clear_variables]).
    clears: Cell<bool>,
    /// Whether no run has loaded code into it yet. One run's code names that run's heap, so
    /// a second run keeps what it loads apart.
    open: Cell<bool>,
    /// How much of `code` is filled, and for code loaded at runtime each file's debug
    /// tables, with the pc its code starts at.
    filled: Cell<usize>,
    files: std::cell::RefCell<Vec<(u32, load::DebugInfo)>>,
    /// For code loaded at runtime: where each function starts, in order, its frame and its
    /// place in `funcs`, where one compiled when first called keeps the place it had.
    frames: std::cell::RefCell<Vec<(u32, u32, u32)>>,
    /// For programs beside the main one, that one, which owns the shared pool.
    pool_owner: Option<*const Program>,
    /// What the host keeps with it (see [Program::keep]).
    kept: Option<Box<dyn std::any::Any + Send + Sync>>,
    /// Its loops that have machine code (see [tier]).
    natives: tier::Natives,
    /// Where the program's [EACH_CODE] cells for `array.forEach(f)` and its kin are: what
    /// `f` returns to (see [Program::each_pc]).
    each_at: u32,
}

/// Two cells per [Each], both [Insn::EachNext]: a call from the first returns to the second,
/// so a trace finds the call's site in the first, as at any call.
const EACH_CODE: usize = Each::ALL.len() * 2;
/// Three cells for `new Promise(executor)`: two normal-return cells (call site + return),
/// then the catch cell a throwing executor unwinds to.
const PROMISE_CODE: usize = 3;
/// One catch cell for iterator helper chains (`Each::Iter*`).
const ITER_CATCH_CODE: usize = 1;
/// One catch cell for `Object.groupBy` and `Map.groupBy`.
const GROUP_CATCH_CODE: usize = 1;
const TRAMPOLINE_CODE: usize = EACH_CODE + PROMISE_CODE + ITER_CATCH_CODE + GROUP_CATCH_CODE;

/// What the callback of the loop `kind` is called on, from its frame's `THIS`: iterator
/// loops keep the terminal's function there and call on `undefined`.
fn each_receiver(kind: u16, this: Val) -> Val {
    if Each::ALL[kind as usize % Each::ALL.len()].is_iter() { Val::UNDEFINED } else { this }
}

/// The registers of the synthetic frame for `new Promise(executor)`.
mod promise_reg {
    /// The shared cell holding the promise (cleared once settled).
    pub(crate) const CELL: usize = 0;
    /// Return value (ignored) or caught throw from the executor.
    pub(crate) const ERR: usize = 1;
    pub(crate) const FRAME: usize = 2;
}

/// The registers of the loop behind `array.forEach(f)` and its kin, at the frame's base.
mod each_reg {
    /// What `f` gave.
    pub(crate) const GIVEN: usize = 0;
    /// The array made so far, the value reduced, or what the loop gives if it runs out.
    pub(crate) const RESULT: usize = 1;
    pub(crate) const ITEM: usize = 2;
    pub(crate) const ARRAY: usize = 3;
    pub(crate) const CALLEE: usize = 4;
    pub(crate) const THIS: usize = 5;
    /// The element `f` was called for.
    pub(crate) const INDEX: usize = 6;
    /// The array's length when the loop began. In an iterator's loop, which helper of the
    /// chain is at work (see [Vm::loop_stages]).
    pub(crate) const LEN: usize = 7;
    pub(crate) const FRAME: usize = 8;
}

impl Each {
    /// A predicate can finish the search before the next element is read.
    #[inline(always)]
    fn found(self, truth: bool, item: Val, index: Val) -> Option<Val> {
        match self {
            Each::Some if truth => Some(Val::TRUE),
            Each::Every if !truth => Some(Val::FALSE),
            Each::Find | Each::FindLast if truth => Some(item),
            Each::FindIndex | Each::FindLastIndex if truth => Some(index),
            _ => None,
        }
    }
}

/// What the loop of `array.forEach(f)` does next.
pub(crate) enum EachStep {
    /// Call `f`, the function `func` with `captures`, with the `argc` arguments above the
    /// loop's frame.
    Call { func: u32, captures: Option<ClosureRec>, argc: usize },
    /// The loop is over: what the method returns.
    Done(Val),
}

/// Outcome of `Insn::Yield` in a sync generator.
pub(crate) enum YieldStep {
    /// Drained into the active sink array; continue at the next instruction.
    Drained,
    /// Suspended; resume the caller at `(pc, base, top)`.
    Suspended(usize, usize, usize),
    /// Suspended out of a cross-program resumption; return the iterator result.
    Return(Val),
}

/// How much more than its module a program has room for. Address space costs nothing until it
/// is used, but on WebAssembly, which has a little and makes more programs.
mod room {
    const fn usual(room: usize) -> usize {
        if cfg!(target_family = "wasm") { room >> 10 } else { room }
    }
    pub(crate) const CODE: usize = usual(1 << 24);
    pub(crate) const OPERANDS: usize = usual(1 << 24);
    pub(crate) const NUMS: usize = usual(1 << 20);
    pub(crate) const BIGINTS: usize = usual(1 << 16);
    pub(crate) const FUNCS: usize = usual(1 << 20);
    pub(crate) const IMPORTS: usize = usual(1 << 16);
    pub(crate) const STRS: usize = usual(1 << 22);
}

/// Puts the [TRAMPOLINE_CODE] cells at `at`.
fn put_trampoline_code(code: &[Cell<Insn>], at: usize) {
    for (i, cell) in code[at..at + EACH_CODE].iter().enumerate() {
        cell.set(Insn::EachNext { kind: (i / 2) as u16 });
    }
    code[at + EACH_CODE].set(Insn::PromiseDone { caught: false });
    code[at + EACH_CODE + 1].set(Insn::PromiseDone { caught: false });
    code[at + EACH_CODE + 2].set(Insn::PromiseDone { caught: true });
    code[at + EACH_CODE + PROMISE_CODE].set(Insn::EachNext { kind: u16::MAX });
    code[at + EACH_CODE + PROMISE_CODE + ITER_CATCH_CODE].set(Insn::EachNext { kind: u16::MAX - 1 });
}

/// Functions lowered once and shared by programs lowered after them ([Program::link]):
/// the prelude, which every program that uses a built-in needs.
#[derive(Clone)]
pub struct Base {
    lowered: load::Lowered,
}

/// Bytes that do not read as Vela bytecode, met while running.
const UNREADABLE: RunError = RunError::Fault(Fault::UnreadableBytecode);

impl Base {
    pub fn new(module: Module) -> Result<Self, RunError> {
        verify(&module).map_err(RunError::InvalidIr)?;
        let mut lowered = load::lower(&module)?;
        lowered.prelude_sites = lowered.sites.len();
        Ok(Self { lowered })
    }

    /// It as bytes, for [Base::from_bytes] in the same build of Vela: how the prelude,
    /// lowered when Vela is built, is embedded in it.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.to_bytes_beside(&[])
    }

    /// [Base::to_bytes] without the source texts that `texts` has, by any name: for
    /// [Base::from_bytes_beside] with the same ones.
    pub fn to_bytes_beside(&self, texts: &[&Packed]) -> Vec<u8> {
        let mut out = snapshot::Writer::default();
        out.out.extend_from_slice(SNAPSHOT_MAGIC);
        if self.lowered.lazy.is_some() {
            let mut whole = self.lowered.clone();
            whole.read_whole().expect("bytes that read once read whole");
            whole.put(&mut out, texts);
        } else {
            self.lowered.put(&mut out, texts);
        }
        out.out
    }

    /// What [Base::to_bytes] wrote; `None` for other bytes. Only what linking needs is
    /// read now: each function's code is read from `bytes` when it first runs, the debug
    /// tables when a trace needs them.
    pub fn from_bytes(bytes: &'static [u8]) -> Option<Self> {
        Self::from_bytes_beside(bytes, &[])
    }

    /// What [Base::to_bytes_beside] wrote, given the same `texts`.
    pub fn from_bytes_beside(bytes: &'static [u8], texts: &[&'static Packed]) -> Option<Self> {
        let mut input = snapshot::Reader { input: bytes.strip_prefix(SNAPSHOT_MAGIC)? };
        let lowered = load::Lowered::get(&mut input, texts)?;
        input.input.is_empty().then_some(Self { lowered })
    }

    /// The capture count of the function `name`, for checking calls to it.
    fn captures(&self, name: &str) -> Option<u32> {
        Some(self.lowered.funcs.get(self.lowered.names.get(name)? as usize)?.captures)
    }
}

/// What a [Base::to_bytes] snapshot starts with.
const SNAPSHOT_MAGIC: &[u8] = b"vela-base\x07";

impl Program {
    /// Keeps `value` with the program, for the host.
    pub fn keep(&mut self, value: impl std::any::Any + Send + Sync) {
        self.kept = Some(Box::new(value));
    }

    /// What [Program::keep] was given, if it is a `T`.
    pub fn kept<T: std::any::Any>(&self) -> Option<&T> {
        self.kept.as_ref()?.downcast_ref()
    }

    /// Whether the program has a function named `name` to call.
    pub fn has_function(&self, name: &str) -> bool {
        self.names.get(name).is_some()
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
            fns: &self.fn_meta,
        }
    }

    /// String constant `value`, as `Insn::Str` loads it.
    #[inline]
    pub(crate) fn string_constant(&self, value: u32) -> Option<Val> {
        match (value as usize).checked_sub(self.strs.len()) {
            None => Some(Val::str(value)),
            Some(added) => self.dyn_strs.get(added).copied(),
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
        vela_ir::verify_linked(&module, |name| base.captures(name)).map_err(RunError::InvalidIr)?;
        Ok(Self::from_lowered(load::lower_onto(base.lowered.clone(), &module, module.functions.len())?))
    }

    /// [Program::link], with a base of its own: nothing copied.
    pub fn link_owned(base: Base, module: Module) -> Result<Self, RunError> {
        vela_ir::verify_linked(&module, |name| base.captures(name)).map_err(RunError::InvalidIr)?;
        Ok(Self::from_lowered(load::lower_onto(base.lowered, &module, module.functions.len())?))
    }

    /// [Program::link_owned], for one run: the functions of `module` that have source text are
    /// checked and lowered when they are first called. The run gets them from [Vm::wait_with].
    /// `source` has the code of those that are stubs.
    pub fn link_waiting(base: Base, mut module: Module, source: Option<Box<dyn vela_ir::FunctionSource>>) -> Result<(Self, Waiting), RunError> {
        let (mut functions, waiting): (Vec<_>, Vec<_>) =
            std::mem::take(&mut module.functions).into_iter().partition(|function| function.source.is_none());
        let now = functions.len();
        functions.extend(waiting);
        module.functions = functions;
        vela_ir::verify_first(&module, now, |name| base.captures(name)).map_err(RunError::InvalidIr)?;
        let program = Self::from_lowered(load::lower_onto(base.lowered, &module, now)?);
        let first = program.own_funcs as u32;
        Ok((program, Waiting::new(first, module.functions.split_off(now), source)))
    }

    /// Reads the code of the base's function holding `pc` from the bytes the base came
    /// from: an [Insn::Undecoded] there ran.
    #[cold]
    #[inline(never)]
    pub(crate) fn read_function_at(&self, pc: usize) -> Result<(), RunError> {
        self.read_function(self.base_func_at(pc)?)
    }

    /// The number of the base's function holding `pc`.
    pub(crate) fn base_func_at(&self, pc: usize) -> Result<u32, RunError> {
        let lazy = self.lazy.as_ref().ok_or(UNREADABLE)?;
        // The base's functions are in code order.
        let base = &self.funcs[..(lazy.functions as usize).min(self.funcs.len())];
        let func = base.partition_point(|info| info.get().entry as usize <= pc).checked_sub(1).ok_or(UNREADABLE)?;
        Ok(func as u32)
    }

    /// Reads function `func`'s code from the bytes the base came from.
    fn read_function(&self, func: u32) -> Result<(), RunError> {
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
            if matches!(self.code.get(entry).map(Cell::get), Some(Insn::Undecoded {})) {
                let _ = self.read_function(func);
            }
        }
    }

    /// The names, as `vela dump ir` has them, of the functions of the base (the prelude and
    /// Node's library) that ran: a function's code is read from the base's bytes when it first
    /// runs, and only then. One that `Array.prototype.sort` looked at for a numeric comparator is
    /// read without running. Empty for a program whose base was not read from bytes, which has
    /// all code from the start.
    pub fn ran_functions(&self) -> Vec<String> {
        let Some(lazy) = &self.lazy else { return Vec::new() };
        let count = (lazy.functions as usize).min(self.funcs.len());
        let read = |func: usize| {
            let entry = self.funcs[func].get().entry as usize;
            !matches!(self.code.get(entry).map(Cell::get), None | Some(Insn::Undecoded {}))
        };
        let mut names: Vec<(u32, &str)> = self.names.iter().filter(|&(_, func)| (func as usize) < count && read(func as usize)).map(|(name, func)| (func, name)).collect();
        names.sort_unstable_by_key(|&(func, _)| func);
        names.into_iter().map(|(_, name)| name.to_owned()).collect()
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

    /// The frame for the code at `pc`, unless it is the library's.
    fn frame(&self, pc: usize) -> Option<StackFrame> {
        let (shown, frame) = self.traced(pc)?;
        frame.filter(|_| matches!(shown, Shown::Place | Shown::Eval))
    }

    /// What traces show of the function at `pc`, and the frame for the code there.
    fn traced(&self, pc: usize) -> Option<(Shown, Option<StackFrame>)> {
        let built_in = |frame| Some((Shown::BuiltIn, Some(frame)));
        if let Some(each) = self.each_at_pc(pc) {
            // The prelude's method, which called it, is the frame of a typed array's.
            if each.is_typed() {
                return None;
            }
            let name = each.name();
            let (type_name, method) = match name.split_once('.') {
                Some((ty, m)) if !ty.starts_with('[') => (Some(ty.to_string()), m.to_string()),
                _ => (None, name.to_string()),
            };
            return built_in(StackFrame::from_parts(
                type_name,
                Some(method.clone()),
                Some(method),
                StackFrame::NO_FILE.into(),
                0,
                0,
                0,
                false,
                false,
                false,
                false,
            ));
        }
        if self.is_promise_pc(pc) {
            return built_in(StackFrame::from_parts(
                None,
                Some("Promise".into()),
                None,
                StackFrame::NO_FILE.into(),
                0,
                0,
                0,
                true,
                false,
                false,
                false,
            ));
        }
        self.with_debug(pc, |debug, pc| debug.frame(pc))
    }

    /// Whether the call at `pc` constructs: `new f()` or `super()`.
    fn constructs(&self, pc: usize) -> bool {
        matches!(self.insn(pc + 1), Some(load::Insn::ConstructResult { .. }))
            || self.arms_super(pc)
    }

    /// Whether the `CallThis`/`CallSpread` at `pc` is `super(...)`.
    fn arms_super(&self, pc: usize) -> bool {
        match self.insn(pc.wrapping_sub(1)) {
            Some(load::Insn::ArmSuper {}) => true,
            Some(load::Insn::Native { args, .. }) => {
                self.operands.get(args as usize).copied() == Some(crate::native::id::ARM_NEW_TARGET)
            }
            _ => false,
        }
    }

    /// Where a call of `f` by `array.forEach(f)` (`each`) returns to.
    pub(crate) fn each_pc(&self, each: Each) -> usize {
        self.each_at as usize + each.index() as usize * 2 + 1
    }

    /// Which loop's cells `pc` is in, if it is in them.
    fn each_at_pc(&self, pc: usize) -> Option<Each> {
        let i = pc.checked_sub(self.each_at as usize)?;
        Each::ALL.get(i / 2).copied().filter(|_| i < EACH_CODE)
    }

    /// Where `new Promise(executor)` returns on normal completion, and where throws land.
    pub(crate) fn promise_pc(&self) -> usize {
        self.each_at as usize + EACH_CODE + 1
    }

    pub(crate) fn promise_catch_pc(&self) -> usize {
        self.each_at as usize + EACH_CODE + 2
    }

    pub(crate) fn is_promise_pc(&self, pc: usize) -> bool {
        let start = self.each_at as usize + EACH_CODE;
        pc >= start && pc < start + PROMISE_CODE
    }

    pub(crate) fn iter_catch_pc(&self) -> usize {
        self.each_at as usize + EACH_CODE + PROMISE_CODE
    }

    pub(crate) fn is_iter_catch_pc(&self, pc: usize) -> bool {
        pc == self.iter_catch_pc()
    }

    pub(crate) fn group_catch_pc(&self) -> usize {
        self.each_at as usize + EACH_CODE + PROMISE_CODE + ITER_CATCH_CODE
    }

    pub(crate) fn is_group_catch_pc(&self, pc: usize) -> bool {
        pc == self.group_catch_pc()
    }

    /// The source name of local `slot` in the function holding `pc`.
    fn local_name(&self, pc: usize, slot: u16) -> Option<String> {
        self.with_debug(pc, |debug, pc| debug.local_name(pc, slot).map(str::to_owned))
    }

    /// Whether local `slot` of the function holding `pc` is a `this` that `super()` sets.
    fn derived_this(&self, pc: usize, slot: u16) -> bool {
        self.with_debug(pc, |debug, pc| Some(debug.derived_this(pc, slot))).unwrap_or(false)
    }

    /// The name the function holding `pc` has for global `cell`.
    fn global_name(&self, pc: usize, cell: u32) -> Option<String> {
        self.with_debug(pc, |debug, pc| debug.global_name(pc, cell).map(str::to_owned))
    }

    /// `read` with the debug tables for the code at `pc`, and `pc` as they count it.
    fn with_debug<R>(&self, pc: usize, read: impl FnOnce(&load::DebugInfo, usize) -> Option<R>) -> Option<R> {
        if pc < self.own_code {
            return if self.own_funcs == 0 { None } else { read(self.debug(), pc) };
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
            let room = |most: usize, needed: usize| if roomy { most.max(needed) } else { needed };
            Some(Self {
                code: table::blank_code(room(room::CODE, first.code.len() + TRAMPOLINE_CODE))?,
                operands: Table::with_room(room(room::OPERANDS, first.operands.len()))?,
                nums: Table::with_room(room(room::NUMS, first.nums.len()))?,
                bigints: Table::with_room(room(room::BIGINTS, first.bigints.len()))?,
                strs: Vec::new(),
                funcs: Table::with_room(room(room::FUNCS, first.funcs.len()))?,
                names: names::Names::default(),
                pool: Vec::new(),
                imports: Table::with_room(room(room::IMPORTS, first.imports.len()))?,
                import_base,
                globals: 0,
                atoms: atoms::AtomTable::default(),
                sites: Vec::new(),
                prelude_sites: 0,
                debug: std::sync::OnceLock::new(),
                own_debug: load::DebugInfo::default(),
                fn_meta: Vec::new(),
                lazy: None,
                func_base,
                dyn_strs: Table::with_room(room(room::STRS, first.strs.len()))?,
                own_code: TRAMPOLINE_CODE,
                own_funcs: 0,
                clears: Cell::new(false),
                open: Cell::new(false),
                filled: Cell::new(TRAMPOLINE_CODE),
                files: Default::default(),
                frames: Default::default(),
                pool_owner: Some(main),
                kept: None,
                natives: Default::default(),
                each_at: 0,
            })
        };
        let program = sized(true).or_else(|| sized(false)).ok_or(Fault::NoCodeMemory).map_err(RunError::Fault)?;
        put_trampoline_code(&program.code, 0);
        Ok(program)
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

    /// Adds a file's code, for which there is room. Code of the program may be running: nothing there moves or changes. With `instead`, the last function of
    /// `added` is that one of the program's, which was left for later.
    fn add(&self, mut added: Added, instead: Option<u32>) {
        let start = self.filled.get();
        load::Shift {
            code: start as u32,
            operands: self.operands.len() as u32,
            nums: self.nums.len() as u32,
            strs: (self.strs.len() + self.dyn_strs.len()) as u32,
            bigints: self.bigints.len() as u32,
        }
        .apply(&mut added.code, &mut added.funcs, &mut added.operands);
        for (cell, &insn) in self.code[start..].iter().zip(&added.code) {
            cell.set(insn);
        }
        self.filled.set(start + added.code.len());
        self.operands.push_all(added.operands);
        self.nums.push_all(added.nums);
        self.bigints.push_all(added.bigints);
        self.imports.push_all(added.imports);
        self.dyn_strs.push_all(added.strs);
        if self.clears.get() {
            added.funcs.iter_mut().for_each(FuncInfo::clear_variables);
        }
        added.debug.shrink();
        self.files.borrow_mut().push((start as u32, added.debug));
        let (first, last) = (self.funcs.len() as u32, added.funcs.len().wrapping_sub(1));
        let here = added.funcs.iter().enumerate().filter(|(_, info)| info.entry != FuncInfo::LATER);
        self.frames.borrow_mut().extend(here.map(|(at, info)| {
            let place = instead.filter(|_| at == last).unwrap_or(first + at as u32);
            (info.entry, info.frame, place)
        }));
        if let Some(local) = instead
            && let Some(info) = added.funcs.pop()
        {
            self.funcs[local as usize].set(info);
        }
        self.funcs.push_all(added.funcs.into_iter().map(Cell::new).collect());
    }

    /// From now on a call clears all of the function's variables, not only those something
    /// may read before they are set: what earlier calls left there is no longer held. For
    /// programs that can ask for a collection and see what it frees.
    pub(crate) fn clear_variables(&self) {
        self.clears.set(true);
        for cell in self.funcs.iter() {
            let mut info = cell.get();
            info.clear_variables();
            cell.set(info);
        }
    }

    /// What the `StepNext` at `pc` does with the instructions after it, when they are those of a
    /// `for...of`: where the value is read, and where it goes on after the last.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn steps_over(&self, pc: usize) -> Option<(usize, usize)> {
        let at = |pc: usize| self.code.get(pc).map(Cell::get);
        let (Insn::CallThis { .. }, Insn::GetPropBranch { .. }) = (at(pc + 1)?, at(pc + 3)?) else { return None };
        let Insn::Branch { on_true, on_false, .. } = at(pc + 4)? else { return None };
        let (done, read) = (load::target(pc + 4, on_true.into()), load::target(pc + 4, on_false.into()));
        // A branch backwards runs by itself: it spends a step.
        (matches!(at(read)?, Insn::GetProp { .. } | Insn::GetPropGet { .. }) && done > pc && read > pc).then_some((read, done))
    }

    /// The function holding `pc`, by its place in `funcs`.
    fn func_at(&self, pc: usize) -> Option<u32> {
        if self.each_at_pc(pc).is_some() || self.is_promise_pc(pc) || self.is_iter_catch_pc(pc) || self.is_group_catch_pc(pc) {
            return None;
        }
        if pc < self.own_code {
            let own = &self.funcs[..self.own_funcs];
            return own.partition_point(|info| info.get().entry as usize <= pc).checked_sub(1).map(|at| at as u32);
        }
        self.late_at(pc).map(|(_, _, at)| at)
    }

    /// Of the code added after the program's own, the entry of `frames` for `pc`.
    fn late_at(&self, pc: usize) -> Option<(u32, u32, u32)> {
        let frames = self.frames.borrow();
        let after = frames.partition_point(|&(entry, ..)| entry as usize <= pc);
        frames.get(after.checked_sub(1)?).copied()
    }

    /// The frame size of the function holding `pc`.
    fn frame_at(&self, pc: usize) -> Option<u32> {
        if self.each_at_pc(pc).is_some() || self.is_iter_catch_pc(pc) || self.is_group_catch_pc(pc) {
            return Some(each_reg::FRAME as u32);
        }
        if self.is_promise_pc(pc) {
            return Some(promise_reg::FRAME as u32);
        }
        if pc < self.own_code {
            let own = &self.funcs[..self.own_funcs];
            let func = own.partition_point(|info| info.get().entry as usize <= pc);
            return Some(own.get(func.checked_sub(1)?)?.get().frame);
        }
        self.late_at(pc).map(|(_, frame, _)| frame)
    }

    fn from_lowered(lowered: load::Lowered) -> Self {
        // Without a lazy base, the tables are whole already.
        let (debug, own_debug) = match lowered.lazy {
            Some(_) => (std::sync::OnceLock::new(), lowered.debug),
            None => (std::sync::OnceLock::from(lowered.debug), load::DebugInfo::default()),
        };
        // The base's code not read yet stays untouched zero pages: only what was lowered
        // onto it is copied.
        let read = lowered.lazy.as_ref().map_or(0, |lazy| lazy.code_len as usize);
        let each_at = lowered.code.len();
        let own_code = each_at + TRAMPOLINE_CODE;
        let code = table::blank_code(own_code + room::CODE)
            .or_else(|| table::blank_code(own_code))
            .expect("memory for the program's code");
        for (cell, &insn) in code[read..].iter().zip(&lowered.code[read..]) {
            cell.set(insn);
        }
        put_trampoline_code(&code, each_at);
        drop(lowered.code);
        // Those left for later come last.
        let later = lowered.funcs.iter().rev().take_while(|info| info.entry == FuncInfo::LATER).count();
        let own_funcs = lowered.funcs.len() - later;
        Self {
            code,
            operands: Table::growing(lowered.operands, room::OPERANDS),
            nums: Table::growing(lowered.nums, room::NUMS),
            bigints: Table::growing(lowered.bigints, room::BIGINTS),
            strs: lowered.strs,
            funcs: Table::growing(lowered.funcs.into_iter().map(Cell::new).collect(), room::FUNCS),
            names: lowered.names,
            pool: lowered.pool,
            imports: Table::growing(lowered.imports, room::IMPORTS),
            globals: lowered.globals,
            atoms: lowered.atoms,
            sites: lowered.sites,
            prelude_sites: lowered.prelude_sites,
            debug,
            own_debug,
            fn_meta: lowered.meta,
            lazy: lowered.lazy,
            func_base: 0,
            import_base: 0,
            dyn_strs: Table::growing(Vec::new(), room::STRS),
            own_code,
            own_funcs,
            clears: Cell::new(false),
            open: Cell::new(true),
            filled: Cell::new(own_code),
            files: Default::default(),
            frames: Default::default(),
            pool_owner: None,
            kept: None,
            natives: Default::default(),
            each_at: each_at as u32,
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
}

/// A call about to be made, once it is known what it calls.
#[derive(Clone, Copy)]
pub(crate) struct Call {
    pub(crate) callee: Val,
    pub(crate) this: Val,
    /// The operand list of its arguments: `[len, slots...]`.
    pub(crate) args: u32,
    /// Caller-relative slot receiving the return value.
    pub(crate) dst: u16,
    /// Its function's [`Leaf`](heap::direct::Leaf) left it to the prelude's function.
    pub(crate) left: bool,
}

/// What `Vm::make_call` did: the whole call, or only entered the function.
pub(crate) enum Made {
    Value(Val),
    Entered { pc: usize, base: usize, top: usize },
}

#[derive(Clone, Copy)]
pub(crate) struct Frame {
    /// Identity of the closure entered at this call, zero for a plain function.
    pub(crate) closure: u64,
    pub(crate) ret_pc: u32,
    pub(crate) base: u32,
    pub(crate) top: u32,
    /// Caller-relative slot receiving the return value.
    pub(crate) dst: u32,
    /// The realm this frame is running in. `undefined` is the main realm.
    pub(crate) realm: Val,
}

/// The instruction PC of a caller frame: `ret_pc` itself when it is awaiting a re-run,
/// else `ret_pc - 1`.
fn caller_pc(frame: &Frame, task: usize, awaiting: &[Awaiting]) -> u32 {
    let reruns = awaiting.iter().any(|a| {
        a.task == task && a.base == frame.base as usize && a.pc == frame.ret_pc as usize
    });
    if reruns { frame.ret_pc } else { frame.ret_pc.saturating_sub(1) }
}

/// Where to read a call site's receiver and callee from, without running user code.
#[derive(Clone, Copy)]
enum ReceiverSource<'a> {
    Caller {
        program: &'a Program,
        caller: &'a Frame,
        task: usize,
        awaiting: &'a [Awaiting],
        regs: &'a [Val],
    },
    Direct {
        this: Val,
        callee: Val,
    },
    TaskMethod {
        program: &'a Program,
        obj: Val,
        site_idx: u32,
        first_arg: Val,
        has_arg: bool,
        is_spread: bool,
    },
    None,
}

/// One active call site yielded by [`Vm::call_sites`].
pub(crate) struct TraceSite<'a> {
    pub(crate) program: &'a Program,
    pub(crate) pc: u32,
    pub(crate) closure: u64,
    receiver: ReceiverSource<'a>,
    /// The task whose stack ends here.
    ends: Option<u32>,
}

/// Pair each call site with its closure and where its receiver lives.
#[allow(clippy::too_many_arguments)]
fn stack_sites<'a>(
    program: &'a Program,
    frames: &'a [Frame],
    pc: u32,
    root: u64,
    root_receiver: ReceiverSource<'a>,
    task: usize,
    awaiting: &'a [Awaiting],
    regs: &'a [Val],
    ends: Option<u32>,
) -> impl Iterator<Item = TraceSite<'a>> + 'a {
    let n = frames.len();
    (0..=n).map(move |i| {
        let site_pc = if i == 0 {
            pc
        } else {
            caller_pc(&frames[n - i], task, awaiting)
        };
        let (closure, receiver) = if i < n {
            let caller = &frames[n - 1 - i];
            (
                caller.closure,
                ReceiverSource::Caller { program, caller, task, awaiting, regs },
            )
        } else {
            (root, root_receiver)
        };
        TraceSite { program, pc: site_pc, closure, receiver, ends: ends.filter(|_| i == n) }
    })
}

struct SavedStack {
    program: *const Program,
    /// The program's frames, and where the one running was: what `stack_sites` takes.
    frames: Vec<Frame>,
    /// The `awaiting` records for `frames`, moved back on `restore`.
    awaiting: Vec<Awaiting>,
    task: usize,
    pc: u32,
    root: u64,
    /// The closure entered by the foreign call above this stack.
    callee: u64,
    /// Receiver and callee of the foreign call, for the nested run's root frame.
    this: Val,
    callee_val: Val,
}

/// An active `try` region: where a `throw` resumes, and the frame it unwinds to.
/// The class a `catch` sees for an error the VM raised, or `None` when JavaScript code
/// cannot catch it: resource limits, and errors that mean the program or the VM is broken.
pub(crate) fn catchable(error: &RunError) -> Option<ErrorKind> {
    match error {
        RunError::Fault(fault) | RunError::Detailed { fault, .. } => fault.kind(),
        RunError::Host { .. } => Some(ErrorKind::Error),
        // V8's stack overflow: a RangeError JavaScript may catch.
        RunError::CallLimit => Some(ErrorKind::RangeError),
        RunError::Thrown { kind, .. } => Some(kind.heap()),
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
    /// It throws the value on (`finally`).
    pub(crate) passes: bool,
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
    /// The program's `prelude_sites`.
    prelude_sites: usize,
    heap: Heap,
    links: Vec<Option<u32>>,
    /// A built-in method's arguments.
    native_args: Vec<Val>,
    /// The receiver of the call being entered, for the callee's `this` instruction.
    this_arg: Val,
    /// The `vm` context lookups use now. `undefined` is the main realm.
    pub(crate) current_realm: Val,
    /// The realm of the running entry function, restored when a return leaves no frame.
    pub(crate) run_realm: Val,
    /// Whether any other than the main realm was ever current.
    pub(crate) realms: bool,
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
    /// The instructions that called JavaScript for something they need, the innermost
    /// last (see `Awaiting`).
    awaiting: Vec<Awaiting>,
    /// The generators that compiled code steps through (see [tier::Visit]).
    visits: Vec<tier::Visit>,
    /// The host's handles are good while this stays the same: it moves on whenever
    /// JavaScript runs and whenever a host call returns (see [api]).
    epoch: u32,
    /// Counts fresh heaps, so that a root from an earlier one is refused.
    run: u32,
    /// Tells this VM's roots from another's (see `api::Root`).
    id: u32,
    /// The arguments of the host call in progress, as handles.
    host_values: Vec<JsValue>,
    /// A value a host function threw, on its way to the `catch` (see `Fault::HostThrow`).
    thrown: Option<Val>,
    /// A value on its way through `finally` blocks or out of a host's call, and where it
    /// was thrown first.
    passing: Option<(Val, Option<StackFrame>)>,
    /// The host's field keys, by id (see `api::Key`).
    keys: Vec<api::KeyCache>,
    /// How many host calls into JavaScript (`Cx::call`) are running, one inside another.
    nesting: u32,
    /// The generators that were running when the innermost host call into JavaScript
    /// began: a return or a throw at the bottom of its stack does not leave them.
    task_floor: usize,
    /// What a call into JavaScript from a host call threw, on its way out of it (see
    /// `Fault::NestedThrow`).
    nested_thrown: Option<Val>,
    /// The code loaded at runtime (`eval`, `Function`, `require`): one program, which each
    /// file is added to, and another whenever that one is full.
    /// Each `Box<Program>` has a stable heap address for the lifetime of the run (only cleared on a new run).
    dynamic_programs: Vec<Box<Program>>,
    /// Whether this run is the one that adds to the main program ([Program::open]).
    fills_main: bool,
    /// Pointer to the active main program while running.
    main_program: Option<*const Program>,
    // Register offset of this invocation, including reentrant and runtime imports.
    entry_base: usize,
    /// How many registers the collections since the last call from outside took for used.
    unwritten: usize,
    // A resumed frame owned by a different program starts mid-function.
    resume_at: Option<(usize, usize)>,
    /// Next global function id for dynamically loaded programs.
    next_dynamic_func: u32,
    /// How many function ids to leave between the main program's and those loaded at
    /// runtime: an interactive program grows (see [Interactive]).
    function_room: u32,
    /// The functions of that code which are compiled when they are first called.
    late: late::Late,
    /// Those of the program the next [Vm::start] is of.
    waiting: Option<Waiting>,
    /// The host of the innermost running `run_any`, for calls across programs.
    active_host: Option<*const (dyn Host + 'static)>,
    /// Outer program call stacks saved across nested/foreign calls, for complete stack traces.
    saved_call_stacks: Vec<SavedStack>,
    stack_memo: StackMemo,
    /// The room the last call across programs had for its frames, for the next one.
    spare_frames: Vec<Frame>,
    /// What makes machine code of hot loops, if anything does (see [tier]).
    tier: Option<tier::Tier>,
}


/// The program's function that calls a function for the host (`vela_front::APPLY`).
const APPLY: &str = "@apply";

/// The program's function that functions with native bodies are closures of
/// (`vela_front::NATIVE`): it hands its callee, `this`, `new.target` and arguments to
/// [NATIVE_MODULE].
pub(crate) const NATIVE: &str = "@native";

/// [NATIVE] for functions that `new` refuses (`vela_front::NATIVE_METHOD`).
pub(crate) const NATIVE_METHOD: &str = "@nativeMethod";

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
    handlers: Vec<Catch>,
    outer_depth: usize,
    task_floor: usize,
    this_arg: Val,
    current_realm: Val,
    pub(crate) run_realm: Val,
    callee: Val,
    resume_mode: Val,
    fault_pc: usize,
    pending: Option<heap::Pending>,
    uncaught_frames: Vec<StackFrame>,
}

/// What an [`Awaiting`] record is waiting for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AwaitingStage {
    /// Ordinary awaited result (getter callee, key conversion, or fused branch boolean).
    Result,
    /// Converting operand `a` of an operator; `second` is whether the called method was
    /// already the second (`toString`).
    First { second: bool },
    /// Converting operand `b` of an operator, with `a`'s converted `Number` bits held
    /// when `a` was also converted (no GC root needed).
    Second { a: Option<u64>, second: bool },
    /// Converting the argument of `String(x)` / `stringOf(x)` / `templatePart(x)`.
    Text { second: bool },
    /// Direct call of the trap for `op`; `target` is the proxy's when it began.
    Proxy { target: Val, op: ProxyOp },
}

/// What operator `code` (`operator_operands`) wants of an object.
fn operator_hint(code: f64) -> Hint {
    if code == 0.0 || code == LOOSE_EQ { Hint::Default } else { Hint::Number }
}

/// An instruction that called JavaScript for something it needs (a method a getter gives, a
/// comparison of objects, the name an object makes as a key), and runs again when the
/// result is in its frame's last register, which nothing else uses meanwhile. The call may
/// meet the same instruction in a frame of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Awaiting {
    /// How many generators were running: each has registers of its own.
    task: usize,
    base: usize,
    pc: usize,
    stage: AwaitingStage,
    /// For traces: what an object is converted by, and the object, or a trap and its handler.
    /// `undefined` for the rest.
    method: Val,
    this: Val,
}

impl Awaiting {
    /// What it keeps from being collected.
    fn values(&self) -> [Val; 4] {
        let (target, value) = match self.stage {
            AwaitingStage::Proxy { target, op: ProxyOp::Set(value) } => (target, value),
            AwaitingStage::Proxy { target, .. } => (target, Val::UNDEFINED),
            _ => (Val::UNDEFINED, Val::UNDEFINED),
        };
        [self.method, self.this, target, value]
    }
}

/// Outcome of [`Vm::step_operator`] for an operator instruction with an object operand.
pub(crate) enum OpStep {
    /// Not an object operation (e.g. `==` between two objects or object and null).
    None,
    /// Entered a JS call (`valueOf`/`toString`, `toPrimitiveRest`, or `objectOperator`).
    Entered { base: usize, top: usize, pc: usize },
    /// Applied the operator in Rust to the converted primitives and wrote `dst`.
    Done,
    /// Applied a fused compare-and-branch (`JumpIfNotLess`/`JumpIfNotGreater`) in Rust.
    Branch(bool),
}

/// What an instruction does to a proxy that [`Vm::step_proxy`] can do itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProxyOp {
    Get,
    /// A write of this value.
    Set(Val),
    Has,
}

/// Outcome of [`Vm::step_proxy`].
pub(crate) enum ProxyStep {
    /// Not eligible for the direct path: the prelude does it.
    None,
    /// Entered the trap; continue at `(pc, base, top)`.
    Entered { base: usize, top: usize, pc: usize },
    /// The result: what was read, whether there is such a property, nothing for a write.
    Value(Val),
}

/// Host, base and main-program state saved across a dynamic-host run (`enter_dyn` / `leave_dyn`).
#[derive(Clone, Copy)]
struct DynRun {
    host: Option<*const (dyn Host + 'static)>,
    base: usize,
    main: Option<*const Program>,
}

/// Reusable session for calling one function repeatedly from Rust (such as `sort_items`).
/// Restores `DynRun` and returns unused fuel on drop, on both normal and error exits.
#[cfg(feature = "threaded")]
struct CallSession<'a> {
    cx: threaded::Cx<'a>,
    saved: DynRun,
    info: FuncInfo,
    callee: Val,
    captures: Option<ClosureRec>,
    this: Val,
    realm: Val,
    base: usize,
}

#[cfg(feature = "threaded")]
impl<'a> CallSession<'a> {
    #[allow(clippy::too_many_arguments)]
    fn new(
        vm: &'a mut Vm,
        program: &'a Program,
        func: u32,
        host: &'a dyn Host,
        limits: Limits,
        base: usize,
        callee: Val,
        captures: Option<ClosureRec>,
        this: Val,
    ) -> Self {
        let saved = vm.enter_dyn(program, host, base);
        let info = program.funcs[func as usize].get();
        vm.enter_realm(program, func + program.func_base, captures, false);
        let realm = vm.current_realm;
        let cx = threaded::Cx::new(vm, program, host, limits);
        Self { cx, saved, info, callee, captures, this, realm, base }
    }

    #[inline(always)]
    fn call(&mut self, values: &[Val]) -> Result<Val, RunError> {
        self.cx.spend()?;
        let argc = self.cx.vm.pass_values(values, self.base);
        let top = self.cx.vm.prepare_call(
            self.info,
            self.captures,
            self.base,
            argc,
            self.callee,
            self.this,
            self.realm,
            &self.cx.limits,
        )?;
        let result = self.cx.run(self.info.entry as usize, self.base, top);
        self.cx.vm.nested_result(result)
    }

    #[inline(always)]
    fn call_with_this(&mut self, this: Val, values: &[Val]) -> Result<Val, RunError> {
        self.this = this;
        self.call(values)
    }

    /// Returns buffered fuel to `vm.heap.steps` before a nested call outside this session.
    #[cold]
    fn flush_steps(&mut self) {
        self.cx.vm.heap.steps += std::mem::take(&mut self.cx.steps);
    }

    fn vm(&mut self) -> &mut Vm {
        self.cx.vm
    }

    #[inline(always)]
    fn vm_ref(&self) -> &Vm {
        self.cx.vm
    }
}

#[cfg(feature = "threaded")]
impl Drop for CallSession<'_> {
    fn drop(&mut self) {
        self.cx.vm.leave_dyn(self.saved);
    }
}

/// Calls a `JSON.stringify` replacer function, reusing a `CallSession` when threaded.
enum ReplacerCall<'a> {
    #[cfg(feature = "threaded")]
    Session(CallSession<'a>),
    Run {
        vm: &'a mut Vm,
        program: &'a Program,
        func: u32,
        host: &'a dyn Host,
        limits: Limits,
        base: usize,
        callee: Val,
        captures: Option<ClosureRec>,
    },
}

impl ReplacerCall<'_> {
    /// Has a trace taken during the next call show `callee` as called on `this`.
    #[inline(always)]
    fn on(&mut self, callee: Val, this: Val) {
        if let Some(stack) = self.vm().saved_call_stacks.last_mut() {
            (stack.callee_val, stack.this) = (callee, this);
        }
    }

    #[inline(always)]
    fn call(&mut self, this: Val, key: Val, val: Val) -> Result<Val, RunError> {
        match self {
            #[cfg(feature = "threaded")]
            Self::Session(session) => session.call_with_this(this, &[key, val]),
            Self::Run { vm, program, func, host, limits, base, callee, captures } => {
                vm.run_call(program, *func, *host, *limits, *base, *callee, *captures, this, &[key, val])
            }
        }
    }

    #[inline(always)]
    fn flush_steps(&mut self) {
        match self {
            #[cfg(feature = "threaded")]
            Self::Session(session) => session.flush_steps(),
            Self::Run { .. } => {}
        }
    }

    #[inline(always)]
    fn vm(&mut self) -> &mut Vm {
        match self {
            #[cfg(feature = "threaded")]
            Self::Session(session) => session.vm(),
            Self::Run { vm, .. } => vm,
        }
    }

    #[inline(always)]
    fn vm_ref(&self) -> &Vm {
        match self {
            #[cfg(feature = "threaded")]
            Self::Session(session) => session.vm_ref(),
            Self::Run { vm, .. } => vm,
        }
    }
}

/// Walks a value for `JSON.stringify` with a replacer function, writing directly into `bufs`.
struct JsonReplacer<'a> {
    caller: ReplacerCall<'a>,
    replacer: Val,
    current: &'a Program,
    host: &'a dyn Host,
    limits: Limits,
    bufs: &'a mut heap::json::JsonBuffers,
    stack_arr: Val,
    path_arr: Val,
    keep_arr: Val,
    key_slot: usize,
    val_slot: usize,
    call_base: usize,
    primitive_atom: u32,
    raw_json_atom: u32,
    raw_prop_atom: u32,
}

impl JsonReplacer<'_> {
    fn call_helper(&mut self, callee: Val, this: Val, args: &[Val]) -> Result<Val, RunError> {
        if vela_sys::stack::remaining().is_some_and(|left| left < NEST_STACK) {
            return Err(RunError::CallLimit);
        }
        self.caller.flush_steps();
        let vm = self.caller.vm();
        let plain = vm
            .function(callee)
            .filter(|&(func, _)| vm.heap.direct(func).is_none() && vm.preview_functions.is_none());
        match plain {
            Some((func, captures)) => {
                let (prog, local_func) = vm.foreign(self.current, func)?;
                vm.run_call(prog, local_func, self.host, self.limits, self.call_base, callee, captures, this, args)
            }
            None => {
                let apply_func = vm.main_program_ref(self.current).names.get(APPLY).ok_or(Fault::WithoutApply)?;
                let (prog, local_func) = vm.foreign(self.current, apply_func)?;
                let list = vm.heap.new_array(args.iter().copied())?;
                vm.run_call(
                    prog,
                    local_func,
                    self.host,
                    self.limits,
                    self.call_base,
                    Val::function(apply_func),
                    None,
                    Val::UNDEFINED,
                    &[callee, this, list],
                )
            }
        }
    }

    #[inline(always)]
    fn call_replacer(&mut self, holder: Val, key: Val, value: Val) -> Result<Val, RunError> {
        self.caller.on(self.replacer, holder);
        self.caller.call(holder, key, value)
    }

    fn accessed(&mut self, given: Result<Val, RunError>) -> Result<Val, RunError> {
        let pending = self.caller.vm().heap.pending.take_if(|_| given.is_err());
        let Some(call) = pending else {
            return given;
        };
        // V8 shows a getter without its receiver.
        self.caller.on(Val::UNDEFINED, Val::UNDEFINED);
        self.call_helper(call.function, call.this, call.args())
    }

    fn get_prop(&mut self, holder: Val, key_val: Val) -> Result<Val, RunError> {
        let pool = self.current.pool();
        let atom = self.caller.vm().heap.key(pool, key_val)?;
        if let Some(val) = self.caller.vm().heap.json_own_data(holder, atom) {
            return Ok(val);
        }
        let got = self.caller.vm().heap.get(pool, holder, atom);
        self.accessed(got)
    }

    fn apply_to_json(&mut self, val: Val, key: Val) -> Result<Val, RunError> {
        if self.caller.vm().heap.json_no_to_json(val) {
            return Ok(val);
        }
        {
            let vm = self.caller.vm();
            vm.regs[self.val_slot] = val;
            vm.regs[self.key_slot] = key;
        }
        let pool = self.current.pool();
        let got = self.caller.vm().heap.get(pool, val, value::TO_JSON);
        let to_json = self.accessed(got)?;
        if immediate::type_of(&self.caller.vm_ref().heap, to_json) == immediate::FUNCTION {
            self.caller.on(to_json, val);
            return self.call_helper(to_json, val, &[key]);
        }
        Ok(val)
    }

    fn unwrap_boxed(&mut self, value: Val) -> Result<Val, RunError> {
        let Some(boxed) = self.caller.vm().heap.json_primitive_of(value, self.primitive_atom) else {
            return Ok(value);
        };
        match boxed.unpack() {
            V::Num(_) => {
                let op = self.caller.vm_ref().heap.intrinsics[heap::OBJECT_OPERATOR];
                self.call_helper(op, Val::UNDEFINED, &[Val::num(17.0), value, Val::UNDEFINED])
            }
            V::Str(_) => {
                let helper = self.caller.vm_ref().heap.intrinsics[heap::STRING_OF];
                self.call_helper(helper, Val::UNDEFINED, &[value])
            }
            V::Bool(_) | V::BigInt(_) => Ok(boxed),
            _ => Ok(value),
        }
    }

    #[inline]
    fn is_omitted(&self, value: Val) -> bool {
        match value.unpack() {
            V::Undefined | V::Symbol(_) | V::Fn(_) | V::Closure(_) => true,
            V::Object(_) => immediate::type_of(&self.caller.vm_ref().heap, value) == immediate::FUNCTION,
            _ => false,
        }
    }

    fn to_length(&mut self, value: Val) -> Result<u64, RunError> {
        let num = match value.unpack() {
            V::Num(n) => n,
            V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_) => {
                let op = self.caller.vm_ref().heap.intrinsics[heap::OBJECT_OPERATOR];
                let converted = self.call_helper(op, Val::UNDEFINED, &[Val::num(17.0), value, Val::UNDEFINED])?;
                converted.as_num().unwrap_or(f64::NAN)
            }
            _ => value::to_number(self.current.pool(), &self.caller.vm_ref().heap, value)?,
        };
        if num.is_nan() || num <= 0.0 {
            Ok(0)
        } else if num >= 9_007_199_254_740_991.0 {
            Ok(9_007_199_254_740_991)
        } else {
            Ok(num.trunc() as u64)
        }
    }

    fn enter(&mut self, value: Val, key: Val) -> Result<usize, RunError> {
        if vela_sys::stack::remaining().is_some_and(|left| left < NEST_STACK) {
            return Err(RunError::CallLimit);
        }
        let V::Array(stack_idx) = self.stack_arr.unpack() else {
            return Err(RunError::Fault(Fault::ArrayRange));
        };
        if let Some(start) = self.caller.vm_ref().heap.elements(stack_idx).iter().position(|&v| v == value) {
            let err_fn = self.caller.vm_ref().heap.intrinsics[heap::JSON_CIRCLE_ERROR];
            self.call_helper(err_fn, Val::UNDEFINED, &[self.stack_arr, self.path_arr, Val::num(start as f64), key])?;
            return Err(RunError::Fault(Fault::ObjectRange));
        }
        let vm = self.caller.vm();
        vm.heap.push_item(self.stack_arr, value)?;
        vm.heap.push_item(self.path_arr, key)?;
        Ok(vm.heap.array_len(stack_idx) as usize)
    }

    fn leave(&mut self) {
        let vm = self.caller.vm();
        vm.heap.json_pop(self.stack_arr);
        vm.heap.json_pop(self.path_arr);
    }

    fn serialize_root(&mut self, wrapper: Val, value: Val) -> Result<bool, RunError> {
        let key_val = Val::str(value::EMPTY);
        self.caller.vm().regs[self.key_slot] = key_val;
        let val = self.apply_to_json(value, key_val)?;
        let val = self.call_replacer(wrapper, key_val, val)?;
        let val = self.unwrap_boxed(val)?;
        if self.is_omitted(val) {
            return Ok(false);
        }
        self.serialize_non_omitted(key_val, val)?;
        Ok(true)
    }

    fn serialize_non_omitted(&mut self, key: Val, value: Val) -> Result<(), RunError> {
        let pool = self.current.pool();
        match value.unpack() {
            V::Null => self.bufs.write_bytes(b"null"),
            V::Bool(b) => self.bufs.write_bytes(if b { b"true" } else { b"false" }),
            V::Num(n) => self.bufs.write_number(n),
            V::Str(s) => {
                let text = value::units(pool, &self.caller.vm_ref().heap, s);
                self.bufs.write_quote_units(text);
            }
            V::BigInt(_) => {
                // The prelude throws it, so the stack is as from there.
                let throw = self.caller.vm_ref().heap.intrinsics[heap::JSON_CIRCLE_ERROR];
                self.call_helper(throw, Val::UNDEFINED, &[Val::UNDEFINED, Val::UNDEFINED, Val::num(-1.0)])?;
                return Err(RunError::Fault(Fault::ObjectRange));
            }
            V::Object(_) | V::Array(_) => {
                if self.caller.vm().heap.json_is_raw(value, self.raw_json_atom) {
                    let raw = match self.caller.vm().heap.json_own_data(value, self.raw_prop_atom) {
                        Some(v) => v,
                        None => {
                            let got = self.caller.vm().heap.get(pool, value, self.raw_prop_atom);
                            self.accessed(got)?
                        }
                    };
                    if let V::Str(s) = raw.unpack() {
                        let text = value::units(pool, &self.caller.vm_ref().heap, s);
                        self.bufs.write_raw_units(text);
                    }
                    return Ok(());
                }
                if self.caller.vm().heap.is_array(value)? {
                    self.serialize_array(value, key)?;
                } else {
                    self.serialize_object(value, key)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn serialize_object_prop(
        &mut self,
        holder: Val,
        key_val: Val,
        prop_val: Val,
        depth: usize,
        comma: &mut bool,
    ) -> Result<(), RunError> {
        let val = self.apply_to_json(prop_val, key_val)?;
        let val = self.call_replacer(holder, key_val, val)?;
        let val = self.unwrap_boxed(val)?;
        if self.is_omitted(val) {
            return Ok(());
        }
        if *comma {
            self.bufs.write_byte(b',');
        }
        *comma = true;
        self.bufs.write_line(depth);
        if let V::Str(s) = key_val.unpack() {
            let text = value::units(self.current.pool(), &self.caller.vm_ref().heap, s);
            self.bufs.write_key(text);
        }
        self.serialize_non_omitted(key_val, val)
    }

    fn serialize_object(&mut self, value: Val, name: Val) -> Result<(), RunError> {
        let depth = self.enter(value, name)?;
        self.bufs.write_byte(b'{');
        let mut comma = false;
        let pool = self.current.pool();
        let asks = self.caller.vm_ref().heap.proxy_id(value).is_some() || self.caller.vm_ref().heap.is_global_object(value);
        let keys_arr = if asks {
            let keys_fn = self.caller.vm_ref().heap.intrinsics[heap::OBJECT_KEYS];
            self.call_helper(keys_fn, Val::UNDEFINED, &[value])?
        } else {
            self.caller.vm().heap.keys_array(pool, value)?
        };
        // Rooted until the object is written; a throw ends the whole walk.
        self.caller.vm().heap.push_item(self.keep_arr, keys_arr)?;
        let V::Array(keys) = keys_arr.unpack() else {
            return Err(RunError::Fault(Fault::ArrayRange));
        };
        for i in 0..self.caller.vm_ref().heap.array_len(keys) as usize {
            let key_val = self.caller.vm_ref().heap.elements(keys).get(i).copied().unwrap_or(Val::UNDEFINED);
            self.caller.vm().regs[self.key_slot] = key_val;
            let prop_val = self.get_prop(value, key_val)?;
            self.serialize_object_prop(value, key_val, prop_val, depth, &mut comma)?;
        }
        self.caller.vm().heap.json_pop(self.keep_arr);
        self.leave();
        if comma {
            self.bufs.write_line(depth - 1);
        }
        self.bufs.write_byte(b'}');
        Ok(())
    }

    fn serialize_array(&mut self, value: Val, name: Val) -> Result<(), RunError> {
        let depth = self.enter(value, name)?;
        let pool = self.current.pool();
        let len: u64 = match value.unpack() {
            V::Array(idx) => u64::from(self.caller.vm_ref().heap.array_len(idx)),
            _ => {
                let got = self.caller.vm().heap.get(pool, value, value::LENGTH);
                let len_val = self.accessed(got)?;
                self.to_length(len_val)?
            }
        };
        self.bufs.write_byte(b'[');
        for i in 0..len {
            if self.caller.vm_ref().heap.due() {
                let vm = self.caller.vm();
                vm.collect_heap(pool, self.call_base, self.limits.heap_bytes)?;
            }
            if i > 0 {
                self.bufs.write_byte(b',');
            }
            self.bufs.write_line(depth);
            let key_val = self.caller.vm().heap.index_string(i as usize)?;
            self.caller.vm().regs[self.key_slot] = key_val;
            let elem = match value.unpack() {
                V::Array(idx) if i <= u64::from(u32::MAX) => {
                    match self.caller.vm_ref().heap.own_item(idx, i as u32) {
                        Some(item) => item,
                        None => {
                            let got = self.caller.vm().heap.get_index(pool, value, Val::num(i as f64));
                            self.accessed(got)?
                        }
                    }
                }
                _ => {
                    let got = self.caller.vm().heap.get_index(pool, value, Val::num(i as f64));
                    self.accessed(got)?
                }
            };
            let val = self.apply_to_json(elem, key_val)?;
            let val = self.call_replacer(value, key_val, val)?;
            let val = self.unwrap_boxed(val)?;
            if self.is_omitted(val) {
                self.bufs.write_bytes(b"null");
            } else {
                self.serialize_non_omitted(key_val, val)?;
            }
        }
        self.leave();
        if len > 0 {
            self.bufs.write_line(depth - 1);
        }
        self.bufs.write_byte(b']');
        Ok(())
    }
}


/// The code the prelude's `objectOperator` knows an operator by.
const LOOSE_EQ: f64 = 8.0;

/// An operator's right operand: a register, or the constant the instruction holds.
#[derive(Clone, Copy)]
enum Operand {
    Reg(u16),
    Imm(i16),
}

/// For an operator instruction: its code for `objectOperator`, its operands (a unary
/// operator's twice) and where its result goes (`None` for a fused compare-and-branch).
fn operator_operands(insn: Insn) -> Option<(f64, u16, Operand, Option<u16>)> {
    let imm = |code: f64, dst: u16, a: u16, imm: i16| (code, a, Operand::Imm(imm), Some(dst));
    Some(match insn {
        Insn::AddImm { dst, a, imm: k, .. } => imm(0.0, dst, a, k),
        Insn::SubImm { dst, a, imm: k, .. } => imm(1.0, dst, a, k),
        Insn::MulImm { dst, a, imm: k, .. } => imm(2.0, dst, a, k),
        Insn::RemImm { dst, a, imm: k, .. } => imm(4.0, dst, a, k),
        Insn::AddLoop { reg, step, .. } => imm(0.0, reg, reg, i16::from(step)),
        Insn::Add { dst, a, b } => (0.0, a, Operand::Reg(b), Some(dst)),
        Insn::Sub { dst, a, b } => (1.0, a, Operand::Reg(b), Some(dst)),
        Insn::Mul { dst, a, b } => (2.0, a, Operand::Reg(b), Some(dst)),
        Insn::Div { dst, a, b } => (3.0, a, Operand::Reg(b), Some(dst)),
        Insn::Rem { dst, a, b } => (4.0, a, Operand::Reg(b), Some(dst)),
        Insn::Pow { dst, a, b } => (5.0, a, Operand::Reg(b), Some(dst)),
        Insn::Less { dst, a, b } => (6.0, a, Operand::Reg(b), Some(dst)),
        Insn::JumpIfNotLess { a, b, .. } => (6.0, a, Operand::Reg(b), None),
        Insn::LessEq { dst, a, b } => (7.0, a, Operand::Reg(b), Some(dst)),
        Insn::Greater { dst, a, b } => (21.0, a, Operand::Reg(b), Some(dst)),
        Insn::JumpIfNotGreater { a, b, .. } => (21.0, a, Operand::Reg(b), None),
        Insn::GreaterEq { dst, a, b } => (22.0, a, Operand::Reg(b), Some(dst)),
        Insn::LooseEq { dst, a, b } => (LOOSE_EQ, a, Operand::Reg(b), Some(dst)),
        Insn::Neg { dst, src } => (9.0, src, Operand::Reg(src), Some(dst)),
        Insn::BitNot { dst, src } => (10.0, src, Operand::Reg(src), Some(dst)),
        Insn::ToNumber { dst, src } => (17.0, src, Operand::Reg(src), Some(dst)),
        Insn::ToNumeric { dst, src } => (18.0, src, Operand::Reg(src), Some(dst)),
        Insn::Inc { dst, src } => (19.0, src, Operand::Reg(src), Some(dst)),
        Insn::IncLoop { reg, .. } => (19.0, reg, Operand::Reg(reg), Some(reg)),
        Insn::Dec { dst, src } => (20.0, src, Operand::Reg(src), Some(dst)),
        Insn::BitAnd { dst, a, b } => (11.0, a, Operand::Reg(b), Some(dst)),
        Insn::BitOr { dst, a, b } => (12.0, a, Operand::Reg(b), Some(dst)),
        Insn::BitXor { dst, a, b } => (13.0, a, Operand::Reg(b), Some(dst)),
        Insn::Shl { dst, a, b } => (14.0, a, Operand::Reg(b), Some(dst)),
        Insn::Shr { dst, a, b } => (15.0, a, Operand::Reg(b), Some(dst)),
        Insn::UShr { dst, a, b } => (16.0, a, Operand::Reg(b), Some(dst)),
        _ => return None,
    })
}

/// Whether the operator `code` throws for a left operand that is a symbol before it converts
/// the right one: arithmetic does, while `+`, compares and `==` make both primitive first.
fn refuses_symbol(code: f64, a: Val) -> bool {
    matches!(a.unpack(), V::Symbol(_)) && matches!(code as u32, 1..=5 | 11..=16)
}

/// `run_from` stopped
pub(crate) enum Exit {
    /// The outermost function returned
    Return(Val),
    /// Stopped before an instruction the threaded interpreter handles, or after the one that was
    /// asked for: continue there.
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
            current_realm: Val::UNDEFINED,
            run_realm: Val::UNDEFINED,
            realms: false,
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

    /// See `Insn::UnitAt`.
    pub(crate) fn unit_at(&mut self, program: &Program, text: Val, at: Val, point: bool) -> Val {
        // Another realm has another `String.prototype`.
        let own = self.current_realm == Val::UNDEFINED;
        let unit = own.then(|| self.heap.unit_at(program.pool(), text, at, point)).flatten();
        unit.map_or(Val::UNDEFINED, Val::num)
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

    /// The functions the program that starts next left for later.
    pub fn wait_with(&mut self, functions: Waiting) {
        self.waiting = Some(functions);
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
        self.await_first_run(program, 0..program.funcs.len());
        let result = self.invoke(program, name, Params::Values(args), host, limits, true);
        // A job of the entry's can throw before the entry returns.
        self.heap.set_held(*result.as_ref().unwrap_or(&self.heap.intrinsic(heap::ENTRY_PROMISE)));
        result.map(drop)
    }

    /// Gives the run in progress `steps` more or fewer: what its next calls may use, together.
    pub fn set_steps(&mut self, steps: u64) {
        self.heap.steps = steps;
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

    /// What the loop read of an uncaught throw no listener handled, once.
    pub fn take_uncaught_report(&mut self) -> Option<Report> {
        self.heap.take_uncaught_report()
    }

    /// The result [Vm::start] kept. With a top-level `await` (`vela_ir::ASYNC_ENTRY`) it
    /// is the promise of the main module's completion value (in a one-element array, so a
    /// thenable is not followed): that value once it settled.
    pub fn result(&self, program: &Program) -> Result<Value, RunError> {
        self.export(program, self.completion(program)?, 0)
    }

    /// Whether the entry is a module still awaiting at its top level.
    pub fn entry_unsettled(&self, program: &Program) -> bool {
        program.has_function(vela_ir::ASYNC_ENTRY) && self.heap.settled(self.heap.held()).is_none()
    }

    /// The error that ended the entry, once it is not [unsettled](Vm::entry_unsettled).
    pub fn ended(&self, program: &Program) -> Result<(), RunError> {
        self.completion(program).map(drop)
    }

    fn completion(&self, program: &Program) -> Result<Val, RunError> {
        let held = self.heap.held();
        if !program.has_function(vela_ir::ASYNC_ENTRY) {
            return Ok(held);
        }
        match self.heap.settled(held) {
            None => Err(RunError::Traced {
                error: Box::new(RunError::Fault(Fault::UnsettledTopLevelAwait)),
                frames: self.waiting_modules(program),
            }),
            Some(Ok(boxed)) => {
                let value = self.heap.element(boxed, Val::num(0.0)).unwrap_or(Val::UNDEFINED);
                Ok(value)
            }
            Some(Err(reason)) => Err(RunError::Uncaught {
                value: self.export(program, reason, 0)?,
                summary: None,
                report: None,
            }),
        }
    }

    /// Where each module that still awaits at its top level does.
    fn waiting_modules(&self, program: &Program) -> Vec<StackFrame> {
        let tasks = self.heap.tasks.items.iter().filter(|task| matches!(task.state, task::TaskState::Start | task::TaskState::Suspended));
        let places = tasks.filter_map(|task| self.program_by_base(program, task.program_base).frame((task.pc as usize).checked_sub(1)?));
        places.filter(|place| place.function_name.as_deref() == Some("<module>") && !place.file.starts_with("node:")).collect()
    }

    /// Promises from a host's async functions not settled yet. Each keeps a loop alive
    /// unless [Vm::adjust_unref_host] said it belongs to an `unref`'d handle.
    pub fn pending_host_promises(&self) -> usize {
        self.heap.pending_host_promises()
    }

    /// Whether there are collections the host has not taken ([Cx::take_collections]).
    pub fn has_collections(&self) -> bool {
        self.heap.tracked.as_ref().is_some_and(|tracked| !tracked.is_empty())
    }

    /// Whether targets of `FinalizationRegistry`s died whose callbacks have not run.
    pub fn has_finalized(&self) -> bool {
        self.heap.has_finalized()
    }

    /// How many pending host calls must not keep the loop alive; negative for handles that
    /// do without a call (a `MessagePort` with listeners).
    pub fn unref_host_ops(&self) -> i32 {
        self.heap.unref_host
    }

    /// `delta` is negative when a pending host call becomes `unref`'d and positive when
    /// that call settles or is `ref`'d again, or a handle without calls is `ref`'d.
    pub fn adjust_unref_host(&mut self, delta: i32) {
        self.heap.unref_host -= delta;
    }

    /// What the heap holds.
    pub fn heap_statistics(&self) -> HeapStatistics {
        self.heap.statistics()
    }

    /// Whether a timer that keeps the loop alive (one not `unref`'d) is scheduled.
    pub fn timers_alive(&self) -> bool {
        self.heap.loop_alive()
    }

    /// When the next timer is due, if one is scheduled.
    pub fn next_timer(&mut self) -> Option<Instant> {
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
        let func = program
            .names
            .get(name)
            .ok_or_else(|| RunError::UnknownFunction(name.into()))?;
        let info = program.funcs[func as usize].get();
        if info.captures != 0 {
            return Err(RunError::Fault(Fault::ClosureCalledDirectly));
        }
        if fresh {
            self.heap.reset(program.globals);
            // Cached structures die with the heap: start from the program's empty caches.
            self.sites.clear();
            self.sites.extend_from_slice(&program.sites);
            self.prelude_sites = program.prelude_sites;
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
            self.heap.steps = limits.steps;
            self.heap.buffers.most = limits.heap_bytes;
            self.run = self.run.wrapping_add(1);
            self.dynamic_programs.clear();
            self.fills_main = false;
            self.late = self.waiting.take().map(late::Late::new).unwrap_or_default();
            self.saved_call_stacks.clear();
            self.number_dynamic_functions(program);
            self.main_program = Some(program as *const Program);
            if self.counting {
                self.stats = Stats::default();
            }
        }
        // JavaScript runs: the host's handles are spent.
        self.epoch = self.epoch.wrapping_add(1);
        self.stack_memo = StackMemo::default();
        self.handlers.clear();
        self.frames.clear();
        self.outer_depth = 0;
        // Nothing runs, so nothing is in use. A frame has what calls before it left in the
        // registers it has not written, which a collection takes for its own.
        let unwritten = std::mem::take(&mut self.unwritten).min(self.regs.len());
        self.regs[..unwritten].fill(Val::UNDEFINED);
        let argc = match args {
            Params::Values(values) => {
                self.reserve(values.len());
                for (i, value) in values.iter().enumerate() {
                    self.regs[i] = self.import(program, value, 0)?;
                }
                values.len()
            }
            Params::Vals(vals) => self.pass_values(vals, 0),
        };
        self.open_frame(info, None, 0, argc, [Val::UNDEFINED; 3], &limits)?;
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

    /// Where the ids of functions loaded at runtime start, beside the main `program`.
    fn number_dynamic_functions(&mut self, program: &Program) {
        self.next_dynamic_func = program.funcs.len() as u32 + self.function_room;
        self.heap.dyn_fn_base = self.next_dynamic_func;
    }

    /// Collects, keeping realm objects named by the running frames and by closures.
    pub(crate) fn collect_heap(&mut self, pool: Pool<'_>, top: usize, limit: usize) -> Result<(), RunError> {
        self.collect_heap_keeping(Some(pool), top, limit, &[])
    }

    /// `collect_heap` where `keep` is in use too, in no register.
    #[cold]
    #[inline(never)]
    fn collect_heap_keeping(&mut self, pool: Option<Pool<'_>>, top: usize, limit: usize, keep: &[Val]) -> Result<(), RunError> {
        self.unwritten = self.unwritten.max(top);
        let mut roots = self.regs[..top].to_vec();
        roots.extend(keep);
        roots.extend(&self.heap.held);
        roots.push(self.current_realm);
        roots.push(self.run_realm);
        roots.extend(self.frames.iter().map(|frame| frame.realm));
        roots.extend(self.awaiting.iter().flat_map(Awaiting::values));
        for stack in &self.saved_call_stacks {
            roots.extend(stack.frames.iter().map(|frame| frame.realm));
            roots.extend(stack.awaiting.iter().flat_map(Awaiting::values));
            roots.push(stack.this);
            roots.push(stack.callee_val);
        }
        match self.heap.collect(&roots, limit) {
            Err(RunError::HeapLimit) => self.heap.dump_at_limit(pool, &roots, limit),
            result => result,
        }
    }

    fn run_any_inner<H: Host>(&mut self, program: &Program, func: u32, host: &H, limits: Limits, base: usize) -> Result<Val, RunError> {
        let prev_base = std::mem::replace(&mut self.entry_base, base);
        let prev_run_realm = self.run_realm;
        self.run_realm = self.current_realm;
        let prev_main = self.main_program;
        if program.func_base == 0 {
            self.main_program = Some(program as *const Program);
            if self.next_dynamic_func == 0 {
                self.number_dynamic_functions(program);
            }
        }
        let result = if self.preview_functions.is_some() {
            // Route every preview call through the checked frame entry below. Not the calls
            // of a function the host allowed itself, which are nested runs.
            self.run::<_, false>(program, func, host, limits, base)
        } else {
            self.run_loop(program, func, host, limits, base)
        };
        self.entry_base = prev_base;
        self.main_program = prev_main;
        self.run_realm = prev_run_realm;
        result
    }

    /// Sets `active_host`, `entry_base` and `main_program` for a run in `program` at `base`;
    /// `leave_dyn` must run before `host` or `program` is dropped.
    #[inline(always)]
    fn enter_dyn(&mut self, program: &Program, host: &dyn Host, base: usize) -> DynRun {
        let saved = DynRun {
            host: self.active_host,
            base: std::mem::replace(&mut self.entry_base, base),
            main: self.main_program,
        };
        // SAFETY: as in `run_any`; caller restores `saved` via `leave_dyn` before `host` drops.
        self.active_host = Some(unsafe {
            std::mem::transmute::<*const (dyn Host + '_), *const (dyn Host + 'static)>(host as *const dyn Host)
        });
        if program.func_base == 0 {
            self.main_program = Some(program as *const Program);
            if self.next_dynamic_func == 0 {
                self.number_dynamic_functions(program);
            }
        }
        saved
    }

    /// Runs `func` in the loop this run needs.
    #[inline(always)]
    fn run_loop<H: Host>(&mut self, program: &Program, func: u32, host: &H, limits: Limits, base: usize) -> Result<Val, RunError> {
        if cfg!(not(target_family = "wasm")) && self.counting {
            return self.run::<_, true>(program, func, host, limits, base);
        }
        #[cfg(feature = "threaded")]
        {
            threaded::run_threaded(self, program, func, host, limits, base)
        }
        #[cfg(not(feature = "threaded"))]
        {
            self.run::<_, false>(program, func, host, limits, base)
        }
    }

    #[inline(always)]
    fn leave_dyn(&mut self, saved: DynRun) {
        self.entry_base = saved.base;
        self.main_program = saved.main;
        self.active_host = saved.host;
    }

    #[inline(always)]
    fn run_any_dyn(&mut self, program: &Program, func: u32, host: &dyn Host, limits: Limits, base: usize) -> Result<Val, RunError> {
        let saved = self.enter_dyn(program, host, base);
        let result = self.run_loop(program, func, &host, limits, base);
        self.leave_dyn(saved);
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
    fn resolve_foreign<'a>(&self, current: &'a Program, global_func: u32) -> Result<(&'a Program, u32), RunError> {
        let main = self.main_program_ref(current);
        if (global_func as usize) < main.funcs.len() {
            return Ok((main, global_func));
        }
        for prog in &self.dynamic_programs {
            if let Some(local) = prog.is_local_func(global_func) {
                let prog: *const Program = &**prog;
                // SAFETY: a `Box<Program>` inside `self.dynamic_programs`, which is
                // append-only during a run and never moves its boxed allocations.
                return Ok((unsafe { &*prog }, local));
            }
        }
        Err(RunError::Fault(Fault::FunctionRange))
    }

    /// Calls a function belonging to a different `Program` (main <-> dynamic) with
    /// explicit argument values, returning its result or propagating JS throws via `Fault::HostThrow`.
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
        let argc = self.pass_values(values, top);
        self.call_foreign(current, host, limits, top, global_func, callee, captures, this, argc)
    }

    /// [`call_foreign_values`](Self::call_foreign_values) once the `argc` arguments are at
    /// `top`.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    fn call_foreign(
        &mut self,
        current: &Program,
        host: &dyn Host,
        limits: Limits,
        top: usize,
        global_func: u32,
        callee: Val,
        captures: Option<ClosureRec>,
        this: Val,
        argc: usize,
    ) -> Result<Val, RunError> {
        if vela_sys::stack::remaining().is_some_and(|left| left < NEST_STACK) {
            return Err(RunError::CallLimit);
        }
        let result = self.call_apart(current, host, limits, top, global_func, callee, captures, this, argc);
        self.nested_result(result)
    }

    /// [`call_foreign`](Self::call_foreign) with enough of the native stack left: a throw
    /// out of it is `Fault::NestedThrow`.
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    fn call_apart(
        &mut self,
        current: &Program,
        host: &dyn Host,
        limits: Limits,
        top: usize,
        global_func: u32,
        callee: Val,
        captures: Option<ClosureRec>,
        this: Val,
        argc: usize,
    ) -> Result<Val, RunError> {
        let (target, func) = self.foreign(current, global_func)?;
        let saved = self.interrupt(current, captures, this, callee);
        let result = self.run_passed(target, func, host, limits, top, callee, captures, this, argc);
        self.restore(saved);
        result
    }

    /// The program of function `global_func`, compiled if it was not, and its place there.
    #[inline(always)]
    fn foreign<'a>(&mut self, current: &'a Program, global_func: u32) -> Result<(&'a Program, u32), RunError> {
        let compiled = self.compiled(self.resolve_foreign(current, global_func)?.0, global_func)?;
        self.resolve_foreign(current, compiled)
    }

    /// Sets aside the run of `current`, whose call instruction at `fault_pc` enters a
    /// function of another program: [`restore`](Self::restore) puts it back.
    #[inline(always)]
    fn interrupt(&mut self, current: &Program, captures: Option<ClosureRec>, this: Val, callee_val: Val) -> Interrupted {
        // The frames above are this program's callers. The function making the foreign
        // call is the one running, so it has no frame yet: its call instruction is
        // `fault_pc` (the threaded handlers set it before they get here). Without it,
        // a stack captured in the other program never shows `eval` / `new Function` /
        // a required file.
        let root = self.stack_root();
        let room = std::mem::take(&mut self.spare_frames);
        let frames = std::mem::replace(&mut self.frames, room);
        let depth = frames.len();
        let task = self.heap.tasks.running.len();
        self.saved_call_stacks.push(SavedStack {
            program: current,
            frames,
            awaiting: std::mem::take(&mut self.awaiting),
            task,
            pc: self.fault_pc as u32,
            root,
            callee: captures.map_or(0, |rec| rec.identity),
            this,
            callee_val,
        });
        let saved = Interrupted {
            handlers: std::mem::take(&mut self.handlers),
            outer_depth: self.outer_depth,
            task_floor: self.task_floor,
            this_arg: self.this_arg,
            current_realm: self.current_realm,
            run_realm: self.run_realm,
            callee: self.callee,
            resume_mode: self.resume_mode,
            fault_pc: self.fault_pc,
            pending: self.heap.pending.take(),
            uncaught_frames: std::mem::take(&mut self.uncaught_frames),
        };
        self.outer_depth += depth + 1;
        self.task_floor = task;
        self.nesting += 1;
        saved
    }

    #[inline(always)]
    fn restore(&mut self, saved: Interrupted) {
        self.nesting -= 1;
        let (frames, awaiting) = self
            .saved_call_stacks
            .pop()
            .map(|stack| (stack.frames, stack.awaiting))
            .unwrap_or_default();
        self.spare_frames = std::mem::replace(&mut self.frames, frames);
        self.spare_frames.clear();
        self.handlers = saved.handlers;
        self.outer_depth = saved.outer_depth;
        self.task_floor = saved.task_floor;
        self.this_arg = saved.this_arg;
        self.current_realm = saved.current_realm;
        self.run_realm = saved.run_realm;
        self.callee = saved.callee;
        self.resume_mode = saved.resume_mode;
        self.fault_pc = saved.fault_pc;
        self.awaiting = awaiting;
        self.heap.pending = saved.pending;
        self.uncaught_frames = saved.uncaught_frames;
    }

    /// Runs function `func` of `target` with its frame at `base`, above every frame of the
    /// run `interrupt` set aside.
    #[allow(clippy::too_many_arguments)]
    fn run_call(
        &mut self,
        target: &Program,
        func: u32,
        host: &dyn Host,
        limits: Limits,
        base: usize,
        callee: Val,
        captures: Option<ClosureRec>,
        this: Val,
        values: &[Val],
    ) -> Result<Val, RunError> {
        let argc = self.pass_values(values, base);
        let result = self.run_passed(target, func, host, limits, base, callee, captures, this, argc);
        self.nested_result(result)
    }

    /// Opens a frame at `base` and sets per-call receiver, callee and realm.
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    fn prepare_call(
        &mut self,
        info: FuncInfo,
        captures: Option<ClosureRec>,
        base: usize,
        argc: usize,
        callee: Val,
        this: Val,
        realm: Val,
        limits: &Limits,
    ) -> Result<usize, RunError> {
        let top = self.open_frame(info, captures, base, argc, [callee, this, realm], limits)?;
        self.this_arg = this;
        if info.callee {
            self.callee = callee;
        }
        self.realms |= realm != Val::UNDEFINED;
        self.current_realm = realm;
        self.run_realm = realm;
        Ok(top)
    }

    /// Maps a nested JS throw back to `Fault::HostThrow` for the enclosing interpreter.
    #[inline(always)]
    fn nested_result(&mut self, result: Result<Val, RunError>) -> Result<Val, RunError> {
        match result {
            Ok(value) => Ok(value),
            Err(error) => {
                let thrown = self.nested_throw(error)?;
                self.thrown = Some(thrown);
                Err(RunError::Fault(Fault::HostThrow))
            }
        }
    }

    /// [`run_call`](Self::run_call) once the `argc` arguments are at `base`.
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    fn run_passed(
        &mut self,
        target: &Program,
        func: u32,
        host: &dyn Host,
        limits: Limits,
        base: usize,
        callee: Val,
        captures: Option<ClosureRec>,
        this: Val,
        argc: usize,
    ) -> Result<Val, RunError> {
        let info = target.funcs[func as usize].get();
        self.enter_realm(target, func + target.func_base, captures, false);
        let realm = self.current_realm;
        self.prepare_call(info, captures, base, argc, callee, this, realm, &limits)?;
        self.run_any_dyn(target, func, host, limits, base)
    }

    /// `array.map(f)` and its kin, the `argc` arguments at `top`: the loop's frame pushed
    /// there, as the frame of a call made from `ret_pc`, and `f` entered for the first
    /// element, to return to [Insn::EachNext]. `None`, with nothing done, for what only the
    /// prelude's function does: anything but an array and a function.
    #[allow(clippy::too_many_arguments)]
    fn each_begin(
        &mut self,
        program: &Program,
        host: &dyn Host,
        limits: Limits,
        each: Each,
        target: Val,
        argc: usize,
        base: usize,
        top: usize,
        ret_pc: usize,
        dst: u16,
    ) -> Result<Option<Made>, RunError> {
        if each.is_iter() {
            return self.iter_begin(program, host, limits, each, target, argc, base, top, ret_pc, dst);
        }
        let arg = |i: usize| if i < argc { self.regs[top + i] } else { Val::UNDEFINED };
        if let Some(stride) = each.stride() {
            let (callee, this) = (arg(0), arg(1));
            if self.function(callee).is_none() {
                return Ok(None);
            }
            if self.frames.len() >= limits.call_depth {
                return Err(RunError::CallLimit);
            }
            let Some(store) = self.heap.pinned_store(program.pool(), target, stride)? else {
                return Ok(None);
            };
            return self.each_start(
                program, host, limits, each, store, Val::UNDEFINED, target, callee, this, 0, 0, base, top, ret_pc, dst,
            );
        }
        // How many elements the loop starts past.
        let mut taken = 0;
        let (target, mut callee, mut second) = if each == Each::From {
            (arg(0), arg(1), arg(2))
        } else if each.is_group_by() {
            (arg(0), arg(1), Val::UNDEFINED)
        } else {
            (target, arg(0), arg(1))
        };
        let mut this = if each.reduces() || each.is_group_by() { Val::UNDEFINED } else { second };
        if self.function(callee).is_none() {
            let Some(ctor) = self.heap.constructor(callee).filter(|_| {
                self.heap.class_call(callee) == Some(ClassCall::Constructor)
            }) else {
                return Ok(None);
            };
            let Some((func, _)) = self.function(ctor) else {
                return Ok(None);
            };
            if self.heap.direct(func).and_then(|entry| entry.leaf).is_none() {
                return Ok(None);
            }
            callee = ctor;
            this = Val::UNDEFINED;
        }
        let len = if each == Each::From {
            // An array gives its items while it has more: its length may change.
            if self.heap.spreads_plainly(program.pool(), target)?
                && let V::Array(array) = target.unpack()
            {
                self.heap.array_len(array)
            } else if let Some(len) = self.heap.plain_array_like_len(program.pool(), target)? {
                len
            } else {
                return Ok(None);
            }
        } else if each.is_group_by() {
            if self.heap.spreads_plainly(program.pool(), target)?
                && let V::Array(array) = target.unpack()
            {
                self.heap.array_len(array)
            } else {
                return Ok(None);
            }
        } else if each.is_typed() {
            // `(mapper, thisArg, len, out)`, or `(reducer, acc, len, taken)`: the prelude
            // has looked at the view, and made what a `map` fills.
            if each.reduces() {
                taken = arg(3).as_int().and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
            }
            let Some(len) = arg(2).as_num() else {
                return Ok(None);
            };
            len as u32
        } else {
            let V::Array(array) = target.unpack() else {
                return Ok(None);
            };
            let makes = matches!(each, Each::Map | Each::Filter | Each::FlatMap);
            if makes && !self.heap.plain_array_species(target) {
                return Ok(None);
            }
            let len = self.heap.array_len(array);
            // Without a first value it is the first element. The prelude looks for one after a
            // hole, and throws for none.
            if each.reduces() && argc < 2 {
                let first = if each.backwards() { len.wrapping_sub(1) } else { 0 };
                let Some(item) = (first < len).then(|| self.heap.own_item(array, first)).flatten() else {
                    return Ok(None);
                };
                second = item;
                taken = 1;
            }
            len
        };
        if self.frames.len() >= limits.call_depth {
            return Err(RunError::CallLimit);
        }
        let result = match each.base() {
            Each::Map if each.is_typed() => arg(3),
            Each::From if target.as_array().is_some() => self.heap.new_array_reserving(std::iter::empty(), len as usize)?,
            Each::Map => self.heap.new_array_long(len)?,
            Each::From => self.heap.new_array((0..len).map(|_| Val::UNDEFINED))?,
            Each::Filter | Each::FlatMap => self.heap.new_array(std::iter::empty())?,
            Each::GroupBy => self.heap.new_object_proto(Val::NULL)?,
            Each::MapGroupBy => match self.heap.new_map()? {
                Some(map) => map,
                None => return Ok(None),
            },
            Each::Reduce | Each::ReduceRight => second,
            Each::Some => Val::bool(false),
            Each::Every => Val::bool(true),
            Each::FindIndex | Each::FindLastIndex => Val::num(-1.0),
            Each::Visit | Each::Find | Each::FindLast => Val::UNDEFINED,
            Each::Replace
            | Each::ReplaceAll
            | Each::ReplaceMatches
            | Each::Sort
            | Each::ToSorted
            | Each::IterToArray
            | Each::IterForEach
            | Each::IterReduce
            | Each::IterSome
            | Each::IterEvery
            | Each::IterFind
            | Each::JsonStringify
            | Each::MapVisit
            | Each::SetVisit
            | Each::TypedMap
            | Each::TypedVisit
            | Each::TypedFilter
            | Each::TypedSome
            | Each::TypedEvery
            | Each::TypedFind
            | Each::TypedFindIndex
            | Each::TypedReduce
            | Each::TypedReduceRight
            | Each::TypedFindLast
            | Each::TypedFindLastIndex => return Ok(None),
        };
        self.each_start(program, host, limits, each, target, result, Val::UNDEFINED, callee, this, len, taken, base, top, ret_pc, dst)
    }

    /// `target.replace(pattern, fn)` (and `replaceAll` when `every`): matches up front,
    /// packs each match's callback arguments into one array, and drives the callbacks
    /// through [Each::Replace] or [Each::ReplaceAll], which differ in the name traces show.
    #[allow(clippy::too_many_arguments)]
    fn replace_begin(
        &mut self,
        program: &Program,
        host: &dyn Host,
        limits: Limits,
        every: bool,
        target: Val,
        argc: usize,
        base: usize,
        top: usize,
        ret_pc: usize,
        dst: u16,
    ) -> Result<Option<Made>, RunError> {
        let &[pattern, callee, ..] = &self.regs[top..top + argc] else {
            return Ok(None);
        };
        if self.function(callee).is_none() {
            return Ok(None);
        }
        let V::Str(text) = target.unpack() else {
            return Ok(None);
        };
        if self.frames.len() >= limits.call_depth {
            return Err(RunError::CallLimit);
        }
        let pool = program.pool();
        // Single-match string replace needs no arrays: ARRAY = subject, ITEM = pattern, RESULT = pos.
        if !every && let V::Str(part) = pattern.unpack() {
            let pos = {
                let (t, p) = (value::units(pool, &self.heap, text), value::units(pool, &self.heap, part));
                t.find(p, 0)
            };
            let Some(pos) = pos else {
                return Ok(Some(Made::Value(target)));
            };
            return self.each_start(
                program,
                host,
                limits,
                Each::Replace,
                target,
                Val::num(pos as f64),
                pattern,
                callee,
                Val::UNDEFINED,
                1,
                0,
                base,
                top,
                ret_pc,
                dst,
            );
        }
        let mut all = std::mem::take(&mut self.heap.replace_matches);
        let captures = match self.heap.replaced(pool, target, pattern, every, false, &mut all) {
            Ok(Some(c)) => c,
            Ok(None) => {
                self.heap.put_replace_matches(all);
                return Ok(None);
            }
            Err(error) => {
                self.heap.put_replace_matches(all);
                return Err(error);
            }
        };
        if all.is_empty() {
            self.heap.put_replace_matches(all);
            return Ok(Some(Made::Value(target)));
        }
        let in_stride = (captures + 1) * 2;
        let count = all.len() / in_stride;
        let out_stride = captures + 3;
        // Nothing is collected before an instruction ends: the pieces need no root meanwhile.
        let matches = self.heap.new_array_reserving(std::iter::empty(), count * out_stride)?;
        for entry in all.chunks_exact(in_stride) {
            let matched = self.heap.substring(pool, text, entry[0], entry[1])?;
            self.heap.push_item(matches, matched)?;
            for cap in entry[2..].chunks_exact(2) {
                let group = if cap[0] == usize::MAX { Val::UNDEFINED } else { self.heap.substring(pool, text, cap[0], cap[1])? };
                self.heap.push_item(matches, group)?;
            }
            self.heap.push_item(matches, Val::count(entry[0] as u32))?;
            self.heap.push_item(matches, target)?;
        }
        self.heap.put_replace_matches(all);
        let result = self.heap.new_array_reserving(std::iter::empty(), count)?;
        self.each_start(
            program,
            host,
            limits,
            match pattern.unpack() {
                _ if !every => Each::Replace,
                V::Str(_) => Each::ReplaceAll,
                _ => Each::ReplaceMatches,
            },
            matches,
            result,
            Val::UNDEFINED,
            callee,
            Val::UNDEFINED,
            count as u32,
            0,
            base,
            top,
            ret_pc,
            dst,
        )
    }

    /// Pushes the synthetic frame for `each` and runs its first step.
    #[allow(clippy::too_many_arguments)]
    fn each_start(
        &mut self,
        program: &Program,
        host: &dyn Host,
        limits: Limits,
        each: Each,
        target: Val,
        result: Val,
        item: Val,
        callee: Val,
        this: Val,
        len: u32,
        taken: u32,
        base: usize,
        top: usize,
        ret_pc: usize,
        dst: u16,
    ) -> Result<Option<Made>, RunError> {
        use each_reg::*;
        self.reserve(top + FRAME);
        let regs = &mut self.regs[top..top + FRAME];
        regs[GIVEN] = Val::UNDEFINED;
        regs[RESULT] = result;
        regs[ITEM] = item;
        regs[ARRAY] = target;
        regs[CALLEE] = callee;
        regs[THIS] = this;
        regs[INDEX] = Val::int(if each.backwards() { len as i32 - taken as i32 } else { taken as i32 - 1 });
        regs[LEN] = Val::count(len);
        self.frames.push(Frame {
            closure: 0,
            ret_pc: ret_pc as u32,
            base: base as u32,
            top: top as u32,
            dst: dst.into(),
            realm: self.current_realm,
        });
        if each.guarded() {
            self.handlers.push(Catch {
                frames: self.frames.len() as u32,
                base: top as u32,
                top: (top + FRAME) as u32,
                pc: program.group_catch_pc() as u32,
                slot: GIVEN as u16,
                passes: true,
            });
        }
        // What the loop calls is called from here, not from what called the method.
        let here = std::mem::replace(&mut self.fault_pc, program.each_pc(each) - 1);
        let step = self.each_next(program, host, limits, each, top, None);
        self.fault_pc = here;
        let step = step.and_then(|step| match step {
            EachStep::Call { func, captures, argc } => {
                let (base, top, pc) = self.each_enter(program, &limits, each, top, func, captures, argc)?;
                Ok(Made::Entered { pc, base, top })
            }
            EachStep::Done(value) => Ok(Made::Value(value)),
        });
        if !matches!(step, Ok(Made::Entered { .. })) {
            if each.guarded() {
                self.handlers.pop();
            }
            if step.is_err() && each.stride().is_some() {
                self.heap.unpin_store(target);
            }
            self.frames.pop();
        }
        step.map(Some)
    }

    /// Enters `f` for [EachStep::Call] from the loop's frame at `at`, to return to
    /// [Insn::EachNext]: where to run on.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn each_enter(
        &mut self,
        program: &Program,
        limits: &Limits,
        each: Each,
        at: usize,
        func: u32,
        captures: Option<ClosureRec>,
        argc: usize,
    ) -> Result<(usize, usize, usize), RunError> {
        use each_reg::*;
        let callee = self.regs[at + CALLEE];
        let this = if each.is_iter() { Val::UNDEFINED } else { self.regs[at + THIS] };
        let ret_pc = program.each_pc(each);
        if let Some(leaf) = self.heap.direct(func).and_then(|entry| entry.leaf) {
            let args = at + FRAME;
            let value = leaf(&mut self.heap, program.pool(), this, &self.regs[args..args + argc]);
            if value != Val::UNINIT {
                self.regs[at + GIVEN] = value;
                return Ok((at, at + FRAME, ret_pc));
            }
            if let Some(error) = self.heap.failed.take() {
                return Err(error);
            }
        }
        // A function of another program is called from here, not from what called the method:
        // a trace shows the loop.
        let here = std::mem::replace(&mut self.fault_pc, ret_pc - 1);
        let entered =
            self.enter_passed(program, func, callee, captures, this, argc, at, at + FRAME, ret_pc, GIVEN as u32, limits, false);
        self.fault_pc = here;
        entered
    }

    /// The loop of `array.map(f)` and its kin, its frame at `at`, once `f` returned
    /// `given` (`None` before the first call): `f` entered for the next element, or what
    /// the method returns.
    pub(crate) fn each_next(
        &mut self,
        program: &Program,
        host: &dyn Host,
        limits: Limits,
        each: Each,
        at: usize,
        given: Option<Val>,
    ) -> Result<EachStep, RunError> {
        if each.is_iter() {
            return self.iter_next(program, host, limits, each, at, given);
        }
        use each_reg::*;
        let typed = each.is_typed();
        let each = each.base();
        let reg = |vm: &Self, i: usize| vm.regs[at + i];
        let index = reg(self, INDEX).as_num().unwrap_or(0.0) as i64;
        if let Some(given) = given {
            let result = reg(self, RESULT);
            match each {
                Each::From if reg(self, ARRAY).as_array().is_some() => self.heap.push_item(result, given)?,
                Each::Map if typed => {
                    let written = self.heap.typed_write(program.pool(), result, index as f64, given);
                    self.accessed(program, host, limits, at + FRAME, written.map(|()| Val::UNDEFINED))?;
                }
                Each::Map | Each::From => self.heap.put_own_item(result, index as u32, given),
                Each::Reduce | Each::ReduceRight => self.regs[at + RESULT] = given,
                Each::FlatMap if !self.heap.push_mapped(result, given)? => {
                    let flatten = self.heap.flatten();
                    let Some((func, captures)) = self.function(flatten) else {
                        return Err(RunError::Fault(Fault::NotFunction));
                    };
                    let args = [given, Val::num(0.0), result];
                    self.call_foreign_values(program, host, limits, at + FRAME, func, flatten, captures, Val::UNDEFINED, &args)?;
                }
                Each::Filter if given.truthy() => self.heap.push_item(result, reg(self, ITEM))?,
                Each::Some | Each::Every | Each::Find | Each::FindLast | Each::FindIndex | Each::FindLastIndex => {
                    if let Some(value) = each.found(given.truthy(), reg(self, ITEM), reg(self, INDEX)) {
                        return Ok(EachStep::Done(value));
                    }
                }
                Each::GroupBy => {
                    let key = if given.converts() {
                        if let Some(text) = self.heap.array_text(program.pool(), given) {
                            text
                        } else if let Some(Conversion::Text(text)) = self.heap.conversion(program.pool(), given, Hint::String)? {
                            text
                        } else {
                            let helper = self.heap.intrinsics[heap::TO_PROPERTY_KEY];
                            let (func, captures) = self.function(helper).ok_or(Fault::NotFunction)?;
                            match self.call_foreign_values(program, host, limits, at + FRAME, func, helper, captures, Val::UNDEFINED, &[given]) {
                                Ok(key) => key,
                                Err(error) => {
                                    self.close_group_iterator(program, host, limits, at);
                                    return Err(error);
                                }
                            }
                        }
                    } else {
                        given
                    };
                    self.heap.group_add(program.pool(), result, key, reg(self, ITEM))?;
                }
                Each::MapGroupBy => {
                    self.heap.map_group_add(program.pool(), result, given, reg(self, ITEM))?;
                }
                _ if each.replaces() => {
                    let text = if matches!(given.unpack(), V::Str(_) | V::Num(_) | V::Bool(_) | V::Undefined | V::Null) {
                        given
                    } else {
                        let helper = self.heap.intrinsics[heap::STRING_OF];
                        let (func, captures) = self.function(helper).ok_or(Fault::NotFunction)?;
                        self.call_foreign_values(program, host, limits, at + FRAME, func, helper, captures, Val::UNDEFINED, &[given])?
                    };
                    if let V::Str(subject) = reg(self, ARRAY).unpack() {
                        let pos = result.as_num().unwrap_or(0.0) as usize;
                        let matched_len = match reg(self, ITEM).unpack() {
                            V::Str(part) => value::units(program.pool(), &self.heap, part).len(),
                            _ => 0,
                        };
                        return self.replace_single(program.pool(), subject, pos, matched_len, text).map(EachStep::Done);
                    }
                    self.heap.push_item(result, text)?;
                }
                _ => {}
            }
        }
        let (target, callee) = (reg(self, ARRAY), reg(self, CALLEE));
        if let Some(stride) = each.stride() {
            let entry = target.as_array().and_then(|store| self.heap.entry_from(store, stride, (index + 1) as u32));
            let Some((i, key, value)) = entry else {
                self.heap.unpin_store(target);
                return Ok(EachStep::Done(Val::UNDEFINED));
            };
            self.regs[at + INDEX] = Val::count(i);
            let (func, captures) = self.function(callee).ok_or(Fault::NotFunction)?;
            let argc = self.pass_values(&[value, key, reg(self, ITEM)], at + FRAME);
            return Ok(EachStep::Call { func, captures, argc });
        }
        if (each == Each::From || each.is_group_by()) && let V::Array(array) = target.unpack() {
            self.regs[at + LEN] = Val::count(self.heap.array_len(array));
        }
        let len = reg(self, LEN).as_num().unwrap_or(0.0) as u32;
        if each.replaces() {
            if let V::Str(_) = target.unpack() {
                self.regs[at + INDEX] = Val::count(0);
                let (func, captures) = self.function(callee).ok_or(Fault::NotFunction)?;
                let argc = self.pass_values(&[reg(self, ITEM), reg(self, RESULT), target], at + FRAME);
                return Ok(EachStep::Call { func, captures, argc });
            }
            let V::Array(matches) = target.unpack() else {
                return Err(RunError::Fault(Fault::NotFunction));
            };
            let Some(i) = each.after(index, len) else {
                return self.replace_finish(program.pool(), matches, reg(self, RESULT), len).map(EachStep::Done);
            };
            let stride = (self.heap.array_len(matches) / len) as usize;
            let start = i as usize * stride;
            self.regs[at + INDEX] = Val::count(i);
            let (func, captures) = self.function(callee).ok_or(Fault::NotFunction)?;
            let args = at + FRAME;
            self.reserve(args + stride);
            self.regs[args..args + stride].copy_from_slice(&self.heap.elements(matches)[start..start + stride]);
            return Ok(EachStep::Call { func, captures, argc: stride });
        }
        let Some(mut i) = each.after(index, len) else {
            return Ok(EachStep::Done(reg(self, RESULT)));
        };
        let item = if each == Each::From || each.is_group_by() {
            if let V::Array(array) = target.unpack() && let Some(item) = self.heap.own_item(array, i) {
                item
            } else if each == Each::From && self.heap.is_plain_array_like(target) {
                Val::UNDEFINED
            } else {
                let at_i = Val::num(f64::from(i));
                self.missing_item(program, host, limits, at + FRAME, target, at_i, true)?
                    .unwrap_or(Val::UNDEFINED)
            }
        } else if typed {
            // Not there once the buffer shrank or went: `undefined`.
            self.heap.typed_read(target, f64::from(i))
        } else {
            let V::Array(array) = target.unpack() else {
                return Err(RunError::Fault(Fault::NotFunction));
            };
            loop {
                let at_i = Val::num(f64::from(i));
                if let Some(item) = self.heap.own_item(array, i) {
                    break item;
                }
                let next = if each.finds() { None } else { self.heap.past_holes(program.pool(), array, i, len, each.backwards()) };
                let next = match next {
                    Some(next) => next,
                    None => {
                        if let Some(item) = self.missing_item(program, host, limits, at + FRAME, target, at_i, each.finds())? {
                            break item;
                        }
                        i64::from(i) + if each.backwards() { -1 } else { 1 }
                    }
                };
                if each == Each::Map {
                    self.heap.leave_holes(reg(self, RESULT), i, next as u32);
                }
                if next < 0 || next >= i64::from(len) {
                    return Ok(EachStep::Done(reg(self, RESULT)));
                }
                i = next as u32;
            }
        };
        let index = Val::count(i);
        self.regs[at + INDEX] = index;
        self.regs[at + ITEM] = item;
        let (func, captures) = self.function(callee).ok_or(Fault::NotFunction)?;
        let args = at + FRAME;
        let argc = if each.reduces() {
            self.pass_values(&[reg(self, RESULT), item, index, target], args)
        } else if each == Each::From || each.is_group_by() {
            self.pass_values(&[item, index], args)
        } else {
            self.pass_values(&[item, index, target], args)
        };
        Ok(EachStep::Call { func, captures, argc })
    }

    /// Walks an iterator helper chain (`map`/`filter`/`take`/`drop` over an `ArrayIterator`
    /// backed by a real array) in one VM loop for `toArray`/`forEach`/`reduce`/`some`/`every`/`find`.
    /// Returns `Ok(None)` with nothing done if anything outside that fast set is met.
    #[allow(clippy::too_many_arguments)]
    fn iter_begin(
        &mut self,
        program: &Program,
        host: &dyn Host,
        limits: Limits,
        each: Each,
        target: Val,
        argc: usize,
        base: usize,
        top: usize,
        ret_pc: usize,
        dst: u16,
    ) -> Result<Option<Made>, RunError> {
        use each_reg::*;
        let term_fn = if each == Each::IterToArray {
            Val::UNDEFINED
        } else {
            let fn_val = if argc > 0 { self.regs[top] } else { Val::UNDEFINED };
            if !self.iter_callback(program, fn_val)? {
                return Ok(None);
            }
            fn_val
        };
        let Some((source, stages)) = self.heap.iter_chain_inspect(program.pool(), target)? else {
            return Ok(None);
        };
        for &(_, state) in &stages {
            let kind = self.heap.helper_slot_get(state, helper_slot::KIND).and_then(Val::as_int);
            if matches!(kind, Some(helper_slot::KIND_MAP | helper_slot::KIND_FILTER)) {
                let mapper = self.heap.helper_slot_get(state, helper_slot::MAPPER).unwrap_or(Val::UNDEFINED);
                if !self.iter_callback(program, mapper)? {
                    return Ok(None);
                }
            }
        }
        if self.frames.len() >= limits.call_depth {
            return Err(RunError::CallLimit);
        }
        let n = stages.len();
        let array_reg = if n == 0 {
            source
        } else {
            let mut flat = Vec::with_capacity(1 + n * 2);
            flat.push(source);
            for &(h, s) in &stages {
                flat.push(h);
                flat.push(s);
            }
            self.heap.new_array(flat.into_iter())?
        };
        let result = match each {
            Each::IterToArray => self.heap.new_array(std::iter::empty())?,
            Each::IterReduce => {
                if argc >= 2 {
                    self.regs[top + 1]
                } else {
                    Val::UNINIT
                }
            }
            Each::IterSome => Val::FALSE,
            Each::IterEvery => Val::TRUE,
            Each::IterForEach | Each::IterFind => Val::UNDEFINED,
            _ => return Ok(None),
        };
        self.reserve(top + FRAME);
        let regs = &mut self.regs[top..top + FRAME];
        regs[GIVEN] = Val::UNDEFINED;
        regs[RESULT] = result;
        regs[ITEM] = Val::UNDEFINED;
        regs[ARRAY] = array_reg;
        regs[CALLEE] = Val::UNDEFINED;
        regs[THIS] = term_fn;
        regs[INDEX] = Val::count(0);
        regs[LEN] = Val::int(n as i32);
        self.frames.push(Frame {
            closure: 0,
            ret_pc: ret_pc as u32,
            base: base as u32,
            top: top as u32,
            dst: dst.into(),
            realm: self.current_realm,
        });
        self.handlers.push(Catch {
            frames: self.frames.len() as u32,
            base: top as u32,
            top: (top + FRAME) as u32,
            pc: program.iter_catch_pc() as u32,
            slot: GIVEN as u16,
            passes: true,
        });
        // What the loop calls is called from here, not from what called the method.
        let here = std::mem::replace(&mut self.fault_pc, program.each_pc(each) - 1);
        let step = self.iter_next(program, host, limits, each, top, None);
        self.fault_pc = here;
        match step {
            Ok(EachStep::Done(value)) => {
                self.handlers.pop();
                self.frames.pop();
                Ok(Some(Made::Value(value)))
            }
            Err(error) => {
                self.handlers.pop();
                self.frames.pop();
                // The library's own code says so, with its frame: the argument is back in
                // place for it, and the iterator done.
                if matches!(error, RunError::Fault(Fault::ReduceEmpty)) {
                    self.regs[top] = term_fn;
                    return Ok(None);
                }
                Err(error)
            }
            Ok(EachStep::Call { func, captures, argc }) => match self.each_enter(program, &limits, each, top, func, captures, argc) {
                Ok((base, top, pc)) => Ok(Some(Made::Entered { pc, base, top })),
                Err(error) => {
                    self.handlers.pop();
                    self.frames.pop();
                    self.iter_finish_stages(top, 0, n);
                    Err(error)
                }
            },
        }
    }

    /// Whether an iterator loop may call `f` itself: a function of this program that runs
    /// in a frame, so its throw reaches the loop's handler and the source is closed.
    fn iter_callback(&mut self, program: &Program, f: Val) -> Result<bool, RunError> {
        if !self.heap.enterable(f) || self.heap.class_call(f).is_some() {
            return Ok(false);
        }
        let Some((func, _)) = self.function(f) else {
            return Ok(false);
        };
        if self.heap.direct(func).is_some_and(|entry| entry.leaf.is_some()) {
            return Ok(false);
        }
        let func = self.compiled(program, func)?;
        Ok(program.is_local_func(func).is_some())
    }

    #[inline(always)]
    fn iter_stages(&self, at: usize) -> usize {
        match self.regs[at + each_reg::ARRAY].unpack() {
            V::Array(chain) => (self.heap.array_len(chain) as usize).saturating_sub(1) / 2,
            _ => 0,
        }
    }

    #[inline(always)]
    fn iter_source(&self, at: usize) -> Val {
        let reg = self.regs[at + each_reg::ARRAY];
        match reg.unpack() {
            V::Array(chain) => self.heap.elements(chain)[0],
            _ => reg,
        }
    }

    #[inline(always)]
    fn iter_helper(&self, at: usize, k: usize) -> Val {
        let V::Array(chain) = self.regs[at + each_reg::ARRAY].unpack() else {
            unreachable!("stage index requires chain array");
        };
        self.heap.elements(chain)[1 + 2 * k]
    }

    #[inline(always)]
    fn iter_state(&self, at: usize, k: usize) -> Val {
        let V::Array(chain) = self.regs[at + each_reg::ARRAY].unpack() else {
            unreachable!("stage index requires chain array");
        };
        self.heap.elements(chain)[2 + 2 * k]
    }

    fn iter_finish_stages(&mut self, at: usize, from: usize, to: usize) {
        for s in from..to {
            let st = self.iter_state(at, s);
            self.heap.helper_slot_set(st, helper_slot::PHASE, Val::int(helper_slot::PHASE_DONE));
            self.heap.helper_slot_set(st, helper_slot::RUNNING, Val::FALSE);
        }
    }

    /// Closes the chain starting below stage `close_from` (`0` = source, `k > 0` = `helper[k - 1]`).
    /// Fast path marks helpers done in Rust when every `return` is unpatched and the source has none;
    /// otherwise calls the prelude's `closeNormal` or `closeAbrupt`.
    fn iter_close(
        &mut self,
        program: &Program,
        host: &dyn Host,
        limits: Limits,
        at: usize,
        close_from: usize,
        abrupt: bool,
    ) -> Result<(), RunError> {
        let mut fast = true;
        let mut stop = 0usize;
        for j in (0..close_from).rev() {
            let h = self.iter_helper(at, j);
            if !self.heap.helper_return_is_default(h) {
                fast = false;
                break;
            }
            let st = self.iter_state(at, j);
            if self.heap.helper_slot_get(st, helper_slot::PHASE).and_then(Val::as_int) == Some(helper_slot::PHASE_DONE) {
                stop = j + 1;
                break;
            }
        }
        if fast && stop == 0 {
            let source = self.iter_source(at);
            if !self.heap.source_return_is_absent(source) {
                fast = false;
            }
        }
        if fast {
            for j in stop..close_from {
                let st = self.iter_state(at, j);
                self.heap.helper_slot_set(st, helper_slot::PHASE, Val::int(helper_slot::PHASE_DONE));
            }
            return Ok(());
        }
        let target = if close_from == 0 {
            self.iter_source(at)
        } else {
            self.iter_helper(at, close_from - 1)
        };
        let closer = self.heap.intrinsics[if abrupt { heap::HELPER_CLOSE_ABRUPT } else { heap::HELPER_CLOSE_NORMAL }];
        let (func, captures) = self.function(closer).ok_or(Fault::NotFunction)?;
        self.call_foreign_values(program, host, limits, at + each_reg::FRAME, func, closer, captures, Val::UNDEFINED, &[target])?;
        Ok(())
    }

    fn iter_pull_array(
        &mut self,
        program: &Program,
        host: &dyn Host,
        limits: Limits,
        at: usize,
    ) -> Result<Option<Val>, RunError> {
        let source = self.iter_source(at);
        match self.heap.array_iter_pull(program.pool(), source)? {
            ArrayIterPull::Done => Ok(None),
            ArrayIterPull::Item(val) => Ok(Some(val)),
            ArrayIterPull::Missing { items, index, kind } => {
                self.regs[at + each_reg::LEN] = Val::int(-1);
                let val = self
                    .missing_item(program, host, limits, at + each_reg::FRAME, items, Val::count(index), true)?
                    .unwrap_or(Val::UNDEFINED);
                if kind == 0 {
                    Ok(Some(val))
                } else {
                    Ok(Some(self.heap.new_array([Val::count(index), val].into_iter())?))
                }
            }
        }
    }

    /// One step of the iterator helper chain state machine, after a callback returned `given`
    /// (`None` on entry from `iter_begin`).
    fn iter_next(
        &mut self,
        program: &Program,
        host: &dyn Host,
        limits: Limits,
        each: Each,
        at: usize,
        given: Option<Val>,
    ) -> Result<EachStep, RunError> {
        use each_reg::{INDEX, *};
        use helper_slot::*;
        enum Cursor {
            Pull(usize),
            Push(usize, Val),
            End(usize),
        }
        let n = self.iter_stages(at);
        let mut cursor = match given {
            None => Cursor::Pull(n),
            Some(given_val) => {
                let active = self.regs[at + LEN].as_int().unwrap_or(0) as usize;
                if active < n {
                    let st = self.iter_state(at, active);
                    let kind = self.heap.helper_slot_get(st, KIND).and_then(Val::as_int).unwrap_or(0);
                    if kind == KIND_MAP {
                        self.heap.helper_slot_set(st, PHASE, Val::int(PHASE_YIELD));
                        self.heap.helper_slot_set(st, RUNNING, Val::FALSE);
                        Cursor::Push(active + 1, given_val)
                    } else if given_val.truthy() {
                        self.heap.helper_slot_set(st, PHASE, Val::int(PHASE_YIELD));
                        self.heap.helper_slot_set(st, RUNNING, Val::FALSE);
                        Cursor::Push(active + 1, self.regs[at + ITEM])
                    } else {
                        Cursor::Pull(active)
                    }
                } else {
                    match each {
                        Each::IterForEach => Cursor::Pull(n),
                        Each::IterReduce => {
                            self.regs[at + RESULT] = given_val;
                            Cursor::Pull(n)
                        }
                        Each::IterSome => {
                            if given_val.truthy() {
                                self.iter_close(program, host, limits, at, n, false)?;
                                return Ok(EachStep::Done(Val::TRUE));
                            }
                            Cursor::Pull(n)
                        }
                        Each::IterEvery => {
                            if !given_val.truthy() {
                                self.iter_close(program, host, limits, at, n, false)?;
                                return Ok(EachStep::Done(Val::FALSE));
                            }
                            Cursor::Pull(n)
                        }
                        Each::IterFind => {
                            if given_val.truthy() {
                                let found = self.regs[at + ITEM];
                                self.iter_close(program, host, limits, at, n, false)?;
                                return Ok(EachStep::Done(found));
                            }
                            Cursor::Pull(n)
                        }
                        _ => Cursor::Pull(n),
                    }
                }
            }
        };
        loop {
            match cursor {
                Cursor::Pull(mut s) => {
                    let mut ended_at = None;
                    while s > 0 {
                        let k = s - 1;
                        let st = self.iter_state(at, k);
                        if self.heap.helper_slot_get(st, PHASE).and_then(Val::as_int) == Some(PHASE_DONE) {
                            ended_at = Some(k + 1);
                            break;
                        }
                        self.heap.helper_slot_set(st, RUNNING, Val::TRUE);
                        let kind = self.heap.helper_slot_get(st, KIND).and_then(Val::as_int).unwrap_or(0);
                        if kind == KIND_TAKE && self.heap.helper_slot_get(st, LEFT).and_then(Val::as_num) == Some(0.0) {
                            self.heap.helper_slot_set(st, PHASE, Val::int(PHASE_DONE));
                            self.regs[at + LEN] = Val::int(k as i32);
                            if let Err(error) = self.iter_close(program, host, limits, at, k, false) {
                                self.iter_finish_stages(at, k, n);
                                return Err(error);
                            }
                            let st = self.iter_state(at, k);
                            self.heap.helper_slot_set(st, RUNNING, Val::FALSE);
                            ended_at = Some(k + 1);
                            break;
                        }
                        s = k;
                    }
                    if let Some(up) = ended_at {
                        cursor = Cursor::End(up);
                        continue;
                    }
                    match self.iter_pull_array(program, host, limits, at) {
                        Ok(Some(val)) => cursor = Cursor::Push(0, val),
                        Ok(None) => cursor = Cursor::End(0),
                        Err(error) => {
                            self.iter_finish_stages(at, 0, n);
                            return Err(error);
                        }
                    }
                }
                Cursor::End(s) => {
                    self.iter_finish_stages(at, s, n);
                    if each == Each::IterReduce && self.regs[at + RESULT] == Val::UNINIT {
                        return Err(RunError::Fault(Fault::ReduceEmpty));
                    }
                    return Ok(EachStep::Done(self.regs[at + RESULT]));
                }
                Cursor::Push(s, val) => {
                    if s < n {
                        let st = self.iter_state(at, s);
                        let kind = self.heap.helper_slot_get(st, KIND).and_then(Val::as_int).unwrap_or(0);
                        match kind {
                            KIND_TAKE => {
                                let left = self.heap.helper_slot_get(st, LEFT).and_then(Val::as_num).unwrap_or(0.0);
                                self.heap.helper_slot_set(st, LEFT, Val::num(left - 1.0));
                                self.heap.helper_slot_set(st, PHASE, Val::int(PHASE_YIELD));
                                self.heap.helper_slot_set(st, RUNNING, Val::FALSE);
                                cursor = Cursor::Push(s + 1, val);
                            }
                            KIND_DROP => {
                                let left = self.heap.helper_slot_get(st, LEFT).and_then(Val::as_num).unwrap_or(0.0);
                                if left > 0.0 {
                                    self.heap.helper_slot_set(st, LEFT, Val::num(left - 1.0));
                                    cursor = Cursor::Pull(s);
                                } else {
                                    self.heap.helper_slot_set(st, PHASE, Val::int(PHASE_YIELD));
                                    self.heap.helper_slot_set(st, RUNNING, Val::FALSE);
                                    cursor = Cursor::Push(s + 1, val);
                                }
                            }
                            KIND_MAP | KIND_FILTER => {
                                let idx = self.heap.helper_slot_get(st, helper_slot::INDEX).and_then(Val::as_num).unwrap_or(0.0);
                                self.heap.helper_slot_set(st, helper_slot::INDEX, Val::num(idx + 1.0));
                                let mapper = self.heap.helper_slot_get(st, MAPPER).unwrap_or(Val::UNDEFINED);
                                self.regs[at + CALLEE] = mapper;
                                self.regs[at + ITEM] = val;
                                self.regs[at + LEN] = Val::int(s as i32);
                                let (func, captures) = self.function(mapper).ok_or(Fault::NotFunction)?;
                                let argc = self.pass_values(&[val, Val::num(idx)], at + FRAME);
                                return Ok(EachStep::Call { func, captures, argc });
                            }
                            _ => return Err(RunError::Fault(Fault::ObjectRange)),
                        }
                    } else {
                        match each {
                            Each::IterToArray => {
                                let result = self.regs[at + RESULT];
                                self.heap.push_item(result, val)?;
                                cursor = Cursor::Pull(n);
                            }
                            Each::IterReduce => {
                                let acc = self.regs[at + RESULT];
                                if acc == Val::UNINIT {
                                    self.regs[at + RESULT] = val;
                                    self.regs[at + INDEX] = Val::count(1);
                                    cursor = Cursor::Pull(n);
                                } else {
                                    let idx = self.regs[at + INDEX].as_num().unwrap_or(0.0);
                                    self.regs[at + INDEX] = Val::num(idx + 1.0);
                                    let reducer = self.regs[at + THIS];
                                    self.regs[at + CALLEE] = reducer;
                                    self.regs[at + ITEM] = val;
                                    self.regs[at + LEN] = Val::int(n as i32);
                                    let (func, captures) = self.function(reducer).ok_or(Fault::NotFunction)?;
                                    let argc = self.pass_values(&[acc, val, Val::num(idx)], at + FRAME);
                                    return Ok(EachStep::Call { func, captures, argc });
                                }
                            }
                            Each::IterForEach | Each::IterSome | Each::IterEvery | Each::IterFind => {
                                let idx = self.regs[at + INDEX].as_num().unwrap_or(0.0);
                                self.regs[at + INDEX] = Val::num(idx + 1.0);
                                let callee = self.regs[at + THIS];
                                self.regs[at + CALLEE] = callee;
                                self.regs[at + ITEM] = val;
                                self.regs[at + LEN] = Val::int(n as i32);
                                let (func, captures) = self.function(callee).ok_or(Fault::NotFunction)?;
                                let argc = self.pass_values(&[val, Val::num(idx)], at + FRAME);
                                return Ok(EachStep::Call { func, captures, argc });
                            }
                            _ => return Err(RunError::Fault(Fault::ObjectRange)),
                        }
                    }
                }
            }
        }
    }

    /// Handles a throw from a callback inside an iterator helper chain: closes the throwing
    /// stage's underlying iterator, marks outer stages done, pops the synthetic frame, and
    /// rethrows the original value.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    pub(crate) fn iter_catch(
        &mut self,
        program: &Program,
        host: &dyn Host,
        limits: Limits,
        at: usize,
    ) -> Result<(usize, usize, usize), RunError> {
        let err = self.regs[at + each_reg::GIVEN];
        let n = self.iter_stages(at);
        let active = (self.regs[at + each_reg::LEN].as_int().unwrap_or(0) as usize).min(n);
        self.iter_close(program, host, limits, at, active, true)?;
        self.iter_finish_stages(at, active, n);
        self.frames.pop();
        self.restore_realm();
        self.throw_value(program, err, limits)
    }

    /// Closes the implicit `ArrayIterator` of `Object.groupBy` / `Map.groupBy` if a
    /// `return` property was added to its prototype chain during iteration.
    fn close_group_iterator(&mut self, program: &Program, host: &dyn Host, limits: Limits, at: usize) {
        if self.heap.array_iteration_holds() {
            return;
        }
        let proto = self.heap.intrinsics[heap::ARRAY_ITERATOR_PROTO];
        if proto == Val::UNDEFINED || self.heap.source_return_is_absent(proto) {
            return;
        }
        let target = self.regs[at + each_reg::ARRAY];
        let index = self.regs[at + each_reg::INDEX].as_num().unwrap_or(0.0);
        let iter = match self.heap.builtin_array_iterator(target, 0) {
            Some(iter) => {
                if let Some(obj) = iter.as_object().and_then(|i| self.heap.objects.get(i)) {
                    let next = (index as i64 + 1).max(0) as u32;
                    if let Some(slot) = self.heap.slots.data.get_mut(obj.start as usize + 1) {
                        *slot = Val::count(next);
                    }
                }
                iter
            }
            None => match self.heap.new_object_proto(proto) {
                Ok(iter) => iter,
                Err(_) => return,
            },
        };
        let closer = self.heap.intrinsics[heap::HELPER_CLOSE_ABRUPT];
        if let Some((func, captures)) = self.function(closer) {
            let saved_thrown = self.thrown.take();
            let _ = self.call_foreign_values(
                program,
                host,
                limits,
                at + each_reg::FRAME,
                func,
                closer,
                captures,
                Val::UNDEFINED,
                &[iter],
            );
            self.thrown = saved_thrown;
        }
    }

    /// Handles a throw from the callback of `Object.groupBy` or `Map.groupBy`: closes the
    /// implicit array iterator if `return` was added mid-loop, then rethrows. And of a
    /// collection's `forEach`, whose store is let go.
    pub(crate) fn group_catch(
        &mut self,
        program: &Program,
        host: &dyn Host,
        limits: Limits,
        at: usize,
    ) -> Result<(usize, usize, usize), RunError> {
        let err = self.regs[at + each_reg::GIVEN];
        // Nothing for the array of a `groupBy`, which is no store.
        self.heap.unpin_store(self.regs[at + each_reg::ARRAY]);
        self.close_group_iterator(program, host, limits, at);
        self.frames.pop();
        self.restore_realm();
        self.throw_value(program, err, limits)
    }

    /// Builds the result of a single string-pattern `replace(pattern, fn)` with `TextBuf`.
    fn replace_single(
        &mut self,
        pool: Pool<'_>,
        subject: value::S,
        pos: usize,
        matched_len: usize,
        given: Val,
    ) -> Result<Val, RunError> {
        let subject_len = value::units(pool, &self.heap, subject).len();
        let mut out = self.heap.take_text_buf(subject_len);
        out.push_part(value::units(pool, &self.heap, subject), 0..pos);
        match given.unpack() {
            V::Str(s) => out.push_str(value::units(pool, &self.heap, s)),
            _ => {
                let converted = self.heap.to_units(pool, given)?;
                out.push_units(&converted);
            }
        }
        out.push_part(value::units(pool, &self.heap, subject), pos + matched_len..subject_len);
        out.finish(&mut self.heap)
    }

    /// Joins the subject pieces between matches with the collected replacement values.
    fn replace_finish(&mut self, pool: Pool<'_>, matches: u32, result: Val, len: u32) -> Result<Val, RunError> {
        let V::Array(results) = result.unpack() else {
            return Err(RunError::Fault(Fault::ArrayRange));
        };
        let stride = (self.heap.array_len(matches) / len) as usize;
        let subject = self.heap.elements(matches)[stride - 1];
        let V::Str(text) = subject.unpack() else {
            return Err(RunError::Fault(Fault::ArrayRange));
        };
        let text_len = value::units(pool, &self.heap, text).len();
        let mut out = self.heap.take_text_buf(text_len);
        let mut next = 0usize;
        for i in 0..len as usize {
            let base = i * stride;
            let (matched, pos, given) = {
                let elems = self.heap.elements(matches);
                (elems[base], elems[base + stride - 2].as_num().unwrap_or(0.0) as usize, self.heap.elements(results)[i])
            };
            let matched_len = match matched.unpack() {
                V::Str(s) => value::units(pool, &self.heap, s).len(),
                _ => 0,
            };
            out.push_part(value::units(pool, &self.heap, text), next..pos);
            match given.unpack() {
                V::Str(s) => out.push_str(value::units(pool, &self.heap, s)),
                _ => {
                    let converted = self.heap.to_units(pool, given)?;
                    out.push_units(&converted);
                }
            }
            next = pos + matched_len;
        }
        out.push_part(value::units(pool, &self.heap, text), next..text_len);
        out.finish(&mut self.heap)
    }

    /// The prelude's `sortItems(items, compare, byText, kind)`: sorts `items` in place when
    /// it can (`true`), returns `false` with nothing done when `items` needs a compacted copy,
    /// returns a private array of the sorted items if `items` could no longer take them
    /// directly, or `None` when `compare` is no plain function.
    fn sort_items(
        &mut self,
        current: &Program,
        host: &dyn Host,
        limits: Limits,
        top: usize,
        argc: usize,
    ) -> Result<Option<Val>, RunError> {
        let &[array, compare, by_text, kind] = &self.regs[top..top + argc] else {
            return Ok(None);
        };
        let Some(kind) = kind.as_num().and_then(sort::Kind::from_number) else {
            return Ok(None);
        };
        let V::Array(index) = array.unpack() else {
            return Ok(Some(Val::FALSE));
        };
        if !self.heap.sorts_as_is(index) {
            return Ok(Some(Val::FALSE));
        }
        if by_text == Val::TRUE && self.heap.sort_by_text(current.pool(), index)? {
            return Ok(Some(Val::TRUE));
        }
        let Some((func, captures)) = self.function(compare) else {
            return Ok(None);
        };
        if vela_sys::stack::remaining().is_some_and(|left| left < NEST_STACK) {
            return Err(RunError::CallLimit);
        }
        let (program, func) = self.foreign(current, func)?;
        let mut items = self.heap.elements(index).to_vec();
        if self.sort_numeric(program, func, compare, host, kind, &mut items)? {
            self.heap.put_elements(index, &items);
            return Ok(Some(Val::TRUE));
        }
        // Root `items` in a private array for `Kind::Array` so GC keeps them alive even if
        // the comparator removes them from `array`; `Copy` and `Typed` are already private.
        let (private, base) = if kind == sort::Kind::Array {
            let private = self.heap.new_array(items.iter().copied())?;
            self.reserve(top + argc + 1);
            self.regs[top + argc] = private;
            (Some(private), top + argc + 1)
        } else {
            (None, top + argc)
        };
        let saved = self.interrupt(current, captures, Val::UNDEFINED, Val::UNDEFINED);
        // Show `Array.sort` / `Array.toSorted` under a throwing comparator at zero per-compare cost.
        if let Some(each) = match kind {
            sort::Kind::Array => Some(Each::Sort),
            sort::Kind::Copy => Some(Each::ToSorted),
            sort::Kind::Typed => None,
        } && let Some(stack) = self.saved_call_stacks.last_mut()
        {
            stack.pc = (current.each_pc(each) - 1) as u32;
        }
        let to_num = |vm: &mut Vm, order: Val| -> Result<f64, RunError> {
            if let V::Num(order) = order.unpack() {
                return Ok(order);
            }
            let order = if matches!(order.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_)) {
                // `+order`.
                let helper = vm.heap.intrinsics[heap::OBJECT_OPERATOR];
                let (func, captures) = vm.function(helper).ok_or(Fault::NotFunction)?;
                let args = [Val::num(17.0), order, Val::UNDEFINED];
                vm.call_foreign_values(current, host, limits, base, func, helper, captures, Val::UNDEFINED, &args)?
            } else {
                order
            };
            value::to_number(current.pool(), &vm.heap, order)
        };
        #[cfg(feature = "threaded")]
        let sorted: Result<(), RunError> = if !self.counting && self.preview_functions.is_none() {
            let mut session = CallSession::new(self, program, func, host, limits, base, compare, captures, Val::UNDEFINED);
            sort::sort(&mut items, kind, |a, b| {
                let order = session.call(&[a, b])?;
                if let V::Num(order) = order.unpack() {
                    return Ok(order);
                }
                session.flush_steps();
                to_num(session.vm(), order)
            })
        } else {
            sort::sort(&mut items, kind, |a, b| {
                let order = self.run_call(program, func, host, limits, base, compare, captures, Val::UNDEFINED, &[a, b])?;
                to_num(self, order)
            })
        };
        #[cfg(not(feature = "threaded"))]
        let sorted: Result<(), RunError> = sort::sort(&mut items, kind, |a, b| {
            let order = self.run_call(program, func, host, limits, base, compare, captures, Val::UNDEFINED, &[a, b])?;
            to_num(self, order)
        });
        self.restore(saved);
        sorted?;
        if let Some(private) = private {
            if self.heap.write_sorted(index, &items) {
                return Ok(Some(Val::TRUE));
            }
            if let V::Array(priv_index) = private.unpack() {
                self.heap.put_elements(priv_index, &items);
            }
            return Ok(Some(private));
        }
        self.heap.put_elements(index, &items);
        Ok(Some(Val::TRUE))
    }

    /// `JSON.stringify(value, replacerFn, space)` driven in Rust with `CallSession` for
    /// `replacerFn`. Decides before any write or call; returns `Ok(None)` for boxed `space`
    /// or non-plain replacer functions so the prelude runs untouched.
    // Apart from its caller, whose native frame every nested run would pay for.
    #[inline(never)]
    fn json_stringify_replacer(
        &mut self,
        current: &Program,
        host: &dyn Host,
        limits: Limits,
        argc: usize,
        top: usize,
    ) -> Result<Option<Val>, RunError> {
        if argc < 2 {
            return Ok(None);
        }
        let value = self.regs[top];
        let replacer = self.regs[top + 1];
        let space = if argc >= 3 { self.regs[top + 2] } else { Val::UNDEFINED };
        if matches!(space.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_)) {
            return Ok(None);
        }
        if self.heap.needs_new(replacer)
            || self.heap.class_call(replacer).is_some()
            || self.heap.proxy_id(replacer).is_some()
        {
            return Ok(None);
        }
        let Some((func, captures)) = self.function(replacer) else {
            return Ok(None);
        };
        if self.heap.direct(func).is_some()
            || self.heap.fn_meta(current.pool(), func).is_some_and(|m| m.generator || m.is_async)
        {
            return Ok(None);
        }
        if self.heap.intrinsics[heap::IS_RAW_JSON_SLOT] == Val::UNDEFINED
            || self.heap.intrinsics[heap::JSON_CIRCLE_ERROR] == Val::UNDEFINED
            || self.heap.intrinsics[heap::OBJECT_KEYS] == Val::UNDEFINED
            || self.heap.intrinsics[heap::PRIMITIVE_SLOT] == Val::UNDEFINED
        {
            return Ok(None);
        }
        if vela_sys::stack::remaining().is_some_and(|left| left < NEST_STACK) {
            return Err(RunError::CallLimit);
        }
        let (replacer_prog, replacer_func) = self.foreign(current, func)?;
        let pool = current.pool();
        let primitive_atom = self.heap.key(pool, self.heap.intrinsics[heap::PRIMITIVE_SLOT])?;
        let raw_json_atom = self.heap.key(pool, self.heap.intrinsics[heap::IS_RAW_JSON_SLOT])?;
        const RAW_JSON_UNITS: [u16; 7] = [
            b'r' as u16, b'a' as u16, b'w' as u16, b'J' as u16, b'S' as u16, b'O' as u16, b'N' as u16,
        ];
        let raw_prop_atom = self.heap.atom(pool, &RAW_JSON_UNITS);
        let empty_atom = self.heap.atom(pool, &[]);

        let wrapper = self.heap.new_object(1)?;
        self.heap.define(pool, wrapper, empty_atom, value, shape::DATA)?;
        let stack_arr = self.heap.new_array_reserving(std::iter::empty(), 8)?;
        let path_arr = self.heap.new_array_reserving(std::iter::empty(), 8)?;
        let keep_arr = self.heap.new_array([wrapper].into_iter())?;

        self.reserve(top + argc + 5);
        self.regs[top + argc] = stack_arr;
        self.regs[top + argc + 1] = path_arr;
        self.regs[top + argc + 2] = keep_arr;
        self.regs[top + argc + 3] = Val::UNDEFINED;
        self.regs[top + argc + 4] = Val::UNDEFINED;
        let key_slot = top + argc + 3;
        let val_slot = top + argc + 4;
        let call_base = top + argc + 5;

        let mut bufs = self.heap.json_buffers.take().unwrap_or_default();
        bufs.init_space(&self.heap, pool, space);

        // A frame for `JSON.stringify` itself, called from `fault_pc`, for traces.
        self.frames.push(Frame {
            closure: 0,
            ret_pc: self.fault_pc as u32 + 1,
            base: self.frame_base() as u32,
            top: top as u32,
            dst: 0,
            realm: self.current_realm,
        });
        let saved = self.interrupt(current, captures, Val::UNDEFINED, Val::UNDEFINED);
        if let Some(stack) = self.saved_call_stacks.last_mut() {
            stack.pc = (current.each_pc(Each::JsonStringify) - 1) as u32;
        }
        let emitted = {
            #[cfg(feature = "threaded")]
            let caller = if !self.counting && self.preview_functions.is_none() {
                ReplacerCall::Session(CallSession::new(
                    self,
                    replacer_prog,
                    replacer_func,
                    host,
                    limits,
                    call_base,
                    replacer,
                    captures,
                    Val::UNDEFINED,
                ))
            } else {
                ReplacerCall::Run {
                    vm: self,
                    program: replacer_prog,
                    func: replacer_func,
                    host,
                    limits,
                    base: call_base,
                    callee: replacer,
                    captures,
                }
            };
            #[cfg(not(feature = "threaded"))]
            let caller = ReplacerCall::Run {
                vm: self,
                program: replacer_prog,
                func: replacer_func,
                host,
                limits,
                base: call_base,
                callee: replacer,
                captures,
            };
            let mut walker = JsonReplacer {
                caller,
                replacer,
                current,
                host,
                limits,
                bufs: &mut bufs,
                stack_arr,
                path_arr,
                keep_arr,
                key_slot,
                val_slot,
                call_base,
                primitive_atom,
                raw_json_atom,
                raw_prop_atom,
            };
            walker.serialize_root(wrapper, value)
        };
        self.restore(saved);
        self.frames.pop();
        let result = match emitted {
            Ok(true) => bufs.finish(&mut self.heap).map(Some),
            Ok(false) => Ok(Some(Val::UNDEFINED)),
            Err(error) => Err(error),
        };
        bufs.reset();
        self.heap.json_buffers = Some(bufs);
        result
    }

    /// Sorts `items` without calling `compare` when it is `(a, b) => a - b` or `b - a`
    /// (including `function` and TypeScript-annotated forms) and every item is a number.
    fn sort_numeric(
        &mut self,
        program: &Program,
        func: u32,
        compare: Val,
        host: &dyn Host,
        kind: sort::Kind,
        items: &mut [Val],
    ) -> Result<bool, RunError> {
        if self.counting
            || self.preview_functions.is_some()
            || self.heap.needs_new(compare)
            || self.heap.class_call(compare).is_some()
        {
            return Ok(false);
        }
        let global = func + program.func_base;
        if self.heap.direct(global).is_some()
            || self.heap.fn_meta(program.pool(), global).is_none_or(|m| m.generator || m.is_async)
        {
            return Ok(false);
        }
        let info = program.funcs[func as usize].get();
        if info.rest || info.params < 2 {
            return Ok(false);
        }
        let entry = info.entry as usize;
        if matches!(program.code.get(entry).map(Cell::get), Some(Insn::Undecoded {})) {
            // The call of one that was left out says so.
            if self.library_has(program, entry)? == Some(false) {
                return Ok(false);
            }
            self.read_to_run(program, entry)?;
        }
        let code = &program.code;
        let mut pc = entry;
        // TypeScript-annotated params emit `GuardOne(Number)` then `Move` into param locals.
        for _ in 0..2 {
            match code.get(pc).map(Cell::get) {
                Some(Insn::GuardOne { ty: Type::Number, val: 0 | 1, on_match: 1, .. }) => pc += 1,
                _ => break,
            }
        }
        let (mut p0, mut p1) = (0u16, 1u16);
        for _ in 0..2 {
            match code.get(pc).map(Cell::get) {
                Some(Insn::Move { dst, src: 0 }) if dst >= 2 && p0 == 0 && dst != p1 => {
                    p0 = dst;
                    pc += 1;
                }
                Some(Insn::Move { dst, src: 1 }) if dst >= 2 && p1 == 1 && dst != p0 => {
                    p1 = dst;
                    pc += 1;
                }
                _ => break,
            }
        }
        let (dst, desc) = match code.get(pc).map(Cell::get) {
            Some(Insn::Sub { dst, a, b } | Insn::SubNum { dst, a, b }) => {
                if (a == p0 || a == 0) && (b == p1 || b == 1) {
                    (dst, false)
                } else if (a == p1 || a == 1) && (b == p0 || b == 0) {
                    (dst, true)
                } else {
                    return Ok(false);
                }
            }
            _ => return Ok(false),
        };
        if !matches!(code.get(pc + 1).map(Cell::get), Some(Insn::Return { src }) if src == dst) {
            return Ok(false);
        }
        if !items.iter().all(|v| v.as_num().is_some()) {
            return Ok(false);
        }
        let mut steps = 0u64;
        let sorted: Result<(), RunError> = sort::sort(items, kind, |a, b| {
            steps = match steps.checked_sub(1) {
                Some(left) => left,
                None => self.refuel(&host)?,
            };
            let (Some(x), Some(y)) = (a.as_num(), b.as_num()) else {
                unreachable!("all items are numbers");
            };
            Ok(if desc { y - x } else { x - y })
        });
        self.heap.steps += steps;
        sorted?;
        Ok(true)
    }

    /// The element `at` an array lacks itself: what its prototypes have by that name, if
    /// anything (`undefined` when `always`).
    #[allow(clippy::too_many_arguments)]
    #[cold]
    fn missing_item(
        &mut self,
        current: &Program,
        host: &dyn Host,
        limits: Limits,
        base: usize,
        target: Val,
        at: Val,
        always: bool,
    ) -> Result<Option<Val>, RunError> {
        let pool = current.pool();
        if !always {
            let atom = self.heap.key(pool, at)?;
            let has = self.heap.has(pool, target, atom).map(Val::bool);
            if !self.accessed(current, host, limits, base, has)?.truthy() {
                return Ok(None);
            }
        }
        let item = self.heap.get_index(pool, target, at);
        self.accessed(current, host, limits, base, item).map(Some)
    }

    /// What a property access gave, or what the getter or proxy trap it met gives.
    fn accessed(
        &mut self,
        current: &Program,
        host: &dyn Host,
        limits: Limits,
        base: usize,
        given: Result<Val, RunError>,
    ) -> Result<Val, RunError> {
        let Some(call) = self.heap.pending.take_if(|_| given.is_err()) else {
            return given;
        };
        let Some((func, captures)) = self.function(call.function) else {
            return given;
        };
        self.call_foreign_values(current, host, limits, base, func, call.function, captures, call.this, call.args())
    }

    /// Sets the realm lookups use. Every live frame records it, so returning from the
    /// function that called this keeps the new realm instead of restoring the caller's old one.
    pub(crate) fn set_realm(&mut self, realm: Val) {
        self.realms |= realm != Val::UNDEFINED;
        self.current_realm = realm;
        self.run_realm = realm;
        for frame in &mut self.frames {
            frame.realm = realm;
        }
    }

    /// The realm a return or a caught throw continues in.
    pub(crate) fn restore_realm(&mut self) {
        self.current_realm = self.frames.last().map_or(self.run_realm, |frame| frame.realm);
    }

    /// What JavaScript sees of function `func`, which may belong to another program.
    /// Runtime functions keep this on the heap: a dynamic `Program` has an empty `fn_meta`.
    fn meta_of<'a>(&'a self, program: &'a Program, func: u32) -> Option<&'a heap::FnMeta> {
        let global = if program.func_base != 0
            && program.is_local_func(func).is_none()
            && (func as usize) < program.funcs.len()
        {
            func + program.func_base
        } else {
            func
        };
        self.heap.fn_meta(program.pool(), global)
    }

    /// The realm a call of `callee` runs in. `None` inherits the caller's realm: the library's
    /// functions do, and so does a function its own program calls by name (`own`), which has
    /// no closure to say where it was made.
    fn realm_for_call(&self, program: &Program, func: u32, captures: Option<ClosureRec>, own: bool) -> Option<Val> {
        let meta = self.meta_of(program, func)?;
        if !meta.realm_bound {
            return None;
        }
        match captures {
            Some(rec) => Some(rec.realm),
            None => (!own).then_some(Val::UNDEFINED),
        }
    }

    /// Whether a call of a function with `captures` stays in the main realm, as every one
    /// does in a program without `vm`.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn main_realm(&self, captures: Option<ClosureRec>) -> bool {
        self.current_realm == Val::UNDEFINED && captures.is_none_or(|rec| rec.realm == Val::UNDEFINED)
    }

    /// Switches to `callee`'s realm when it has one. The frame pushed next records it.
    #[inline(always)]
    pub(crate) fn enter_realm(&mut self, program: &Program, func: u32, captures: Option<ClosureRec>, own: bool) {
        // Both sides in the main realm, as in every program without `vm`: nothing to switch.
        if self.main_realm(captures) {
            return;
        }
        if let Some(realm) = self.realm_for_call(program, func, captures, own) {
            self.realms |= realm != Val::UNDEFINED;
            self.current_realm = realm;
        }
    }

    /// The realm a newly made function of `func` should remember.
    #[inline(always)]
    pub(crate) fn realm_for_new(&self, program: &Program, func: u32) -> Val {
        if self.current_realm == Val::UNDEFINED {
            Val::UNDEFINED
        } else if self.meta_of(program, func).is_some_and(|meta| meta.realm_bound) {
            self.current_realm
        } else {
            Val::UNDEFINED
        }
    }

    /// A function value for `func`, carrying the current realm when the function is realm-bound.
    pub(crate) fn materialize_public(&mut self, program: &Program, func: u32) -> Result<Val, RunError> {
        self.materialize(program, func)
    }

    fn materialize(&mut self, program: &Program, func: u32) -> Result<Val, RunError> {
        let realm = self.realm_for_new(program, func);
        if realm != Val::UNDEFINED {
            return self.closure_in(program, func, &[], realm);
        }
        Ok(Val::function(func))
    }

    /// A closure in `realm`. A function declaration is one value per realm, so reading
    /// its name twice returns the same function.
    pub(crate) fn closure_in(
        &mut self,
        program: &Program,
        func: u32,
        cells: &[u32],
        realm: Val,
    ) -> Result<Val, RunError> {
        let intern = realm != Val::UNDEFINED
            && self.meta_of(program, func).is_some_and(|meta| !meta.fresh);
        if intern {
            let realm_key = match realm.unpack() {
                V::Object(index) => u64::from(index),
                _ => 0,
            };
            let key = (func, realm_key);
            if let Some(&cached) = self.heap.realm_fns.get(&key) {
                return Ok(cached);
            }
            let made = self.heap.new_closure_in(func, cells, realm)?;
            self.heap.realm_fns.insert(key, made);
            return Ok(made);
        }
        self.heap.new_closure_in(func, cells, realm)
    }

    /// What calling `callee`, a function and not a class, runs.
    fn function(&self, callee: Val) -> Option<(u32, Option<ClosureRec>)> {
        match callee.unpack() {
            V::Fn(func) => Some((func, None)),
            V::Closure(index) => self.heap.closure(index).map(|rec| (rec.func, Some(rec))),
            _ => None,
        }
    }

    /// Calls host export `id` with the `argc` arguments at `top`: its result, or for an async export a new
    /// promise (see [Host::call_async]). What it throws comes back as the error that
    /// throws it.
    pub(crate) fn host_call<H: Host>(
        &mut self,
        program: &Program,
        host: &H,
        id: u32,
        top: usize,
        argc: usize,
        limits: Limits,
    ) -> Result<Val, RunError> {
        // What JavaScript it calls runs in is above its arguments, where a collection sees them.
        let end = top + argc;
        let mut args = std::mem::take(&mut self.host_values);
        args.clear();
        let epoch = self.epoch;
        args.extend(self.regs[top..end].iter().map(|&val| JsValue { val, epoch }));
        let top = end;
        let result = if id == NATIVE_LINK {
            self.native_call(program, host, &args, limits, top)
        } else if host.is_async(id) {
            match self.heap.new_host_promise(id) {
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
        self.host_values = args;
        // The call's handles are spent.
        self.epoch = self.epoch.wrapping_add(1);
        result.map_err(|thrown| self.throw(thrown))
    }

    /// A call of a function with a native body: `vals` is `[callee, this, new.target,
    /// arguments]`, from `NATIVE`.
    fn native_call(
        &mut self,
        program: &Program,
        host: &dyn Host,
        vals: &[JsValue],
        limits: Limits,
        top: usize,
    ) -> Result<Val, Throw> {
        let broken = || Throw::Vm(RunError::Fault(Fault::NativeWithoutBody));
        let &[callee, this, new_target, list] = vals else {
            return Err(broken());
        };
        let V::Closure(index) = callee.val.unpack() else {
            return Err(broken());
        };
        let rec = self.heap.closure(index).ok_or_else(broken)?;
        let argc = self.pass_spread(program, list.val, top).map_err(Throw::Vm)?;
        self.hand_over(this.val, argc, top);
        self.run_body(program, host, limits, callee.val, rec, this.val, new_target.val, argc, top)
    }

    /// The native body of `callee`, a closure of `NATIVE`, called in the scope that `this`
    /// and the `argc` arguments after it on the handle stack begin. Its first captured cell
    /// holds the object that carries the body, its second what the body keeps.
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    fn run_body(
        &mut self,
        program: &Program,
        host: &dyn Host,
        limits: Limits,
        callee: Val,
        rec: ClosureRec,
        this: Val,
        new_target: Val,
        argc: usize,
        top: usize,
    ) -> Result<Val, Throw> {
        let broken = || Throw::Vm(RunError::Fault(Fault::NativeWithoutBody));
        let &[carrier, held] = self.heap.captures(rec).ok_or_else(broken)? else {
            return Err(broken());
        };
        let carrier = *self.heap.cells.get(carrier).ok_or_else(broken)?;
        let held = *self.heap.cells.get(held).ok_or_else(broken)?;
        // A clone of the `Rc`: the function may be collected while its body runs.
        let body = self.heap.body(carrier).ok_or_else(broken)?.clone();
        let epoch = self.epoch;
        let handle = |val| JsValue { val, epoch };
        let scope = self.heap.handles.len() - argc - 1;
        let call = Invocation {
            callee: handle(callee),
            this: handle(this),
            new_target: handle(new_target),
            held: handle(held),
            args: api::Arguments { this: scope as u32, len: argc as u32 },
        };
        let mut cx = Cx {
            vm: self,
            program,
            inside: Some(api::Inside { host, limits, top }),
        };
        let result = match body(&mut cx, call) {
            Ok(value) => cx.val(value),
            Err(thrown) => Err(thrown),
        };
        self.heap.handles.truncate(scope);
        result
    }

    /// Begins a scope on the handle stack with `this` and the `argc` arguments at `top`, for
    /// [`run_body`](Self::run_body).
    fn hand_over(&mut self, this: Val, argc: usize, top: usize) {
        self.heap.handles.push(this);
        self.heap.handles.extend_from_slice(&self.regs[top..top + argc]);
    }

    /// A call, not `new`, of `callee`, a function with a native body: as `NATIVE`'s code
    /// does it, without its frame or an array of the arguments. `None` for `new`.
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    pub(crate) fn call_body(
        &mut self,
        program: &Program,
        host: &dyn Host,
        limits: Limits,
        callee: Val,
        captures: Option<ClosureRec>,
        this: Val,
        argc: usize,
        top: usize,
    ) -> Result<Option<Val>, RunError> {
        let Some(rec) = captures.filter(|_| !self.heap.construct_call) else {
            return Ok(None);
        };
        if let Some(quick) = self.heap.quick_of(rec)
            && let Some(value) = quick.call(&self.regs[top..top + argc])?
        {
            return Ok(Some(value));
        }
        self.hand_over(this, argc, top);
        self.finish_body(program, host, limits, callee, rec, this, argc, top)
    }

    /// [`call_body`](Self::call_body) for a call an instruction makes, whose operand list
    /// `args` names the arguments in the frame at `base`.
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    pub(crate) fn call_body_here(
        &mut self,
        program: &Program,
        host: &dyn Host,
        limits: Limits,
        callee: Val,
        this: Val,
        args: u32,
        base: usize,
        top: usize,
    ) -> Result<Option<Val>, RunError> {
        let Some((_, Some(rec))) = self.function(callee).filter(|_| !self.heap.construct_call) else {
            return Ok(None);
        };
        if let Some(quick) = self.heap.quick_of(rec) {
            let argc = self.pass_args(program, args, base, top);
            if let Some(value) = quick.call(&self.regs[top..top + argc])? {
                return Ok(Some(value));
            }
        }
        let slots = &program.operands[args as usize + 1..][..program.operands[args as usize] as usize];
        self.heap.handles.push(this);
        for &slot in slots {
            self.heap.handles.push(self.regs[base + slot as usize]);
        }
        self.finish_body(program, host, limits, callee, rec, this, slots.len(), top)
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    fn finish_body(
        &mut self,
        program: &Program,
        host: &dyn Host,
        limits: Limits,
        callee: Val,
        rec: ClosureRec,
        this: Val,
        argc: usize,
        top: usize,
    ) -> Result<Option<Val>, RunError> {
        let result = self.run_body(program, host, limits, callee, rec, this, Val::UNDEFINED, argc, top);
        // The call's handles are spent.
        self.epoch = self.epoch.wrapping_add(1);
        match result {
            Ok(value) => Ok(Some(value)),
            Err(thrown) => Err(self.throw(thrown)),
        }
    }

    /// The error that throws `thrown` where the host was called.
    fn throw(&mut self, thrown: Throw) -> RunError {
        match thrown {
            Throw::Error { kind, message } => RunError::Thrown { kind, message },
            Throw::Value(value) if value.epoch == self.epoch.wrapping_sub(1) || value.epoch == self.epoch => {
                self.thrown = Some(value.val);
                RunError::Fault(Fault::HostThrow)
            }
            Throw::Value(_) => RunError::Fault(Fault::HandleScope),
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

    /// Calls `callee` with `this` and the `argc` arguments at `top`, where the frame of the
    /// caller of the host call this is in ends: JavaScript runs in frames from there, and the
    /// host call goes on once the callee returns. What the callee returns, or (`Err`) what it
    /// throws, as JavaScript would see it; errors JavaScript cannot catch (limits, interrupts)
    /// end the call and the run.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn call_nested(
        &mut self,
        program: &Program,
        host: &dyn Host,
        limits: Limits,
        top: usize,
        callee: Val,
        this: Val,
        argc: usize,
    ) -> Result<Result<Val, Val>, RunError> {
        if vela_sys::stack::remaining().is_some_and(|left| left < NEST_STACK) {
            let error = self.heap.error_value(program.pool(), ErrorKind::RangeError, "Maximum call stack size exceeded")?;
            return Ok(Err(error));
        }
        let plain = self
            .function(callee)
            .filter(|&(func, _)| self.heap.direct(func).is_none() && self.preview_functions.is_none());
        let (func, captures, callee, this, argc) = match plain {
            Some((func, captures)) => (func, captures, callee, this, argc),
            // Classes, bound and built-in functions: `APPLY(callee, this, list)` tells them apart.
            None => {
                let func = self.main_program_ref(program).names.get(APPLY).ok_or(Fault::WithoutApply)?;
                let list = self.heap.new_array(self.regs[top..top + argc].iter().copied())?;
                let argc = self.pass_values(&[callee, this, list], top);
                (func, None, Val::function(func), Val::UNDEFINED, argc)
            }
        };
        // JavaScript runs: the host's handles are spent.
        self.epoch = self.epoch.wrapping_add(1);
        match self.call_apart(program, host, limits, top, func, callee, captures, this, argc) {
            Ok(value) => Ok(Ok(value)),
            Err(error) => self.nested_throw(error).map(Err),
        }
    }

    /// What a run from inside a host call threw, when `error` is that.
    #[cold]
    fn nested_throw(&mut self, error: RunError) -> Result<Val, RunError> {
        if matches!(error.inner(), RunError::Fault(Fault::NestedThrow)) {
            return Ok(self.nested_thrown.take().unwrap_or(Val::UNDEFINED));
        }
        Err(error)
    }

    /// `new class(...)` from inside a host call, as [`call_nested`](Self::call_nested): the
    /// class is at `top`, its `argc` arguments above it.
    pub(crate) fn construct_nested(
        &mut self,
        program: &Program,
        host: &dyn Host,
        limits: Limits,
        top: usize,
        argc: usize,
    ) -> Result<Result<Val, Val>, RunError> {
        let class = self.regs[top];
        let Some((ctor, object)) = self.instance(program, class) else {
            let construct = self.heap.intrinsics[heap::CONSTRUCT];
            return self.call_nested(program, host, limits, top, construct, Val::UNDEFINED, argc + 1);
        };
        self.regs[top] = object;
        self.heap.constructing = Some((object, class));
        let result = self.call_nested(program, host, limits, top + 1, ctor, object, argc);
        self.heap.constructing = None;
        self.heap.construct_call = false;
        Ok(result?.map(|value| match value.unpack() {
            V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_) => value,
            _ => self.regs[top],
        }))
    }

    /// The function `new class` calls and the object it calls it on, when `new` has made
    /// instances of `class` before and the function is JavaScript.
    fn instance(&mut self, program: &Program, class: Val) -> Option<(Val, Val)> {
        let pool = program.pool();
        let ctor = self.heap.ctor(pool, class).filter(|ctor| self.heap.direct(ctor.func).is_none())?;
        let proto = self.heap.own_data(class, value::PROTOTYPE)?;
        let root = self.heap.instance_root(proto)?;
        let object = self.heap.try_new_object_with(root, self.heap.shapes.widest(root), ctor.func)?;
        Some((self.heap.constructor(class).unwrap_or(class), object))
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
            return Err(RunError::Fault(Fault::HandleScope));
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
                return Err(RunError::Fault(Fault::HandleScope));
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
        if self.heap.steps == 0 {
            return Err(RunError::StepLimit);
        }
        // Nested interpreters reserve fuel until they return. A deep chain of
        // host callbacks must not tie up a whole FUEL block at each level.
        let block = match &self.tier {
            // So that every few jumps one asks for more, and has its loop looked at. Not one step:
            // an instruction that takes two before it does anything would start over for ever.
            Some(tier) if tier.when == tier::When::Always => 4,
            // So that the functions the time goes into are seen.
            Some(_) if self.nesting == 0 => FUEL / 8,
            None if self.nesting == 0 => FUEL,
            _ => 64,
        };
        // Never the last ones, which a regular expression may need.
        let fuel = self.heap.steps.div_ceil(2).min(block);
        self.heap.steps -= fuel;
        Ok(fuel - 1)
    }

    /// Has the host do what it was asked for ([Host::attend]), before the instruction at `fault_pc`
    /// of the frame that ends at `top`.
    #[cold]
    #[inline(never)]
    pub(crate) fn attend(&mut self, program: &Program, host: &dyn Host, limits: Limits, top: usize) -> Result<(), RunError> {
        // A `new` under way is not that of what the host calls.
        let made = (self.heap.constructing.take(), std::mem::take(&mut self.heap.construct_call));
        let floor = made.0.map(|(object, class)| (self.heap.root(object), self.heap.root(class)));
        let pc = self.fault_pc;
        let done = host.attend(&mut Cx { vm: self, program, inside: Some(api::Inside { host, limits, top }) });
        self.fault_pc = pc;
        if let Some((object, class)) = floor {
            self.heap.unroot(object);
            self.heap.unroot(class);
        }
        (self.heap.constructing, self.heap.construct_call) = made;
        // The call's handles are spent.
        self.epoch = self.epoch.wrapping_add(1);
        done
    }

    fn import(&mut self, program: &Program, value: &Value, depth: usize) -> Result<Val, RunError> {
        Ok(match value {
            Value::Object(properties) => {
                if depth > MAX_DEPTH {
                    return Err(RunError::Fault(Fault::ObjectTooDeep));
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
                    return Err(RunError::Fault(Fault::ArrayTooDeep));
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
                return Err(RunError::Fault(Fault::FunctionCrossesRuns));
            }
        })
    }

    fn export(&self, program: &Program, value: Val, depth: usize) -> Result<Value, RunError> {
        Ok(match value.unpack() {
            V::Object(index) => {
                if depth > MAX_DEPTH {
                    return Err(RunError::Fault(Fault::TooDeepOrCyclic));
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
                    return Err(RunError::Fault(Fault::TooDeepOrCyclic));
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
            V::Str(s) => Value::String(units(program.pool(), &self.heap, s).wide()[..].into()),
            V::Fn(_) | V::Closure(_) => Value::Function,
            V::BigInt(_) => Value::BigInt(self.heap.big(value).map(|n| n.into_owned()).unwrap_or_default()),
            V::Symbol(_) => {
                return Err(RunError::Fault(Fault::SymbolToHost));
            }
        })
    }

    /// Makes room for registers up to `top`.
    #[inline(always)]
    fn reserve(&mut self, top: usize) {
        if self.regs.len() < top {
            let grown = top.max(self.regs.len() * 2);
            self.regs.resize(grown, Val::UNDEFINED);
        }
    }

    /// Copies the arguments operand list `args` names, in the frame at `base`, to `top`,
    /// where that frame ends. Every call's arguments go there, whether a Vela function (the
    /// first registers of its frame) or Rust (a slice) takes them. How many there are.
    #[inline(always)]
    pub(crate) fn pass_args(&mut self, program: &Program, args: u32, base: usize, top: usize) -> usize {
        let args = args as usize;
        let argc = program.operands[args] as usize;
        self.reserve(top + argc);
        for (i, &slot) in program.operands[args + 1..][..argc].iter().enumerate() {
            self.regs[top + i] = self.regs[base + slot as usize];
        }
        argc
    }

    /// [`pass_args`](Self::pass_args) for arguments in hand.
    fn pass_values(&mut self, values: &[Val], top: usize) -> usize {
        self.reserve(top + values.len());
        for (reg, value) in self.regs[top..].iter_mut().zip(values) {
            *reg = value.unhole();
        }
        values.len()
    }

    /// Makes the frame of a function around its `argc` arguments, at `base` already: the
    /// parameters no argument was given for, the rest parameter and the locals. Where the
    /// frame ends.
    #[inline(always)]
    fn open_frame(
        &mut self,
        info: load::FuncInfo,
        captures: Option<ClosureRec>,
        base: usize,
        argc: usize,
        keep: [Val; 3],
        limits: &Limits,
    ) -> Result<usize, RunError> {
        let top = base + info.frame as usize;
        self.reserve(top);
        let params = info.params as usize;
        let fixed = params - usize::from(info.rest);
        if argc < fixed {
            self.regs[base + argc..base + fixed].fill(Val::UNDEFINED);
        }
        if info.forwarding {
            // Nothing the function runs before `CallForward` allocates or uses what is there.
            self.reserve(top + argc);
            self.regs.copy_within(base..base + argc, top);
            self.regs[base] = Val::num_compact(argc as f64);
        } else if info.counting {
            self.regs[base + fixed] = Val::num_compact(argc as f64);
        } else if info.rest {
            // The function may make nothing else, and then never collect.
            if self.heap.due() {
                self.collect_heap_keeping(None, base + argc.max(fixed), limits.heap_bytes, &keep)?;
            }
            let rest = self.regs[base + fixed..base + argc.max(fixed)].iter().copied();
            self.regs[base + fixed] = self.heap.new_array(rest)?;
        }
        let locals = &mut self.regs[base + params..][..info.cleared as usize];
        // Not `fill`, a call even for none: a conditional store is no `memset`.
        for local in locals.iter_mut() {
            if *local != Val::UNINIT {
                *local = Val::UNINIT;
            }
        }
        if let Some(rec) = captures {
            let caps = self.heap.captures(rec).ok_or(Fault::ClosureRange)?;
            for (local, &cell) in locals.iter_mut().zip(caps) {
                *local = Val::cell(cell);
            }
        }
        Ok(top)
    }

    /// Pushes a frame for `callee`. Arguments are read from the caller's frame at `base`.
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    pub(crate) fn enter(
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
        own: bool,
    ) -> Result<(usize, usize, usize), RunError> {
        let argc = self.pass_args(program, args, base, top);
        self.enter_passed(program, callee, function, captures, this, argc, base, top, ret_pc, dst, limits, own)
    }

    /// [`enter`](Self::enter) once the `argc` arguments are at `top`. `own`: a call by name, of
    /// a function the calling code declares.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn enter_passed(
        &mut self,
        program: &Program,
        callee: u32,
        function: Val,
        captures: Option<ClosureRec>,
        this: Val,
        argc: usize,
        base: usize,
        top: usize,
        ret_pc: usize,
        dst: u32,
        limits: &Limits,
        own: bool,
    ) -> Result<(usize, usize, usize), RunError> {
        if self.frames.len() >= limits.call_depth {
            return Err(RunError::CallLimit);
        }
        if self.preview_functions.is_some_and(|end| callee as usize >= end) {
            return Err(RunError::Fault(Fault::PreviewRunsCode));
        }
        let callee = self.compiled(program, callee)?;
        let Some(local) = program.is_local_func(callee) else {
            // A function of another program (code from `eval`/`Function`, a required file, or
            // the main program called from such code): run to completion, as a nested call.
            let host = self.active_host.ok_or(Fault::FunctionRange)?;
            // SAFETY: `active_host` is set for the duration of the enclosing `run_any`.
            let host: &dyn Host = unsafe { &*host };
            let val = self.call_foreign(program, host, *limits, top, callee, function, captures, this, argc)?;
            self.regs[base + dst as usize] = val;
            return Ok((base, top, ret_pc));
        };
        self.this_arg = this;
        let info = program.funcs[local as usize].get();
        if info.callee {
            self.callee = function;
        }
        let new_top = self.open_frame(info, captures, top, argc, [function, this, Val::UNDEFINED], limits)?;
        self.enter_realm(program, callee, captures, own);
        self.frames.push(Frame {
            closure: captures.map_or(0, |rec| rec.identity),
            ret_pc: ret_pc as u32,
            base: base as u32,
            top: top as u32,
            dst,
            realm: self.current_realm,
        });
        Ok((top, new_top, info.entry as usize))
    }

    /// Enters `callee` (a function, or a class's constructor) with receiver `this` and
    /// `values` as its arguments.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn enter_spread(
        &mut self,
        program: &Program,
        callee: Val,
        this: Val,
        values: &[Val],
        base: usize,
        top: usize,
        ret_pc: usize,
        dst: u32,
        limits: &Limits,
    ) -> Result<(usize, usize, usize), RunError> {
        let callee = self.heap.constructor(callee).unwrap_or(callee);
        let (func, captures) = self.function(callee).ok_or(Fault::NotFunction)?;
        let argc = self.pass_values(values, top);
        self.enter_passed(program, func, callee, captures, this, argc, base, top, ret_pc, dst, limits, false)
    }

    /// The function a call of `direct` (`callee`, with `this` and `argc` arguments at `top`)
    /// calls, with its receiver and how many arguments, now at `top`. `None`, with nothing
    /// done, when only the prelude's function can tell.
    #[inline]
    fn redirect(&mut self, program: &Program, direct: Direct, callee: Val, this: Val, argc: usize, top: usize) -> Option<(Val, Val, usize)> {
        let arg = |i: usize| if i < argc { self.regs[top + i] } else { Val::UNDEFINED };
        let (target, receiver, list) = match direct {
            // `f.call(this, ...args)` is `f` called with one argument less.
            Direct::Call if this.is_function() => {
                let receiver = arg(0);
                self.regs.copy_within(top + argc.min(1)..top + argc, top);
                return Some((this, receiver, argc.saturating_sub(1)));
            }
            Direct::Bound => {
                let parts = self.heap.bound_parts(callee)?;
                let &[target, receiver, _, _, ref first @ ..] = self.heap.elements(parts) else {
                    return None;
                };
                if !target.is_function() {
                    return None;
                }
                let count = first.len();
                if count > 0 {
                    let end = top + count + argc;
                    if self.regs.len() < end {
                        self.regs.resize(end.max(self.regs.len() * 2), Val::UNDEFINED);
                    }
                    self.regs.copy_within(top..top + argc, top + count);
                    self.regs[top..top + count].copy_from_slice(first);
                }
                return Some((target, receiver, count + argc));
            }
            Direct::CallProxy => {
                let pool = program.pool();
                let (target, handler) = self.heap.proxy_record(callee)?;
                let name = self.heap.proxy_trap_atoms(pool)[4];
                let known = self.heap.shared_data(handler, name).ok().flatten();
                let trap = known.or_else(|| self.heap.data_get_readonly(handler, name))?;
                if trap.is_nullish() {
                    return self.heap.enterable(target).then_some((target, this, argc));
                }
                if !self.heap.enterable(trap) {
                    return None;
                }
                let list = self.heap.new_array(self.regs[top..top + argc].iter().copied()).ok()?;
                self.reserve(top + 3);
                self.regs[top..top + 3].copy_from_slice(&[target, this, list]);
                return Some((trap, handler, 3));
            }
            Direct::Uncurried if argc > 0 => {
                let method = self.heap.uncurried(callee).filter(|method| method.is_function())?;
                let receiver = arg(0);
                self.regs.copy_within(top + 1..top + argc, top);
                return Some((method, receiver, argc - 1));
            }
            Direct::Apply => (this, arg(0), arg(1)),
            Direct::ReflectApply => (arg(0), arg(1), arg(2)),
            _ => return None,
        };
        if !target.is_function() {
            return None;
        }
        if direct == Direct::Apply && (list == Val::UNDEFINED || list == Val::NULL) {
            return Some((target, receiver, 0));
        }
        // An array's elements, or an `arguments` object's, go straight to the registers.
        if let Some((index, holey)) = self.heap.apply_array(list) {
            let len = self.heap.array_len(index) as usize;
            self.reserve(top + len);
            if holey {
                for i in 0..len {
                    self.regs[top + i] = self.heap.elements(index)[i].unhole();
                }
            } else {
                self.regs[top..top + len].copy_from_slice(self.heap.elements(index));
            }
            return Some((target, receiver, len));
        }
        if let Some(len) = self.heap.arguments_elements(list).map(<[Val]>::len) {
            self.reserve(top + len);
            if let Some(slice) = self.heap.arguments_elements(list) {
                self.regs[top..top + len].copy_from_slice(slice);
                return Some((target, receiver, len));
            }
        }
        let mut values = std::mem::take(&mut self.native_args);
        values.clear();
        let known = self.heap.list_values(program.pool(), list, &mut values);
        let count = if known { self.pass_values(&values, top) } else { 0 };
        self.native_args = values;
        known.then_some((target, receiver, count))
    }

    /// Makes `call`, its `argc` arguments at `top`: in Rust when the function has a way
    /// there, else by entering it.
    #[allow(clippy::too_many_arguments)]
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    pub(crate) fn make_call(
        &mut self,
        program: &Program,
        host: &dyn Host,
        limits: Limits,
        call: Call,
        mut argc: usize,
        base: usize,
        top: usize,
        ret_pc: usize,
    ) -> Result<Made, RunError> {
        let Call { mut callee, mut this, dst, mut left, .. } = call;
        let (func, captures) = loop {
            let (func, captures) = self.function(callee).ok_or(Fault::NotFunction)?;
            let Some(entry) = self.heap.direct(func).filter(|entry| !left || entry.leaf.is_none() || entry.direct.calls()) else {
                break (func, captures);
            };
            if entry.direct.redirects()
                && !self.heap.construct_call
                && let Some(next) = self.redirect(program, entry.direct, callee, this, argc, top)
            {
                (callee, this, argc) = next;
                left = false;
                continue;
            }
            if let Direct::Each(each) = entry.direct
                && let Some(made) = self.each_begin(program, host, limits, each, this, argc, base, top, ret_pc, dst)?
            {
                return Ok(made);
            }
            if entry.direct == Direct::ArrayFrom {
                if !self.heap.construct_call
                    && this == self.heap.intrinsics[heap::ARRAY]
                    && argc >= 2
                    && let Some(made) = self.each_begin(program, host, limits, Each::From, this, argc, base, top, ret_pc, dst)?
                {
                    return Ok(made);
                }
                if left {
                    break (func, captures);
                }
            }
            if entry.direct == Direct::GeneratorNext
                && !self.heap.construct_call
                && let Some(made) = self.resume_generator_next(program, this, argc, dst, ret_pc, base, top, &limits)?
            {
                return Ok(made);
            }
            if matches!(entry.direct, Direct::StringReplace | Direct::StringReplaceAll) {
                if let Some(made) = self.replace_begin(
                    program,
                    host,
                    limits,
                    entry.direct == Direct::StringReplaceAll,
                    this,
                    argc,
                    base,
                    top,
                    ret_pc,
                    dst,
                )? {
                    return Ok(made);
                }
                if left {
                    break (func, captures);
                }
            }
            if matches!(entry.direct, Direct::StringOf | Direct::TemplatePart | Direct::StringCall) {
                if let Some(made) = self.step_string_call(program, argc, base, top, ret_pc, &limits)? {
                    return Ok(made);
                }
                if left {
                    break (func, captures);
                }
            }
            if entry.direct == Direct::JsonStringify {
                if let Some(value) = self.json_stringify_replacer(program, host, limits, argc, top)? {
                    return Ok(Made::Value(value));
                }
                if left {
                    break (func, captures);
                }
            }
            match self.call_direct(program, host, limits, entry, callee, captures, this, argc, top)? {
                Some(value) => return Ok(Made::Value(value)),
                None => break (func, captures),
            }
        };
        let (base, top, pc) =
            self.enter_passed(program, func, callee, captures, this, argc, base, top, ret_pc, dst.into(), &limits, false)?;
        Ok(Made::Entered { pc, base, top })
    }

    /// `call.spread`, whose operands at `args` are `[callee, this, array, lead_count, lead...]`.
    #[allow(clippy::too_many_arguments)]
    fn call_spread(
        &mut self,
        program: &Program,
        host: &dyn Host,
        limits: Limits,
        args: u32,
        dst: u16,
        base: usize,
        top: usize,
        ret_pc: usize,
    ) -> Result<Made, RunError> {
        let ops = &program.operands;
        let at = args as usize;
        let (callee, this, array) = (
            self.regs[base + ops[at] as usize],
            self.regs[base + ops[at + 1] as usize],
            self.regs[base + ops[at + 2] as usize],
        );
        let lead_len = ops[at + 3] as usize;
        let lead = &ops[at + 4..at + 4 + lead_len];
        if self.heap.needs_new(callee) {
            return Err(RunError::Fault(Fault::NeedsNew));
        }
        // `super()`, not the `new` itself: that one's frame shows in traces.
        let armed = self.heap.take_construct_receiver(this);
        let inner = armed && self.heap.constructing.is_some_and(|(_, class)| class != callee);
        let callee = if inner { self.runs_for(program, callee) } else { callee };
        if armed && !self.heap.constructible(program.pool(), callee) {
            return Err(RunError::Fault(Fault::NotConstructor));
        }
        let constructs = !armed && self.heap.class_call(callee) == Some(ClassCall::Construct);
        if !armed && !constructs {
            let spread = self.pass_spread(program, array, top + lead_len)?;
            self.reserve(top + lead_len);
            for (i, &slot) in lead.iter().enumerate() {
                self.regs[top + i] = self.regs[base + slot as usize];
            }
            let argc = lead_len + spread;
            // `Date.call(x)` is `Date()`.
            let this = if self.heap.class_call(callee).is_some() { Val::UNDEFINED } else { this };
            let callee = self.heap.constructor(callee).unwrap_or(callee);
            let call = Call { callee, this, args: 0, dst, left: false };
            return self.make_call(program, host, limits, call, argc, base, top, ret_pc);
        }
        let mut values = std::mem::take(&mut self.native_args);
        values.clear();
        // `construct(class, ...args)`.
        values.extend(constructs.then_some(callee));
        values.extend(lead.iter().map(|&slot| self.regs[base + slot as usize]));
        let spread = self.heap.spread_values(program.pool(), array, &mut values);
        let (callee, this) =
            if constructs { (self.heap.intrinsics[heap::CONSTRUCT], Val::UNDEFINED) } else { (callee, this) };
        let entered =
            spread.and_then(|()| self.enter_spread(program, callee, this, &values, base, top, ret_pc, dst.into(), &limits));
        self.native_args = values;
        entered.map(|(base, top, pc)| Made::Entered { pc, base, top })
    }

    /// `call.forward`, whose operands at `args` are `[callee, this, given]`: the arguments are
    /// at `top` already.
    #[allow(clippy::too_many_arguments)]
    fn call_forward(
        &mut self,
        program: &Program,
        limits: Limits,
        args: u32,
        dst: u16,
        base: usize,
        top: usize,
        ret_pc: usize,
    ) -> Result<Made, RunError> {
        let operand = |at: usize| self.regs[base + program.operands[args as usize + at] as usize];
        let (callee, this, given) = (operand(0), operand(1), operand(2));
        let argc = given.as_int().and_then(|count| usize::try_from(count).ok()).ok_or(Fault::NotFunction)?;
        let callee = self.runs_for(program, callee);
        if !self.heap.constructible(program.pool(), callee) {
            return Err(RunError::Fault(if self.function(self.heap.constructor(callee).unwrap_or(callee)).is_some() {
                Fault::NotConstructor
            } else {
                Fault::NotFunction
            }));
        }
        let armed = self.heap.constructing.is_some_and(|(object, _)| object == this);
        self.heap.construct_call = false;
        if !armed && self.heap.class_call(callee) == Some(ClassCall::Construct) {
            // `construct(class, ...args)`.
            let mut values = vec![callee];
            values.extend_from_slice(&self.regs[top..top + argc]);
            let helper = self.heap.intrinsics[heap::CONSTRUCT];
            let (base, top, pc) =
                self.enter_spread(program, helper, Val::UNDEFINED, &values, base, top, ret_pc, dst.into(), &limits)?;
            return Ok(Made::Entered { pc, base, top });
        }
        let callee = self.heap.constructor(callee).unwrap_or(callee);
        let (func, _) = self.function(callee).ok_or(Fault::NotFunction)?;
        if let Some(entry) = self.heap.direct(func) {
            if armed && entry.direct == Direct::NewPromise
                && let Some((pc, base, top)) = self.promise_construct(program, this, argc, base, top, ret_pc, dst, &limits)?
            {
                return Ok(Made::Entered { pc, base, top });
            }
            if self.heap.direct_construct(program.pool(), entry.direct, this, &self.regs[top..top + argc])? {
                return Ok(Made::Value(Val::UNDEFINED));
            }
        }
        let (func, captures) = self.function(callee).ok_or(Fault::NotFunction)?;
        let (base, top, pc) =
            self.enter_passed(program, func, callee, captures, this, argc, base, top, ret_pc, dst.into(), &limits, false)?;
        Ok(Made::Entered { pc, base, top })
    }

    /// The class whose constructor `super()` runs for parent `class`: past those whose
    /// default constructors only pass the call on, as V8 skips them.
    pub(crate) fn runs_for(&self, program: &Program, mut class: Val) -> Val {
        while let Some(parent) = self.forwarded(program, class) {
            class = parent;
        }
        class
    }

    /// The parent `class` only passes its call on to, when that is something to call.
    fn forwarded(&self, program: &Program, class: Val) -> Option<Val> {
        let V::Closure(index) = self.heap.constructor(class)?.unpack() else { return None };
        let rec = self.heap.closure(index)?;
        let info = self.func_info(program, rec.func)?;
        if !info.forwarding {
            return None;
        }
        let cell = *self.heap.captures(rec)?.get(info.parent_cell()? as usize)?;
        let parent = *self.heap.cells.get(cell)?;
        self.function(self.heap.constructor(parent).unwrap_or(parent)).map(|_| parent)
    }

    /// `FuncInfo` of `func`, in this program or another loaded one.
    #[inline(always)]
    fn func_info(&self, current: &Program, func: u32) -> Option<load::FuncInfo> {
        if let Some(local) = current.is_local_func(func) {
            return Some(current.funcs.get(local as usize)?.get());
        }
        let (program, local) = self.resolve_foreign(current, func).ok()?;
        Some(program.funcs.get(local as usize)?.get())
    }

    /// After a successful `[[SetPrototypeOf]]` of a class, keep that class's `%parent` cell
    /// equal to its new `[[Prototype]]`. A constructor that never captured `%parent` has
    /// nothing to write.
    pub(crate) fn sync_class_parent(&mut self, program: &Program, class: Val, parent: Val) {
        let Some(ctor) = self.heap.constructor(class) else { return };
        let V::Closure(index) = ctor.unpack() else { return };
        let Some(rec) = self.heap.closure(index) else { return };
        let Some(info) = self.func_info(program, rec.func) else { return };
        let Some(capture) = info.parent_cell() else { return };
        let Some(&cell) = self.heap.captures(rec).and_then(|cells| cells.get(capture as usize)) else { return };
        if let Some(slot) = self.heap.cell_mut(cell) {
            *slot = parent;
        }
    }

    /// `call.method.spread` at `here`, whose operands at `args` are `[site, array, 0]`.
    #[allow(clippy::too_many_arguments)]
    fn call_method_spread(
        &mut self,
        program: &Program,
        host: &dyn Host,
        limits: Limits,
        args: u32,
        dst: u16,
        base: usize,
        top: usize,
        here: usize,
        ret_pc: usize,
    ) -> Result<Made, RunError> {
        let pool = program.pool();
        let index = program.operands[args as usize] as usize;
        let site = *self.sites.get(index).ok_or(Fault::SiteRange)?;
        let target = self.regs[base + site.obj as usize];
        let array = self.regs[base + program.operands[args as usize + 1] as usize];
        let argc = self.pass_spread(program, array, top)?;
        if self.calls_by_name(index, target)
            && let Some(value) = self.heap.call_builtin(pool, target, site.atom, &self.regs[top..top + argc])?
        {
            return Ok(Made::Value(value));
        }
        let callee = match self.heap.value_cached(target, site.ic) {
            Some(callee) => callee,
            None => self.method_callee(pool, index, target, here, base, top)?,
        };
        if self.heap.needs_new(callee) {
            return Err(RunError::Fault(Fault::NeedsNew));
        }
        if self.heap.class_call(callee) == Some(ClassCall::Construct) {
            let mut values = vec![callee];
            values.extend_from_slice(&self.regs[top..top + argc]);
            let helper = self.heap.intrinsics[heap::CONSTRUCT];
            let (base, top, pc) =
                self.enter_spread(program, helper, Val::UNDEFINED, &values, base, top, ret_pc, dst.into(), &limits)?;
            return Ok(Made::Entered { pc, base, top });
        }
        let callee = self.heap.constructor(callee).unwrap_or(callee);
        let call = Call { callee, this: target, args: 0, dst, left: false };
        self.make_call(program, host, limits, call, argc, base, top, ret_pc)
    }

    /// Appends what `...src` spreads to array `target`.
    fn extend_array(&mut self, pool: Pool<'_>, target: Val, src: Val) -> Result<(), RunError> {
        if matches!(src.unpack(), V::Array(_)) {
            return self.heap.append_array(target, src);
        }
        let mut values = std::mem::take(&mut self.native_args);
        values.clear();
        let spread = self.heap.spread_values(pool, src, &mut values);
        let extended = spread.and_then(|()| self.heap.append_elements(target, &values));
        self.native_args = values;
        extended
    }

    /// Puts what `...array` spreads at `top`, as arguments: how many there are.
    fn pass_spread(&mut self, program: &Program, array: Val, top: usize) -> Result<usize, RunError> {
        if let V::Array(index) = array.unpack() {
            let len = self.heap.elements(index).len();
            let holey = self.heap.holey(array);
            self.reserve(top + len);
            if holey {
                for i in 0..len {
                    self.regs[top + i] = self.heap.elements(index)[i].unhole();
                }
            } else {
                self.regs[top..top + len].copy_from_slice(self.heap.elements(index));
            }
            return Ok(len);
        }
        let mut values = std::mem::take(&mut self.native_args);
        values.clear();
        let spread = self.heap.spread_values(program.pool(), array, &mut values);
        let argc = self.pass_values(&values, top);
        self.native_args = values;
        spread.map(|()| argc)
    }

    /// Enters `construct(class, ...args)`: a call of a class that makes an object without
    /// `new`, such as `Error('m')`. `args` is its operand list, `[len, slots...]`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn enter_new(
        &mut self,
        program: &Program,
        class: Val,
        args: u32,
        base: usize,
        top: usize,
        ret_pc: usize,
        dst: u32,
        limits: &Limits,
    ) -> Result<(usize, usize, usize), RunError> {
        let list = &program.operands[args as usize..];
        let mut values = vec![class];
        values.extend(list[1..][..list[0] as usize].iter().map(|&slot| self.regs[base + slot as usize]));
        let helper = self.heap.intrinsics[heap::CONSTRUCT];
        self.enter_spread(program, helper, Val::UNDEFINED, &values, base, top, ret_pc, dst, limits)
    }

    /// The function `direct` stands for, called with the `argc` arguments at `top`. `None`,
    /// with nothing done and the arguments still there, when only the prelude's can tell.
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    fn call_direct(
        &mut self,
        program: &Program,
        host: &dyn Host,
        limits: Limits,
        entry: Entry,
        callee: Val,
        captures: Option<ClosureRec>,
        this: Val,
        argc: usize,
        top: usize,
    ) -> Result<Option<Val>, RunError> {
        match entry.direct {
            Direct::Body => return self.call_body(program, host, limits, callee, captures, this, argc, top),
            Direct::SortItems => return self.sort_items(program, host, limits, top, argc),
            Direct::PromiseResolveFn | Direct::PromiseRejectFn => {
                let arg = if argc > 0 { self.regs[top] } else { Val::UNDEFINED };
                return Ok(self.heap.promise_call_resolving(captures, arg, entry.direct == Direct::PromiseRejectFn));
            }
            Direct::PromiseWithResolvers => return self.heap.promise_with_resolvers(this, self.current_realm),
            _ => {}
        }
        if let Some(leaf) = entry.leaf {
            let value = leaf(&mut self.heap, program.pool(), this, &self.regs[top..top + argc]);
            if value != Val::UNINIT {
                return Ok(Some(value));
            }
            if let Some(error) = self.heap.failed.take() {
                return Err(error);
            }
        }
        Ok(None)
    }

    /// `new Promise(executor)` when no hook is on and `executor` is a plain function or
    /// closure: initializes `this`, makes the resolving pair, pushes a synthetic frame and
    /// catch handler, and enters `executor(resolve, reject)`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn promise_construct(
        &mut self,
        program: &Program,
        this: Val,
        argc: usize,
        base: usize,
        top: usize,
        ret_pc: usize,
        dst: u16,
        limits: &Limits,
    ) -> Result<Option<(usize, usize, usize)>, RunError> {
        if self.heap.is_promise(this) || argc == 0 {
            return Ok(None);
        }
        let executor = self.regs[top];
        if self.heap.needs_new(executor) || self.heap.class_call(executor).is_some() {
            return Ok(None);
        }
        let Some((func, captures)) = self.function(executor) else {
            return Ok(None);
        };
        if self.heap.direct(func).is_some() {
            return Ok(None);
        }
        if self.frames.len() >= limits.call_depth {
            return Err(RunError::CallLimit);
        }
        // The synthetic catch rejects through the cell. Only the executor
        // can see the second closure, including through rest or arguments.
        let needs_reject = program.is_local_func(func).is_none_or(|local| {
            let info = program.funcs[local as usize].get();
            info.entry == load::FuncInfo::LATER || info.params >= 2 || info.rest
        });
        let Some((cell_val, resolve, reject)) = self.heap.promise_resolving(this, self.current_realm, needs_reject)? else {
            return Ok(None);
        };
        self.heap.promise_init(this)?;
        self.reserve(top + promise_reg::FRAME + 2);
        self.regs[top + promise_reg::CELL] = cell_val;
        self.regs[top + promise_reg::ERR] = Val::UNDEFINED;
        self.frames.push(Frame {
            closure: 0,
            ret_pc: ret_pc as u32,
            base: base as u32,
            top: top as u32,
            dst: dst.into(),
            realm: self.current_realm,
        });
        self.handlers.push(Catch {
            frames: self.frames.len() as u32,
            base: top as u32,
            top: (top + promise_reg::FRAME) as u32,
            pc: program.promise_catch_pc() as u32,
            slot: promise_reg::ERR as u16,
            passes: false,
        });
        let args_at = top + promise_reg::FRAME;
        self.regs[args_at] = resolve;
        self.regs[args_at + 1] = reject;
        let ret = program.promise_pc();
        let (base, top, pc) = self.enter_passed(
            program,
            func,
            executor,
            captures,
            Val::UNDEFINED,
            2,
            top,
            args_at,
            ret,
            promise_reg::ERR as u32,
            limits,
            false,
        )?;
        Ok(Some((pc, base, top)))
    }

    /// Finishes a `new Promise(executor)` synthetic frame: pops the catch handler on normal
    /// return, or rejects the promise with the caught throw if unsettled.
    pub(crate) fn promise_done(&mut self, base: usize, caught: bool) -> Option<(usize, usize, usize)> {
        if caught {
            let cell = self.regs[base + promise_reg::CELL];
            let err = self.regs[base + promise_reg::ERR];
            self.heap.promise_reject_cell(cell, err);
        } else {
            self.handlers.pop();
        }
        let caller = self.frames.pop().or_else(|| self.leave_task())?;
        let (base, top) = (caller.base as usize, caller.top as usize);
        self.regs[base + caller.dst as usize] = Val::UNDEFINED;
        self.restore_realm();
        Some((caller.ret_pc as usize, base, top))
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
            match self.run_from::<_, COUNT, false, false>(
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
        self.heap.steps += steps;
        result
    }

    /// Where to go on after a property write that failed in sloppy code, which ignores it.
    fn skip_sloppy_write(&self, program: &Program) -> Option<(usize, usize, usize)> {
        let pc = self.fault_pc;
        if !matches!(program.insn(pc)?, Insn::SetProp { .. } | Insn::SetIndex { .. }) {
            return None;
        }
        if !self.sloppy_at(program, pc) {
            return None;
        }
        let base = self.frame_base();
        Some((pc + 1, base, base + program.frame_at(pc)? as usize))
    }

    /// Whether the instruction at `pc` is in sloppy code.
    fn sloppy_at(&self, program: &Program, pc: usize) -> bool {
        let func = program.func_at(pc).map(|local| local + program.func_base);
        func.and_then(|func| self.heap.fn_meta(program.pool(), func)).is_some_and(|meta| meta.sloppy)
    }

    /// Has the prelude's write to a proxy ignore a refusal when sloppy code at `fault_pc`
    /// makes it.
    fn proxy_write_mode(&self, program: &Program, call: &mut heap::Pending) {
        if self.heap.is_proxy_set(call) && self.sloppy_at(program, self.fault_pc) {
            call.args[3] = Val::FALSE;
            call.argc = 4;
        }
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
        if matches!(&error, RunError::Fault(Fault::NestedThrow)) {
            return Err(error);
        }
        if let Some(call) = self.accessor_call(&error) {
            // A library function called from a module's program has run by now, and may
            // have thrown.
            return match self.resume_accessor(program, call, limits) {
                Err(error) => self.catch(program, error, limits),
                resumed => resumed,
            };
        }
        if matches!(&error, RunError::Fault(Fault::SpreadGetters)) {
            return match self.spread_with_getters(program, limits) {
                Err(RunError::Fault(Fault::SpreadGetters)) => Err(RunError::Fault(Fault::SpreadGetters)),
                Err(error) => self.catch(program, error, limits),
                resumed => resumed,
            };
        }
        if matches!(
            &error,
            RunError::Fault(
                Fault::ReadOnly | Fault::NotExtensible | Fault::GetterOnly | Fault::SetOnPrimitive | Fault::Undeletable
            )
        ) && let Some(next) = self.skip_sloppy_write(program)
        {
            return Ok(next);
        }
        if matches!(&error, RunError::Fault(Fault::HostThrow)) {
            let value = self.thrown.take().unwrap_or(Val::UNDEFINED);
            return self.throw_value(program, value, *limits);
        }
        self.heap.pending = None;
        let refused = matches!(error, RunError::Fault(Fault::NeedsNew)).then(|| self.refused_call(program)).flatten();
        let nullish = matches!(error, RunError::Fault(Fault::ReadNullish));
        let unread = if nullish || matches!(error, RunError::Fault(Fault::NotFunction)) { self.unread_method(program) } else { None };
        let error = self.detail(program, error);
        // An error's own stack says where it was made; a `finally` or a rethrow it passed on
        // the way out does not. Thrown right there, the trace says it with the code's extent.
        let limit = self.heap.stack_limit(program.pool()).unwrap_or(0);
        let mut frames = self.stack_frames(program, Some(self.fault_pc), limit);
        if let Some(refused) = refused {
            frames.insert(0, refused);
            frames.truncate(limit);
        }
        if let Some(name) = unread
            && let Some(top) = frames.first_mut()
        {
            Self::unread_place(top, name, nullish);
        }
        let made = std::mem::take(&mut self.uncaught_frames);
        if matches!(error, RunError::Uncaught { .. })
            && let Some(top) = made.first()
            && !frames.first().is_some_and(|at| at.function == top.function && at.file == top.file && at.line == top.line)
        {
            frames = made;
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
            self.awaiting.clear();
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
                self.awaiting.clear();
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
        if !self.heap.set_stack_frames(program.pool(), value, &frames)? {
            let header = format!("{}: {message}", kind.name());
            self.heap
                .set_named(program.pool(), value, "stack", &stack_text(&header, &frames))?;
        }
        let Some(handler) = handler else {
            self.passing = Some((value, frames.into_iter().next()));
            self.nested_thrown = Some(value);
            return Err(RunError::Fault(Fault::NestedThrow));
        };
        if handler.passes {
            self.passing = Some((value, frames.into_iter().next()));
        }
        self.frames.truncate(handler.frames as usize);
        self.restore_realm();
        let (base, top) = (handler.base as usize, handler.top as usize);
        self.stop_awaiting(base);
        self.regs[base + handler.slot as usize] = value;
        Ok((handler.pc as usize, base, top))
    }

    /// "Name: message" for an uncaught `Error`. `name` and `message` may be getters
    /// (`DOMException`); those run here, and a getter that throws leaves the summary out.
    fn error_summary(
        &mut self,
        program: &Program,
        value: Val,
        limits: Limits,
    ) -> Result<Option<String>, RunError> {
        let class = self.heap.intrinsics[ErrorKind::Error as usize];
        if !matches!(value.unpack(), value::V::Object(_)) || self.heap.constructor(class).is_none() {
            return Ok(None);
        }
        match self.heap.ordinary_has_instance(program.pool(), value, class) {
            Ok(true) => {}
            Ok(false) => return Ok(None),
            Err(RunError::Fault(Fault::AccessorCall)) => {
                self.heap.pending = None;
                return Ok(None);
            }
            Err(error) => return Err(error),
        }
        let name = self.property_text(program, value, "name", limits)?;
        let message = self.property_text(program, value, "message", limits)?;
        let name = name.unwrap_or_else(|| "Error".into());
        let message = message.unwrap_or_default();
        Ok(Some(match (name.is_empty(), message.is_empty()) {
            (true, _) => message,
            (_, true) => name,
            _ => format!("{name}: {message}"),
        }))
    }

    /// `object[name]` as text. A getter or proxy trap is called; a throw from it, or a
    /// missing host, gives `None` so the uncaught error itself is still reported.
    fn property_text(
        &mut self,
        program: &Program,
        object: Val,
        name: &str,
        limits: Limits,
    ) -> Result<Option<String>, RunError> {
        let pool = program.pool();
        let key = self.heap.alloc_str(&name.encode_utf16().collect::<Vec<_>>())?;
        let atom = self.heap.key(pool, key)?;
        let value = match self.heap.get(pool, object, atom) {
            Ok(value) => value,
            Err(RunError::Fault(Fault::AccessorCall)) => {
                let Some(call) = self.heap.pending.take() else {
                    return Ok(None);
                };
                let Some(host) = self.active_host else {
                    return Ok(None);
                };
                // SAFETY: `active_host` is set for the duration of the enclosing `run_any`.
                let host: &dyn Host = unsafe { &*host };
                let base = self.frame_base();
                let frame = program.frame_at(self.fault_pc).unwrap_or(0) as usize;
                let top = base + frame;
                let argc = self.pass_values(call.args(), top);
                match self.call_nested(program, host, limits, top, call.function, call.this, argc)? {
                    Ok(value) => value,
                    Err(_) => return Ok(None),
                }
            }
            Err(error) => return Err(error),
        };
        Ok(match value.unpack() {
            value::V::Str(text) => Some(value::units(pool, &self.heap, text).lossy()),
            _ => None,
        })
    }

    /// Throws `value`: continues at the innermost `catch`. A generator it leaves ends,
    /// and the throw goes on where it was resumed.
    fn throw_value(
        &mut self,
        program: &Program,
        value: Val,
        limits: Limits,
    ) -> Result<(usize, usize, usize), RunError> {
        // Where it was thrown, once something may ask.
        let mut place = self.passing.take_if(|(passed, _)| *passed == value).map(|(_, place)| place);
        loop {
            let handler = self.handlers.pop();
            if place.is_none() && handler.is_none_or(|handler| handler.passes) {
                place = Some(self.stack_frames(program, Some(self.fault_pc), 1).pop());
            }
            if let Some(handler) = handler {
                if handler.passes {
                    self.passing = place.map(|place| (value, place));
                }
                // Unwind to the frame that entered the `try`.
                self.frames.truncate(handler.frames as usize);
                self.restore_realm();
                let (base, top) = (handler.base as usize, handler.top as usize);
                self.stop_awaiting(base);
                self.regs[base + handler.slot as usize] = value;
                return Ok((handler.pc as usize, base, top));
            }
            if self.leave_task().is_none() {
                // Out of a host's call into JavaScript: back to the host, as it is.
                if self.nesting > 0 {
                    self.passing = place.map(|place| (value, place));
                    self.nested_thrown = Some(value);
                    return Err(RunError::Fault(Fault::NestedThrow));
                }
                self.awaiting.clear();
                self.heap.set_uncaught(value);
                let summary = self.error_summary(program, value, limits)?;
                // Where nothing on the stack says where it came from (a rejection), the
                // error's own `stack`, which Node prints.
                if summary.is_some() {
                    let stack = self.heap.stack_text(program.pool(), value)?;
                    self.uncaught_frames = stack.map(|stack| StackFrame::parse_stack(&stack)).unwrap_or_default();
                }
                let thrown = place.flatten();
                let report = Some(Box::new(Report { thrown, node: None, errors: Vec::new() }));
                return Err(match self.export(program, value, 0) {
                    Ok(value) => RunError::Uncaught { value, summary, report },
                    // What cannot cross to the host (a symbol, cyclic or deeply nested own
                    // properties, such as AssertionError.actual = Object.prototype) must not
                    // hide the error itself.
                    Err(_) => RunError::Uncaught { value: Value::Undefined, summary, report },
                });
            }
        }
    }

    /// Ends the generators and async functions running inside the first `floor`, after an
    /// error JavaScript cannot catch went through them. Their callers' frames are back
    /// already ([`restore`](Self::restore)); this puts back the registers.
    fn abandon_tasks(&mut self, floor: usize) {
        while self.heap.tasks.running.len() > floor
            && let Some(index) = self.heap.tasks.running.pop()
        {
            std::mem::swap(&mut self.regs, &mut self.heap.tasks.items[index as usize].regs);
            self.heap.tasks.finish(index);
        }
    }

    /// Ends the running generator, whose frame returned or threw: back on the stack that
    /// resumed it. The resumption, as the frame a return goes back to; `None` when no
    /// generator is running.
    fn leave_task(&mut self) -> Option<Frame> {
        if !self.in_task() {
            return None;
        }
        let index = self.heap.tasks.running.pop()?;
        let task = &mut self.heap.tasks.items[index as usize];
        std::mem::swap(&mut self.regs, &mut task.regs);
        std::mem::swap(&mut self.frames, &mut task.frames);
        std::mem::swap(&mut self.handlers, &mut task.handlers);
        std::mem::swap(&mut self.run_realm, &mut task.realm);
        self.outer_depth -= task.depth as usize;
        let resumer = task.resumer;
        self.heap.tasks.finish(index);
        self.restore_realm();
        (resumer.ret_pc != u32::MAX).then_some(resumer)
    }

    /// `async.step` with operands `[step, len, slots...]` at `args`: its value, when it ran
    /// no JavaScript.
    #[inline]
    pub(crate) fn async_step(&mut self, program: &Program, args: u32, base: usize) -> Result<Option<Val>, RunError> {
        let [step, len, slots @ ..] = &program.operands[args as usize..] else {
            return Err(RunError::Fault(Fault::SiteRange));
        };
        let mut values = [Val::UNDEFINED; 2];
        for (value, &slot) in values.iter_mut().zip(&slots[..*len as usize]) {
            *value = self.regs[base + slot as usize];
        }
        self.heap.async_step(vela_ir::AsyncOp::ALL[*step as usize].0, values)
    }

    /// `native` with operands `[native, len, slots...]` at `args`, of the frame whose slots `slot`
    /// reads.
    #[inline(always)]
    pub(crate) fn native_step(&mut self, program: &Program, args: u32, slot: impl Fn(&Self, u32) -> Val) -> Result<Val, RunError> {
        let [which, len, slots @ ..] = &program.operands[args as usize..] else {
            return Err(RunError::Fault(Fault::SiteRange));
        };
        let slots = &slots[..*len as usize];
        match *which {
            // The next thing `for...of` asks; a generator has none.
            native::id::WALKED_STORE if self.heap.task_of(slot(self, slots[0])) != heap::NO_TASK => return Ok(Val::UNDEFINED),
            native::id::SUPER_GET_NAMED => {
                if let Some(value) = self.heap.quick_super_get(slot(self, slots[0]), slot(self, slots[1])) {
                    return Ok(value);
                }
            }
            native::id::DELETIONS => return Ok(Val::num(self.heap.deletions as f64)),
            native::id::FOR_IN_KEYS => {
                if let [first, ..] = slots
                    && let Some(keys) = self.heap.for_in_keys_cached(slot(self, *first))
                {
                    return Ok(keys);
                }
            }
            _ => {}
        }
        let mut values = std::mem::take(&mut self.native_args);
        values.clear();
        values.extend(slots.iter().map(|&at| slot(self, at)));
        let value = native::call(self, program, *which, &values);
        self.native_args = values;
        value
    }

    /// Enters the prelude's function for the `async.step` at `args`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn enter_async_step(
        &mut self,
        program: &Program,
        args: u32,
        dst: u16,
        ret_pc: usize,
        base: usize,
        top: usize,
        limits: &Limits,
    ) -> Result<(usize, usize, usize), RunError> {
        let list = &program.operands[args as usize..];
        let helper = self.heap.intrinsic(heap::ASYNC_STEPS + list[0] as usize);
        let values: Vec<Val> = list[2..][..list[1] as usize].iter().map(|&slot| self.regs[base + slot as usize]).collect();
        self.enter_spread(program, helper, Val::UNDEFINED, &values, base, top, ret_pc, dst.into(), limits)
    }

    /// Whether a generator of this run is running, not one a host call into JavaScript
    /// interrupted.
    #[inline(always)]
    pub(crate) fn in_task(&self) -> bool {
        self.heap.tasks.running.len() > self.task_floor
    }

    /// Where the running frame starts. The first of a task's own stack is at its bottom, wherever the
    /// run that resumed it has its frames.
    pub(crate) fn frame_base(&self) -> usize {
        match self.frames.last() {
            Some(frame) => frame.top as usize,
            None if self.in_task() => 0,
            None => self.entry_base,
        }
    }

    /// `return value` from the bottom of a task's stack: where its resumer goes on, or the
    /// next async function a job only resumes. `None` when no task is running.
    pub(crate) fn return_from_task(&mut self, program_base: u32, value: Val) -> Option<Result<(usize, usize, usize), RunError>> {
        let (by_job, step) = self.heap.tasks.running.last().map_or((false, None), |&index| {
            let task = &self.heap.tasks.items[index as usize];
            (task.by_job, task.step)
        });
        let resumer = self.leave_task()?;
        if let Some(step) = step {
            return Some(Ok((step.done as usize, resumer.base as usize, resumer.top as usize)));
        }
        self.regs[resumer.base as usize + resumer.dst as usize] = value;
        if by_job && let Some((next, value, mode)) = self.heap.next_resumption(program_base) {
            return Some(self.resume_by_job(next, value, mode, resumer));
        }
        Some(Ok((resumer.ret_pc as usize, resumer.base as usize, resumer.top as usize)))
    }

    /// Resumes task `next`, an async function's, in place of the microtask loop, which
    /// continues at `resumer` once no job is left that only does this.
    fn resume_by_job(&mut self, next: u32, value: Val, mode: Val, resumer: Frame) -> Result<(usize, usize, usize), RunError> {
        self.heap.tasks.items[next as usize].by_job = true;
        let (pc, base, top) = (resumer.ret_pc as usize, resumer.base as usize, resumer.top as usize);
        self.resume(next, value, mode, resumer.dst as u16, pc, base, top)
    }

    /// `suspend`: hands `value` to whoever resumed the running generator, or on its first
    /// suspension to its caller, moving its frame to a stack of its own. Where to go on.
    fn suspend(
        &mut self,
        program: &Program,
        value: Val,
        dst: u16,
        pc: usize,
        base: usize,
        top: usize,
    ) -> Result<Option<(usize, usize, usize)>, RunError> {
        let program_base = program.func_base;
        if self.frames.is_empty()
            && self.heap.tasks.running.len() > self.task_floor
            && let Some(index) = self.heap.tasks.running.pop()
        {
            // At the bottom of its own stack: swap back to the resumer's.
            let task = &mut self.heap.tasks.items[index as usize];
            let by_job = std::mem::take(&mut task.by_job);
            std::mem::swap(&mut self.regs, &mut task.regs);
            std::mem::swap(&mut self.frames, &mut task.frames);
            std::mem::swap(&mut self.handlers, &mut task.handlers);
            std::mem::swap(&mut self.run_realm, &mut task.realm);
            self.outer_depth -= task.depth as usize;
            task.pc = pc as u32;
            task.dst = dst;
            task.top = top as u32;
            task.state = task::TaskState::Suspended;
            task.step = None;
            if !task.asynchronous {
                task.data = Val::UNDEFINED;
            }
            let resumer = task.resumer;
            self.restore_realm();
            if resumer.ret_pc == u32::MAX {
                return Ok(None);
            }
            self.regs[resumer.base as usize + resumer.dst as usize] = value;
            if by_job && let Some((next, value, mode)) = self.heap.next_resumption(program_base) {
                return self.resume_by_job(next, value, mode, resumer).map(Some);
            }
            return Ok(Some((resumer.ret_pc as usize, resumer.base as usize, resumer.top as usize)));
        }
        let frame = self.frames.pop();
        if frame.is_none() && self.nesting == 0 {
            return Err(RunError::Fault(Fault::OutermostSuspend));
        }
        let closure = frame.map_or_else(|| self.stack_root(), |frame| frame.closure);
        let receiver = match frame {
            Some(caller) => self.capture_task_receiver(program, &caller),
            None => match self.saved_call_stacks.last() {
                Some(stack) => task::TaskReceiver::Direct { this: stack.this, callee: stack.callee_val },
                None => task::TaskReceiver::None,
            },
        };
        let index = self
            .heap
            .new_task(value)
            .ok_or(Fault::SuspendedNeedsObject)?;
        let task = &mut self.heap.tasks.items[index as usize];
        task.program_base = program_base;
        task.closure = closure;
        task.realm = self.current_realm;
        task.receiver = receiver;
        task.regs.extend_from_slice(&self.regs[base..top]);
        // Its `try` regions go with it, to the bottom of the new stack.
        let depth = self.frames.len();
        let first = self
            .handlers
            .iter()
            .rposition(|handler| frame.is_some() && handler.frames as usize <= depth)
            .map_or(0, |at| at + 1);
        if first < self.handlers.len() {
            task.handlers.extend(self.handlers.drain(first..).map(|handler| Catch {
                frames: 0,
                base: handler.base - base as u32,
                top: handler.top - base as u32,
                ..handler
            }));
        }
        task.top = (top - base) as u32;
        task.pc = pc as u32;
        task.dst = dst;
        // A cross-program call has its caller on the outer interpreter stack.
        let Some(frame) = frame else { return Ok(None) };
        self.restore_realm();
        let (base, top) = (frame.base as usize, frame.top as usize);
        self.regs[base + frame.dst as usize] = value;
        Ok(Some((frame.ret_pc as usize, base, top)))
    }

    /// Whether the frame that returns is of a generator whose loop takes no result object.
    #[inline(always)]
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    pub(crate) fn ends_step(&self) -> bool {
        self.frames.is_empty()
            && self.in_task()
            && self.heap.tasks.running.last().is_some_and(|&index| self.heap.tasks.items[index as usize].step.is_some())
    }

    /// Plain `yield value` in a sync generator: drains into the active sink array when
    /// armed, else builds `{ value, done: false }` and suspends as `suspend()` does.
    pub(crate) fn yield_step(
        &mut self,
        program: &Program,
        value: Val,
        dst: u16,
        pc: usize,
        base: usize,
        top: usize,
    ) -> Result<YieldStep, RunError> {
        if self.frames.is_empty()
            && self.heap.tasks.running.len() > self.task_floor
            && let Some(&index) = self.heap.tasks.running.last()
        {
            let task = &self.heap.tasks.items[index as usize];
            if !task.asynchronous && task.data.is_array() {
                let sink = task.data;
                self.heap.append_elements(sink, &[value])?;
                self.regs[base + dst as usize] = Val::UNDEFINED;
                self.resume_mode = Val::num(0.0);
                return Ok(YieldStep::Drained);
            }
            if let Some(step) = task.step
                && let Some((_, base, top)) = self.suspend(program, value, dst, pc, base, top)?
            {
                self.regs[base + step.dst as usize] = value;
                return Ok(YieldStep::Suspended(step.value as usize, base, top));
            }
        }
        let result = self.heap.new_iterator_result(program.pool(), value, false)?;
        match self.suspend(program, result, dst, pc, base, top)? {
            Some((next_pc, next_base, next_top)) => Ok(YieldStep::Suspended(next_pc, next_base, next_top)),
            None => Ok(YieldStep::Return(result)),
        }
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
                self.enter_spread(program, helper, Val::UNDEFINED, &args, base, top, pc, dst.into(), limits)?;
            return Ok((pc, base, top));
        }
        let owner = self.heap.tasks.items[index as usize].program_base;
        if owner == program.func_base {
            self.heap.tasks.items[index as usize].by_job = awaited;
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
            None => return Err(RunError::Fault(Fault::NoTaskProgram)),
        };
        // SAFETY: `target_ptr` points to the live main `Program` or a `Box<Program>` in
        // `self.dynamic_programs`, which is append-only during the run.
        let target: &Program = unsafe { &*target_ptr };
        let host = self.active_host.ok_or(Fault::NoTaskHost)?;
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
            Err(error) if matches!(error.inner(), RunError::Fault(Fault::NestedThrow)) => {
                self.thrown = self.nested_thrown.take();
                return Err(RunError::Fault(Fault::HostThrow));
            }
            Err(error) => return Err(error),
        }
        Ok((pc, base, top))
    }

    /// Direct `Generator.prototype.next` with the argument value already read: swaps
    /// straight into a resumable sync generator of this program.
    #[allow(clippy::too_many_arguments)]
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    pub(crate) fn resume_generator_next_direct(
        &mut self,
        program: &Program,
        generator: Val,
        value: Val,
        dst: u16,
        ret_pc: usize,
        base: usize,
        top: usize,
        limits: &Limits,
    ) -> Result<Option<(usize, usize, usize)>, RunError> {
        if self.frames.len() + self.outer_depth >= limits.call_depth {
            return Err(RunError::CallLimit);
        }
        let index = self.heap.task_of(generator);
        if self.heap.is_promise(generator) || self.heap.is_async_generator_task(index) {
            return Ok(None);
        }
        let Some(task) = self.heap.tasks.items.get(index as usize) else {
            return Ok(None);
        };
        if !matches!(task.state, task::TaskState::Start | task::TaskState::Suspended)
            || task.program_base != program.func_base
        {
            return Ok(None);
        }
        self.resume(index, value, Val::num(0.0), dst, ret_pc, base, top).map(Some)
    }

    /// Direct `Generator.prototype.next`: swaps straight into a resumable sync generator
    /// of this program without pushing `generatorMethods.next`'s frame.
    #[allow(clippy::too_many_arguments)]
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    fn resume_generator_next(
        &mut self,
        program: &Program,
        generator: Val,
        argc: usize,
        dst: u16,
        ret_pc: usize,
        base: usize,
        top: usize,
        limits: &Limits,
    ) -> Result<Option<Made>, RunError> {
        let value = if argc > 0 { self.regs[top] } else { Val::UNDEFINED };
        Ok(self
            .resume_generator_next_direct(program, generator, value, dst, ret_pc, base, top, limits)?
            .map(|(pc, base, top)| Made::Entered { pc, base, top }))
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
            closure: 0,
            ret_pc: pc as u32,
            base: base as u32,
            top: top as u32,
            dst: dst.into(),
            realm: self.current_realm,
        };
        std::mem::swap(&mut self.regs, &mut task.regs);
        std::mem::swap(&mut self.frames, &mut task.frames);
        std::mem::swap(&mut self.handlers, &mut task.handlers);
        std::mem::swap(&mut self.run_realm, &mut task.realm);
        let own_top = task.top as usize;
        task.top = top as u32;
        task.depth = (task.frames.len() + 1) as u32;
        self.outer_depth += task.depth as usize;
        task.state = task::TaskState::Running;
        let (resume_pc, slot) = (task.pc as usize, task.dst as usize);
        self.restore_realm();
        self.heap.tasks.running.push(index);
        self.regs[slot] = value;
        self.resume_mode = mode;
        Ok((resume_pc, 0, own_top))
    }

    /// Handles an operator instruction at `here` (`ret` is `here + 1` for ordinary operators
    /// and `here` for fused compare-and-branch) when an operand converts. Calls an eligible
    /// object's `valueOf`/`toString` directly, resumes on re-run, and applies the operator
    /// in Rust once all operands are primitives; falls back to `toPrimitiveRest` or
    /// `objectOperator` for anything else.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step_operator(
        &mut self,
        program: &Program,
        insn: Insn,
        here: usize,
        ret: usize,
        base: usize,
        top: usize,
        limits: &Limits,
    ) -> Result<OpStep, RunError> {
        let Some((code, a_slot, b_op, dst)) = operator_operands(insn) else {
            return Ok(OpStep::None);
        };
        let reg = |slot: u16| self.regs.get(base + slot as usize).copied().unwrap_or(Val::UNDEFINED);
        let a = reg(a_slot);
        let b = match b_op {
            Operand::Reg(slot) => reg(slot),
            Operand::Imm(imm) => Val::int(i32::from(imm)),
        };
        if !a.converts() && !b.converts() {
            return Ok(OpStep::None);
        }
        let scratch = (top - base - 1) as u32;
        let task = self.heap.tasks.running.len();
        let unary = matches!(code as u32, 9 | 10 | 17 | 18 | 19 | 20);
        let equality = code == LOOSE_EQ;

        // Re-running after a direct conversion call returned into `regs[top - 1]`.
        let resumed = self.awaiting.pop_if(|last| {
            last.task == task
                && last.base == base
                && last.pc == here
                && matches!(last.stage, AwaitingStage::First { .. } | AwaitingStage::Second { .. })
        });
        if let Some(entry) = resumed {
            let result = self.regs.get(top - 1).copied().unwrap_or(Val::UNDEFINED);
            match entry.stage {
                AwaitingStage::First { second } => {
                    if result.converts() {
                        if second {
                            return Err(RunError::Fault(Fault::ObjectToPrimitive));
                        }
                        return self.enter_primitive_rest(
                            program,
                            a,
                            false,
                            here,
                            base,
                            top,
                            scratch,
                            AwaitingStage::First { second: true },
                            limits,
                        );
                    }
                    return self.convert_second(program, insn, result, b, here, ret, base, top, limits);
                }
                AwaitingStage::Second { a: saved_a, second } => {
                    if result.converts() {
                        if second {
                            return Err(RunError::Fault(Fault::ObjectToPrimitive));
                        }
                        return self.enter_primitive_rest(
                            program,
                            b,
                            false,
                            here,
                            base,
                            top,
                            scratch,
                            AwaitingStage::Second { a: saved_a, second: true },
                            limits,
                        );
                    }
                    let a_prim = match saved_a {
                        Some(bits) => Val::num(f64::from_bits(bits)),
                        None => a,
                    };
                    return self.apply_operator(program.pool(), insn, a_prim, result, base, dst);
                }
                AwaitingStage::Result | AwaitingStage::Text { .. } | AwaitingStage::Proxy { .. } => {
                    unreachable!("filtered above")
                }
            }
        }

        let Some(helper) = self.heap.object_operator(a, b, equality) else {
            return Ok(OpStep::None);
        };
        // Operators with numeric hint (not `+` or `==`): plain `Date`s convert directly.
        // A symbol operand goes on to the checks below, which order its error.
        let symbol = |v: Val| matches!(v.unpack(), V::Symbol(_));
        if code != 0.0 && !equality && !symbol(a) && !symbol(b) {
            let a_val = if a.converts() {
                self.heap.plain_date_number(program.pool(), a)
            } else {
                Some(a)
            };
            let b_val = if unary {
                a_val
            } else if b.converts() {
                self.heap.plain_date_number(program.pool(), b)
            } else {
                Some(b)
            };
            if let (Some(a_prim), Some(b_prim)) = (a_val, b_val) {
                return self.apply_operator(program.pool(), insn, a_prim, b_prim, base, dst);
            }
        }
        if !a.converts() {
            return self.convert_second(program, insn, a, b, here, ret, base, top, limits);
        }
        match self.heap.conversion(program.pool(), a, operator_hint(code))? {
            Some(Conversion::Call { method, hint, second }) => {
                self.enter_primitive_method(program, method, a, hint, here, base, top, scratch, AwaitingStage::First { second }, limits)
            }
            Some(Conversion::Text(text)) => self.convert_second(program, insn, text, b, here, ret, base, top, limits),
            None => self.enter_operator_helper(program, helper, code, a, b, here, ret, base, top, dst, scratch, limits),
        }
    }

    /// The rest of `step_operator` once the first operand is the primitive `a`: converts
    /// `b` if it has to, then applies the operator.
    #[allow(clippy::too_many_arguments)]
    fn convert_second(
        &mut self,
        program: &Program,
        insn: Insn,
        a: Val,
        b: Val,
        here: usize,
        ret: usize,
        base: usize,
        top: usize,
        limits: &Limits,
    ) -> Result<OpStep, RunError> {
        let Some((code, a_slot, _, dst)) = operator_operands(insn) else {
            return Ok(OpStep::None);
        };
        let unary = matches!(code as u32, 9 | 10 | 17 | 18 | 19 | 20);
        if unary || !b.converts() {
            return self.apply_operator(program.pool(), insn, a, b, base, dst);
        }
        if refuses_symbol(code, a) {
            return Err(RunError::Fault(Fault::SymbolToNumber));
        }
        let scratch = (top - base - 1) as u32;
        // What `a` converted to has no root while `b` converts: only a number is held.
        let held = if self.regs[base + a_slot as usize] == a { Some(None) } else { a.as_num().map(|n| Some(n.to_bits())) };
        match self.heap.conversion(program.pool(), b, operator_hint(code))? {
            Some(Conversion::Text(text)) => return self.apply_operator(program.pool(), insn, a, text, base, dst),
            Some(Conversion::Call { method, hint, second }) if let Some(a) = held => {
                return self.enter_primitive_method(program, method, b, hint, here, base, top, scratch, AwaitingStage::Second { a, second }, limits);
            }
            _ => {}
        }
        let helper = self.heap.intrinsics[heap::OBJECT_OPERATOR];
        self.enter_operator_helper(program, helper, code, a, b, here, ret, base, top, dst, scratch, limits)
    }

    /// Direct `toString()` conversion for `String(obj)`, `stringOf(obj)` and `templatePart(obj)`
    /// called from `Insn::CallValue` (never `new`, spread, forward, or method calls).
    #[allow(clippy::too_many_arguments)]
    fn step_string_call(
        &mut self,
        program: &Program,
        argc: usize,
        base: usize,
        top: usize,
        ret_pc: usize,
        limits: &Limits,
    ) -> Result<Option<Made>, RunError> {
        if self.heap.construct_call || argc == 0 {
            return Ok(None);
        }
        let here = self.fault_pc;
        if here + 1 != ret_pc
            || !matches!(program.insn(here), Some(Insn::CallValue { .. }))
        {
            return Ok(None);
        }
        let arg = self.regs[top];
        if !arg.converts() {
            return Ok(None);
        }
        let scratch = (top - base - 1) as u32;
        let task = self.heap.tasks.running.len();
        let resumed = self.awaiting.pop_if(|last| {
            last.task == task
                && last.base == base
                && last.pc == here
                && matches!(last.stage, AwaitingStage::Text { .. })
        });
        if let Some(Awaiting { stage: AwaitingStage::Text { second }, .. }) = resumed {
            let result = self.regs.get(top - 1).copied().unwrap_or(Val::UNDEFINED);
            if result.converts() {
                if second {
                    return Err(RunError::Fault(Fault::ObjectToPrimitive));
                }
                let OpStep::Entered { base, top, pc } = self.enter_primitive_rest(
                    program,
                    arg,
                    true,
                    here,
                    base,
                    top,
                    scratch,
                    AwaitingStage::Text { second: true },
                    limits,
                )? else {
                    return Ok(None);
                };
                return Ok(Some(Made::Entered { pc, base, top }));
            }
            let text = match result.unpack() {
                V::Symbol(_) => return Err(RunError::Fault(Fault::SymbolToString)),
                V::BigInt(_) => {
                    let digits = self.heap.bigint_units(result, 10).unwrap_or_default();
                    self.heap.alloc_str(&digits)?
                }
                _ => match self.heap.primitive_text(program.pool(), result)? {
                    Some(text) => text,
                    None => return Err(RunError::Fault(Fault::ObjectToPrimitive)),
                },
            };
            return Ok(Some(Made::Value(text)));
        }
        let (method, hint, second) = match self.heap.conversion(program.pool(), arg, Hint::String)? {
            Some(Conversion::Call { method, hint, second }) => (method, hint, second),
            Some(Conversion::Text(text)) => return Ok(Some(Made::Value(text))),
            None => return Ok(None),
        };
        let OpStep::Entered { base, top, pc } = self.enter_primitive_method(
            program,
            method,
            arg,
            hint,
            here,
            base,
            top,
            scratch,
            AwaitingStage::Text { second },
            limits,
        )? else {
            return Ok(None);
        };
        Ok(Some(Made::Entered { pc, base, top }))
    }

    /// Enters an object's `valueOf`/`toString` directly, returning to `here` with `stage`.
    #[allow(clippy::too_many_arguments)]
    fn enter_primitive_method(
        &mut self,
        program: &Program,
        method: Val,
        receiver: Val,
        hint: Option<Hint>,
        here: usize,
        base: usize,
        top: usize,
        scratch: u32,
        stage: AwaitingStage,
        limits: &Limits,
    ) -> Result<OpStep, RunError> {
        self.fault_pc = here;
        let task = self.heap.tasks.running.len();
        let (new_base, new_top, pc) =
            self.enter_spread(program, method, receiver, hint.map(Hint::text).as_slice(), base, top, here, scratch, limits)?;
        self.awaiting.push(Awaiting { task, base, pc: here, stage, method, this: receiver });
        Ok(OpStep::Entered { base: new_base, top: new_top, pc })
    }

    /// Enters `toPrimitiveRest(receiver, prefer_string)` after the first method returned an object.
    #[allow(clippy::too_many_arguments)]
    fn enter_primitive_rest(
        &mut self,
        program: &Program,
        receiver: Val,
        prefer_string: bool,
        here: usize,
        base: usize,
        top: usize,
        scratch: u32,
        stage: AwaitingStage,
        limits: &Limits,
    ) -> Result<OpStep, RunError> {
        let rest = self.heap.intrinsics[heap::TO_PRIMITIVE_REST];
        if !rest.is_function() {
            return Err(RunError::Fault(Fault::ObjectToPrimitive));
        }
        self.fault_pc = here;
        let task = self.heap.tasks.running.len();
        let (new_base, new_top, pc) = self.enter_spread(
            program,
            rest,
            Val::UNDEFINED,
            &[receiver, Val::bool(prefer_string)],
            base,
            top,
            here,
            scratch,
            limits,
        )?;
        self.awaiting.push(Awaiting { task, base, pc: here, stage, method: Val::UNDEFINED, this: Val::UNDEFINED });
        Ok(OpStep::Entered { base: new_base, top: new_top, pc })
    }

    /// Enters `objectOperator(code, a, b)` for anything direct conversion declines.
    #[allow(clippy::too_many_arguments)]
    fn enter_operator_helper(
        &mut self,
        program: &Program,
        helper: Val,
        code: f64,
        a: Val,
        b: Val,
        here: usize,
        ret: usize,
        base: usize,
        top: usize,
        dst: Option<u16>,
        scratch: u32,
        limits: &Limits,
    ) -> Result<OpStep, RunError> {
        self.fault_pc = here;
        let target_dst = dst.map_or(scratch, u32::from);
        let (new_base, new_top, pc) = self.enter_spread(
            program,
            helper,
            Val::UNDEFINED,
            &[Val::num(code), a, b],
            base,
            top,
            ret,
            target_dst,
            limits,
        )?;
        if dst.is_none() {
            self.await_result(here, base);
        }
        Ok(OpStep::Entered { base: new_base, top: new_top, pc })
    }

    /// Applies operator `insn` in Rust to already-primitive operands `a` and `b`.
    fn apply_operator(
        &mut self,
        pool: Pool<'_>,
        insn: Insn,
        a: Val,
        b: Val,
        base: usize,
        dst: Option<u16>,
    ) -> Result<OpStep, RunError> {
        let value = match insn {
            Insn::Add { .. } | Insn::AddImm { .. } | Insn::AddLoop { .. } => {
                self.heap.operate(pool, Arith::Add, a, b)?
            }
            Insn::Sub { .. } | Insn::SubImm { .. } => self.heap.operate(pool, Arith::Sub, a, b)?,
            Insn::Mul { .. } | Insn::MulImm { .. } => self.heap.operate(pool, Arith::Mul, a, b)?,
            Insn::Div { .. } => self.heap.operate(pool, Arith::Div, a, b)?,
            Insn::Rem { .. } | Insn::RemImm { .. } => self.heap.operate(pool, Arith::Rem, a, b)?,
            Insn::Pow { .. } => self.heap.operate(pool, Arith::Pow, a, b)?,
            Insn::BitAnd { .. } => self.heap.operate(pool, Arith::BitAnd, a, b)?,
            Insn::BitOr { .. } => self.heap.operate(pool, Arith::BitOr, a, b)?,
            Insn::BitXor { .. } => self.heap.operate(pool, Arith::BitXor, a, b)?,
            Insn::Shl { .. } => self.heap.operate(pool, Arith::Shl, a, b)?,
            Insn::Shr { .. } => self.heap.operate(pool, Arith::Shr, a, b)?,
            Insn::UShr { .. } => self.heap.operate(pool, Arith::UShr, a, b)?,
            Insn::Neg { .. } => self.heap.operate(pool, Arith::Neg, a, a)?,
            Insn::BitNot { .. } => self.heap.operate(pool, Arith::BitNot, a, a)?,
            Insn::ToNumber { .. } => self.heap.operate(pool, Arith::ToNumber, a, a)?,
            Insn::ToNumeric { .. } => self.heap.operate(pool, Arith::ToNumeric, a, a)?,
            Insn::Inc { .. } | Insn::IncLoop { .. } => self.heap.operate(pool, Arith::Inc, a, a)?,
            Insn::Dec { .. } => self.heap.operate(pool, Arith::Dec, a, a)?,
            Insn::Less { .. } => Val::bool(value::less(pool, &self.heap, a, b, false)?),
            Insn::LessEq { .. } => Val::bool(less_eq(pool, &self.heap, a, b)?),
            Insn::Greater { .. } => Val::bool(value::less(pool, &self.heap, b, a, false)?),
            Insn::GreaterEq { .. } => Val::bool(less_eq(pool, &self.heap, b, a)?),
            Insn::LooseEq { .. } => Val::bool(loose_eq(pool, &self.heap, a, b)?),
            Insn::JumpIfNotLess { .. } => {
                return Ok(OpStep::Branch(value::less(pool, &self.heap, a, b, false)?));
            }
            Insn::JumpIfNotGreater { .. } => {
                return Ok(OpStep::Branch(value::less(pool, &self.heap, b, a, false)?));
            }
            _ => return Ok(OpStep::None),
        };
        if let Some(dst) = dst {
            self.regs[base + dst as usize] = value;
        }
        Ok(OpStep::Done)
    }

    /// [`step_proxy`](Self::step_proxy) with `key` a primitive.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step_proxy_index(
        &mut self,
        program: &Program,
        proxy: Val,
        key: Val,
        op: ProxyOp,
        here: usize,
        base: usize,
        top: usize,
        limits: &Limits,
    ) -> Result<ProxyStep, RunError> {
        let atom = self.heap.key(program.pool(), key)?;
        self.step_proxy(program, proxy, atom, op, here, base, top, limits)
    }

    /// `op` on property `atom` of a `Proxy` whose target is none, without the prelude: with no
    /// trap for it, what the target answers by itself; else enters the trap, a function that is
    /// a data property, and checks what it says when the instruction runs again.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step_proxy(
        &mut self,
        program: &Program,
        proxy: Val,
        atom: u32,
        op: ProxyOp,
        here: usize,
        base: usize,
        top: usize,
        limits: &Limits,
    ) -> Result<ProxyStep, RunError> {
        let pool = program.pool();
        let task = self.heap.tasks.running.len();
        let scratch = (top - base - 1) as u32;
        if let Some(Awaiting { stage: AwaitingStage::Proxy { target, op }, .. }) = self.awaiting.pop_if(|last| {
            last.task == task
                && last.base == base
                && last.pc == here
                && matches!(last.stage, AwaitingStage::Proxy { .. })
        }) {
            let result = self.regs.get(top - 1).copied().unwrap_or(Val::UNDEFINED);
            let answer = if op == ProxyOp::Get { result } else { Val::bool(result.truthy()) };
            if answer == Val::FALSE && matches!(op, ProxyOp::Set(_)) {
                if self.sloppy_at(program, here) {
                    return Ok(ProxyStep::Value(answer));
                }
            } else if self.heap.trap_may_answer(pool, target, atom, op, answer)? {
                return Ok(ProxyStep::Value(answer));
            }
            // The prelude says why, and throws.
            let refuse = self.heap.intrinsics[heap::TRAP_REFUSED];
            let key = self.heap.atom_to_val(pool, atom)?;
            let (code, value) = match op {
                ProxyOp::Get => (0, result),
                ProxyOp::Set(value) => (1, value),
                ProxyOp::Has => (2, Val::UNDEFINED),
            };
            let args = [Val::int(code), target, key, value, answer];
            let (base, top, pc) = self.enter_spread(program, refuse, Val::UNDEFINED, &args, base, top, here, scratch, limits)?;
            return Ok(ProxyStep::Entered { base, top, pc });
        }
        let Some((target, handler)) = self.heap.proxy_record(proxy) else {
            return Ok(ProxyStep::None);
        };
        if handler == Val::NULL || self.heap.is_private_atom(atom) {
            return Ok(ProxyStep::None);
        }
        let name = match op {
            ProxyOp::Get => value::GET,
            ProxyOp::Set(_) => value::SET,
            ProxyOp::Has => self.heap.proxy_trap_atoms(pool)[2],
        };
        let trap = match self.heap.shared_data(handler, name)? {
            None => self.heap.data_get_readonly(handler, name),
            known => {
                if op == ProxyOp::Get
                    && known.is_some_and(Val::is_nullish)
                    && let Some(value) = self.heap.shared_data(target, atom)?
                {
                    return Ok(ProxyStep::Value(value));
                }
                known.filter(|trap| !trap.is_nullish())
            }
        };
        let Some(trap) = trap else {
            let answer = match op {
                ProxyOp::Get => self.heap.get_trapless(pool, proxy, atom)?,
                ProxyOp::Has => self.heap.has_trapless(pool, proxy, atom)?.map(Val::bool),
                ProxyOp::Set(value) => self.heap.try_proxy_set_trapless(pool, proxy, atom, value)?.then_some(Val::TRUE),
            };
            return Ok(answer.map_or(ProxyStep::None, ProxyStep::Value));
        };
        // The global object's properties are not all in its structure.
        if self.heap.proxy_id(target).is_some() || self.heap.is_global_object(target) || !self.heap.enterable(trap) {
            return Ok(ProxyStep::None);
        }
        let prop = self.heap.atom_to_val(pool, atom)?;
        self.fault_pc = here;
        let entered = match op {
            ProxyOp::Get => self.enter_spread(program, trap, handler, &[target, prop, proxy], base, top, here, scratch, limits),
            ProxyOp::Set(value) => {
                self.enter_spread(program, trap, handler, &[target, prop, value, proxy], base, top, here, scratch, limits)
            }
            ProxyOp::Has => self.enter_spread(program, trap, handler, &[target, prop], base, top, here, scratch, limits),
        };
        let (new_base, new_top, entry) = entered?;
        self.awaiting.push(Awaiting { task, base, pc: here, stage: AwaitingStage::Proxy { target, op }, method: trap, this: handler });
        Ok(ProxyStep::Entered { base: new_base, top: new_top, pc: entry })
    }

    /// The getter or setter call a failed property access needs, when that is why it
    /// failed.
    pub(crate) fn accessor_call(&mut self, error: &RunError) -> Option<heap::Pending> {
        match error {
            RunError::Fault(Fault::AccessorCall) => self.heap.pending.take(),
            _ => None,
        }
    }

    /// A method call's callee on an inline cache miss: a getter's result when the call is
    /// back after one ran (see `catch`), or looked up and cached. Out of line, so the
    /// `match` loop stays small.
    #[cold]
    #[inline(never)]
    fn method_callee(&mut self, pool: Pool<'_>, site: usize, target: Val, here: usize, base: usize, top: usize) -> Result<Val, RunError> {
        if let Some(callee) = self.awaited(here, base, top) {
            return Ok(callee);
        }
        let atom = self.sites[site].atom;
        if let Some(ic) = self.heap.site_ic(pool, target, atom) {
            self.cache(site, ic);
        }
        self.heap.get(pool, target, atom)
    }

    /// When a property access (the instruction at `fault_pc`) failed because it met a
    /// getter or setter: enters it, as if the instruction had made the call, and gives
    /// where to continue. A read or native's result lands in its register, a setter's in
    /// the frame's last one (unused). A method call comes back to itself to make the call
    /// with the getter's result, and an index instruction with its key converted. The interpreters' fast paths never see accessors:
    /// they fail into `catch`, which comes here.
    fn resume_accessor(
        &mut self,
        program: &Program,
        mut call: heap::Pending,
        limits: &Limits,
    ) -> Result<(usize, usize, usize), RunError> {
        self.proxy_write_mode(program, &mut call);
        let here = self.fault_pc;
        let base = self.frame_base();
        let frame = program.frame_at(here).unwrap_or(0) as usize;
        let top = base + frame;
        let scratch = (frame as u32).saturating_sub(1);
        let (dst, ret) = match program.insn(here).map(Insn::plain) {
            Some(_) if call.again => {
                self.await_result(here, base);
                (scratch, here)
            }
            Some(
                Insn::GetProp { dst, .. }
                | Insn::GetIndex { dst, .. }
                | Insn::PrivateGet { dst, .. }
                | Insn::HasProp { dst, .. }
                | Insn::WithHas { dst, .. }
                | Insn::Native { dst, .. }
                | Insn::InstanceOf { dst, .. },
            ) => (u32::from(dst), here + 1),
            Some(Insn::SetProp { .. } | Insn::DefineProp { .. } | Insn::SetIndex { .. } | Insn::PrivateSet { .. }) => (scratch, here + 1),
            Some(Insn::CallMethod { .. } | Insn::CallMethodSpread { .. }) => {
                self.await_result(here, base);
                (scratch, here)
            }
            _ => return Err(RunError::Fault(Fault::AccessorCall)),
        };
        let args = call.args();
        // `catch` gives (pc, base, top); `enter_spread` gives (base, top, pc).
        let (base, top, pc) =
            self.enter_spread(program, call.function, call.this, args, base, top, ret, dst, limits)?;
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
        mut call: heap::Pending,
        dst: u32,
        ret: usize,
        base: usize,
        top: usize,
        limits: &Limits,
    ) -> Result<(usize, usize, usize), RunError> {
        self.proxy_write_mode(program, &mut call);
        let args = call.args();
        let (base, top, pc) =
            self.enter_spread(program, call.function, call.this, args, base, top, ret, dst, limits)?;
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
        let Some(Insn::CopyProps { dst, args }) = program.insn(here) else {
            return Err(RunError::Fault(Fault::SpreadGetters));
        };
        let base = self.frame_base();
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
            base,
            top,
            here + 1,
            u32::from(dst),
            limits,
        )?;
        Ok((pc, base, top))
    }

    /// Whether the method call at `site` of `target`, an array or a string, means the built-in
    /// method by that name without looking it up: in the prelude, or without one.
    pub(crate) fn calls_by_name(&self, site: usize, target: Val) -> bool {
        let proto = match target.unpack() {
            V::Array(_) => heap::ARRAY_PROTO,
            V::Str(_) => heap::STRING_PROTO,
            _ => return false,
        };
        site < self.prelude_sites || !self.heap.registered(proto)
    }

    /// Fills site `site`'s inline cache with `ic`.
    #[inline]
    pub(crate) fn cache(&mut self, site: usize, ic: heap::Ic) {
        if let Some(entry) = self.sites.get_mut(site) {
            entry.ic = ic;
        }
    }

    /// Whether the instruction at `pc` of the frame at `base` is one of those.
    #[inline]
    pub(crate) fn runs_again(&self, base: usize, pc: usize) -> bool {
        self.awaiting.last().is_some_and(|last| last.base == base && last.pc == pc)
    }

    /// Notes that the instruction at `pc` of the frame at `base` runs again once the call it
    /// makes returns, whose result goes to the frame's last register.
    pub(crate) fn await_result(&mut self, pc: usize, base: usize) {
        self.awaiting.push(Awaiting {
            task: self.heap.tasks.running.len(),
            base,
            pc,
            stage: AwaitingStage::Result,
            method: Val::UNDEFINED,
            this: Val::UNDEFINED,
        });
    }

    /// What the call the instruction at `pc` made returned, once.
    pub(crate) fn awaited(&mut self, pc: usize, base: usize, top: usize) -> Option<Val> {
        let here = Awaiting {
            task: self.heap.tasks.running.len(),
            base,
            pc,
            stage: AwaitingStage::Result,
            method: Val::UNDEFINED,
            this: Val::UNDEFINED,
        };
        self.awaiting.pop_if(|last| *last == here)?;
        self.regs.get(top - 1).copied()
    }

    /// Forgets the instructions that a throw caught in the frame at `base` left.
    fn stop_awaiting(&mut self, base: usize) {
        let task = self.heap.tasks.running.len();
        while self.awaiting.pop_if(|last| (last.task, last.base) >= (task, base)).is_some() {}
    }

    /// The key an index instruction uses. An object is converted first: the error is the
    /// call that does it (`Fault::AccessorCall`), after which the instruction runs again.
    #[inline]
    pub(crate) fn index_key(&mut self, pool: Pool<'_>, pc: usize, base: usize, top: usize, key: Val) -> Result<Val, RunError> {
        if !key.converts() {
            return Ok(key);
        }
        self.object_key(pool, pc, base, top, key)
    }

    #[inline(never)]
    fn object_key(&mut self, pool: Pool<'_>, pc: usize, base: usize, top: usize, key: Val) -> Result<Val, RunError> {
        if let Some(made) = self.awaited(pc, base, top) {
            if !made.converts() {
                return Ok(made);
            }
            // Its `toString` gave an object. What this calls gives a primitive or throws.
            let rest = self.heap.intrinsics[heap::TO_PRIMITIVE_REST];
            return Err(self.heap.ask_again(rest, Val::UNDEFINED, &[key, Val::bool(true)]));
        }
        Err(match self.heap.conversion(pool, key, Hint::String)? {
            Some(Conversion::Text(text)) => return Ok(text),
            Some(Conversion::Call { method, hint: None, .. }) => self.heap.ask_again(method, key, &[]),
            _ => self.heap.convert_key(key, true),
        })
    }

    /// `error` told with what it was about, from the instruction that raised it and its
    /// operands: which property a read was after, what the called value was. Called while
    /// the failing frame is still the newest, so its registers are still there.
    fn detail(&mut self, program: &Program, error: RunError) -> RunError {
        let RunError::Fault(fault) = error else {
            return error;
        };
        let Some(message) = self.detail_message(program, fault) else {
            return error;
        };
        RunError::Detailed {
            fault,
            message,
        }
    }

    fn detail_message(&mut self, program: &Program, fault: Fault) -> Option<String> {
        let insn = program.insn(self.fault_pc)?.plain();
        // Callee frames start at their caller's `top`.
        let base = self.frame_base();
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
        let at = self.fault_pc;
        let written = |slot: u32| self.written(program, at, slot as u16).unwrap_or_else(|| show(reg(slot)));
        // `new f()`: the read of its `prototype`, the object, the call, in that order.
        let constructs = |callee: u16| {
            let near = |at: usize| program.insn(at);
            [at.wrapping_sub(1), at, at + 1].into_iter().any(|at| {
                matches!(near(at), Some(Insn::NewObjectProto { callee: made, .. }) if made == callee)
            })
        };
        let message = match (fault, insn) {
            (Fault::ReadNullish, Insn::GetProp { site: at, .. }) if site(at)?.new_prototype || constructs(site(at)?.obj) => {
                format!("{} is not a constructor", written(site(at)?.obj.into()))
            }
            (Fault::ReadNullish, Insn::GetProp { site: at, .. })
                if let Some(taken) = self.taken_apart(program, self.fault_pc, site(at)?.obj) =>
            {
                let site = site(at)?;
                let value = reg(site.obj.into());
                let taken = if taken.is_empty() { self.kind_and_value(program, value) } else { taken };
                format!("Cannot destructure property '{}' of '{taken}' as it is {}.", name(site), show(value))
            }
            (Fault::ReadNullish, Insn::GetProp { site: at, .. }) => {
                let site = site(at)?;
                let object = show(reg(site.obj.into()));
                format!("Cannot read properties of {object} (reading '{}')", name(site))
            }
            (Fault::ReadNullish, Insn::CallMethod { args, .. }) => {
                let site = site(op(args))?;
                let object = show(reg(site.obj.into()));
                format!("Cannot read properties of {object} (reading '{}')", name(site))
            }
            (Fault::ReadNullish, Insn::GetIndex { obj, key, .. }) => {
                let (object, key) = (show(reg(obj.into())), self.property_name(program, reg(key.into())));
                format!("Cannot read properties of {object} (reading '{key}')")
            }
            (Fault::ReadNullish, Insn::Native { args, .. })
                if matches!(op(args), crate::native::id::SUPER_GET | crate::native::id::SUPER_GET_NAMED) =>
            {
                // Native operands are `[native, len, slots...]`: the prototype read (or, by
                // name, the object whose prototype was null), key, this.
                let object = if op(args) == crate::native::id::SUPER_GET { show(reg(op(args + 2))) } else { "null".into() };
                let key = self.property_name(program, reg(op(args + 3)));
                format!("Cannot read properties of {object} (reading '{key}')")
            }
            (Fault::SetNullish, Insn::SetProp { site: at, .. }) => {
                let site = site(at)?;
                let object = show(reg(site.obj.into()));
                format!("Cannot set properties of {object} (setting '{}')", name(site))
            }
            (Fault::SetNullish, Insn::SetIndex { obj, key, .. }) => {
                let (object, key) = (show(reg(obj.into())), self.property_name(program, reg(key.into())));
                format!("Cannot set properties of {object} (setting '{key}')")
            }
            (Fault::ReadOnly | Fault::GetterOnly | Fault::NotExtensible, Insn::SetProp { site: at, .. })
                if let Some(tag) = self.heap.namespace_tag(program.pool(), reg(site(at)?.obj.into())) =>
            {
                format!("Cannot assign to property '{}' of [object {tag}]", name(site(at)?))
            }
            (Fault::ReadOnly | Fault::GetterOnly | Fault::NotExtensible, Insn::SetIndex { obj, key, .. })
                if let Some(tag) = self.heap.namespace_tag(program.pool(), reg(obj.into())) =>
            {
                format!("Cannot assign to property '{}' of [object {tag}]", self.property_name(program, reg(key.into())))
            }
            (Fault::ReadOnly, Insn::SetProp { site: at, .. }) => {
                let site = site(at)?;
                format!(
                    "Cannot assign to read only property '{}' of {}",
                    name(site),
                    self.assign_target(program, reg(site.obj.into())),
                )
            }
            (Fault::ReadOnly, Insn::SetIndex { obj, key, .. }) => {
                format!(
                    "Cannot assign to read only property '{}' of {}",
                    self.property_name(program, reg(key.into())),
                    self.assign_target(program, reg(obj.into())),
                )
            }
            (Fault::NotFunction | Fault::NotConstructor, Insn::CallThis { args, .. } | Insn::CallSpread { args, .. })
                if program.arms_super(at) =>
            {
                format!(
                    "Super constructor {} of {} is not a constructor",
                    self.super_constructor_text(program, reg(op(args))),
                    self.super_class_name(program),
                )
            }
            (Fault::NotFunction | Fault::NotConstructor, Insn::CallThis { args, .. } | Insn::CallSpread { args, .. })
                if constructs(op(args) as u16) =>
            {
                format!("{} is not a constructor", written(op(args)))
            }
            (Fault::NotFunction | Fault::NotConstructor, Insn::NewObjectProto { callee, .. }) if callee != load::NO_CALLEE => {
                format!("{} is not a constructor", written(callee.into()))
            }
            (Fault::StepNotObject, Insn::StepResult { result }) => {
                format!("Iterator result {} is not an object", self.property_name(program, reg(result.into())))
            }
            // A `for...of`'s own call of `next`.
            (Fault::NotFunction, Insn::CallThis { args, .. })
                if matches!(program.insn(at + 1), Some(Insn::StepResult { .. })) =>
            {
                format!("{} is not a function", self.kind_and_value(program, reg(op(args))))
            }
            (
                Fault::NotFunction,
                Insn::CallValue { args, .. }
                | Insn::CallThis { args, .. }
                | Insn::CallSpread { args, .. },
            ) => format!("{} is not a function", written(op(args))),
            (
                Fault::NotFunction,
                Insn::CallMethod { args, .. } | Insn::CallMethodSpread { args, .. },
            ) => format!("{} is not a function", self.written_method(program, at, args)?),
            (Fault::NotFunction | Fault::NotConstructor, Insn::CallForward { args, .. }) => {
                format!(
                    "Super constructor {} of {} is not a constructor",
                    self.super_constructor_text(program, reg(op(args))),
                    self.super_class_name(program),
                )
            }
            (Fault::NeedsNew, Insn::CallValue { args, .. } | Insn::CallThis { args, .. } | Insn::CallSpread { args, .. }) => {
                self.needs_new_message(program, reg(op(args)))
            }
            (Fault::NeedsNew, Insn::CallMethod { args, .. } | Insn::CallMethodSpread { args, .. }) => {
                let site = site(op(args))?;
                self.needs_new_message(program, self.heap.value_cached(reg(site.obj.into()), site.ic)?)
            }
            (Fault::NotExtensible, Insn::SetIndex { obj, .. }) if self.heap.length_is_fixed(reg(obj.into())) => {
                format!("Cannot assign to read only property 'length' of {}", self.assign_target(program, reg(obj.into())))
            }
            // The last element stayed: setting `length` stopped there.
            (Fault::Undeletable, Insn::SetProp { site: at, .. }) => {
                let site = site(at).filter(|site| site.atom == value::LENGTH)?;
                let target = reg(site.obj.into());
                let last = self.heap.iter_len(program.pool(), target).ok()? - 1.0;
                format!("Cannot delete property '{last}' of {}", self.object_text(program, target))
            }
            (Fault::NotExtensible, Insn::SetProp { site: at, .. }) => {
                format!("Cannot add property {}, object is not extensible", name(site(at)?))
            }
            (Fault::NotExtensible, Insn::SetIndex { key, .. }) => {
                format!("Cannot add property {}, object is not extensible", self.property_name(program, reg(key.into())))
            }
            (Fault::GetterOnly, Insn::SetProp { site: at, .. }) => {
                let site = site(at)?;
                let object = self.object_text(program, reg(site.obj.into()));
                format!("Cannot set property {} of {object} which has only a getter", name(site))
            }
            (Fault::GetterOnly, Insn::SetIndex { obj, key, .. }) => {
                let (object, key) = (self.object_text(program, reg(obj.into())), self.property_name(program, reg(key.into())));
                format!("Cannot set property {key} of {object} which has only a getter")
            }
            (Fault::SetOnPrimitive, Insn::SetProp { site: at, .. }) => {
                let site = site(at)?;
                format!("Cannot create property '{}' on {}", name(site), self.assign_target(program, reg(site.obj.into())))
            }
            (Fault::SetOnPrimitive, Insn::SetIndex { obj, key, .. }) => {
                let key = self.property_name(program, reg(key.into()));
                format!("Cannot create property '{key}' on {}", self.assign_target(program, reg(obj.into())))
            }
            (Fault::InNeedsObject, Insn::HasProp { key, obj, .. }) => {
                let (key, value) = (reg(key.into()), reg(obj.into()));
                let (key, value) = (self.property_name(program, key), self.property_name(program, value));
                format!("Cannot use 'in' operator to search for '{key}' in {value}")
            }
            (Fault::InstanceofNotCallable, Insn::InstanceOf { class, .. }) => {
                let callable = matches!(reg(class.into()).unpack(), V::Object(_) | V::Array(_));
                format!("Right-hand side of 'instanceof' is not {}", if callable { "callable" } else { "an object" })
            }
            (
                Fault::NoArrayMethod | Fault::NoStringMethod,
                Insn::CallMethod { args, .. },
            ) => {
                let site = site(op(args))?;
                let object = self.written(program, self.fault_pc, site.obj);
                let object = object.unwrap_or_else(|| "(intermediate value)".into());
                format!("{object}.{} is not a function", name(site))
            }
            (Fault::LocalUnset, Insn::GetLocal { slot, .. } | Insn::GetCell { slot, .. })
                if program.derived_this(self.fault_pc, slot) =>
            {
                "Must call super constructor in derived class before accessing 'this' or returning from derived constructor".into()
            }
            // The only local a program can set up twice.
            (Fault::SetLocalUnset, Insn::InitLocal { .. } | Insn::InitCell { .. }) => {
                "Super constructor may only be called once".into()
            }
            (Fault::NotDestructured, Insn::Native { args, .. }) => {
                // Native operands are `[native, len, slots...]`.
                let slot = op(args + 2) as u16;
                let value = reg(slot.into());
                let taken = match self.taken_apart(program, self.fault_pc, slot) {
                    Some(taken) if taken.is_empty() => self.kind_and_value(program, value),
                    taken => taken.unwrap_or_else(|| show(value)),
                };
                format!("Cannot destructure '{taken}' as it is {}.", show(value))
            }
            (
                Fault::LocalUnset,
                Insn::GetLocal { slot, .. } | Insn::GetCell { slot, .. },
            )
            | (
                Fault::SetLocalUnset,
                Insn::SetLocal { slot, .. } | Insn::SetCell { slot, .. },
            ) => {
                let name = program.local_name(self.fault_pc, slot)?;
                format!("Cannot access '{name}' before initialization")
            }
            (Fault::GlobalUnset, Insn::GetGlobal { cell, .. }) => {
                format!("Cannot access '{}' before initialization", program.global_name(at, cell)?)
            }
            (Fault::NotIterable, Insn::IterLen { src, .. } | Insn::ArrayExtend { src, .. }) => {
                format!("{} is not iterable", written(src.into()))
            }
            (Fault::NotIterable, Insn::CallSpread { .. } | Insn::CallMethodSpread { .. }) => {
                "Spread syntax requires ...iterable[Symbol.iterator] to be a function".into()
            }
            (Fault::NotExtensible, Insn::Native { args, .. })
                if matches!(crate::native::NATIVES.get(op(args) as usize), Some(&("defineProperty" | "defineAccessor"))) =>
            {
                format!("Cannot define property {}, object is not extensible", self.property_name(program, reg(op(args + 3))))
            }
            (Fault::NotConfigurable, Insn::Native { args, .. }) => {
                let native = crate::native::NATIVES.get(op(args) as usize).copied();
                // Native operands are `[native, len, slots...]`. The key is the second slot.
                let key_at = if native == Some("defineProperty") || native == Some("defineAccessor") {
                    args + 3
                } else {
                    return None;
                };
                format!("Cannot redefine property: {}", self.property_name(program, reg(op(key_at))))
            }
            (Fault::NotExtensible, Insn::DefineProp { site: at, .. }) => {
                format!("Cannot define property {}, object is not extensible", name(site(at)?))
            }
            (Fault::NotConfigurable, Insn::DefineProp { site: at, .. }) => {
                format!("Cannot redefine property: {}", name(site(at)?))
            }
            _ => return None,
        };
        Some(message)
    }


    /// What an assignment that failed was to, as V8 says it: `object '#<Point>'`,
    /// `function 'function f() {}'`, `string 'abc'`.
    fn assign_target(&self, program: &Program, value: Val) -> String {
        let kind = match value.unpack() {
            V::Str(_) => "string",
            V::Num(_) => "number",
            V::Bool(_) => "boolean",
            V::Symbol(_) => "symbol",
            V::BigInt(_) => "bigint",
            V::Fn(_) | V::Closure(_) => return format!("function '{}'", self.object_text(program, value)),
            V::Object(_) if self.heap.constructor(value).is_some() => {
                return format!("function '{}'", self.object_text(program, value));
            }
            _ => return format!("object '{}'", self.object_text(program, value)),
        };
        format!("{kind} '{}'", self.property_name(program, value))
    }

    /// `"Name: message"` of an error, from its data properties that are strings, as V8
    /// reads them: an accessor or anything else counts as empty.
    fn error_text_readonly(&self, program: &Program, value: Val) -> String {
        let pool = program.pool();
        let text = |name: &str| {
            let name: Vec<u16> = name.encode_utf16().collect();
            let prop = self.heap.lookup_atom(pool, &name).map(|atom| self.heap.readonly_prop(value, atom));
            match prop {
                Some(heap::ReadonlyProp::Value(v)) => match v.unpack() {
                    V::Str(s) => units(pool, &self.heap, s).lossy(),
                    _ => String::new(),
                },
                _ => String::new(),
            }
        };
        let (name, message) = (text("name"), text("message"));
        match (name.is_empty(), message.is_empty()) {
            (true, _) => message,
            (_, true) => name,
            _ => format!("{name}: {message}"),
        }
    }

    /// An object as V8's `NoSideEffectToString` shows it, without running JS:
    /// function source text, error `"Name: message"`, `#<Name>` only while `toString`
    /// is `Object.prototype.toString`, else `[object Tag]`.
    fn object_text(&self, program: &Program, value: Val) -> String {
        let pool = program.pool();
        let wrapper = match value.unpack() {
            V::Str(_) => Some("String"),
            V::Num(_) => Some("Number"),
            V::Bool(_) => Some("Boolean"),
            V::Symbol(_) => Some("Symbol"),
            V::BigInt(_) => Some("BigInt"),
            _ => None,
        };
        if let Some(wrapper) = wrapper {
            return format!("[object {wrapper}]");
        }
        // V8 shows a proxy as its target, without asking the handler.
        let mut value = value;
        while let Some((target, _)) = self.heap.proxy_record(value) {
            if target == Val::NULL {
                return "#<Object>".into();
            }
            value = target;
        }
        if value.is_function() || self.heap.constructor(value).is_some() {
            return self.heap.function_display_text(pool, value);
        }
        if !self.heap.has_object_to_string() {
            // Bare VM without the prelude.
            if value.is_array() {
                return "[object Array]".into();
            }
            let made = value.as_object().and_then(|index| self.heap.objects.get(index)).map(|rec| rec.made_func);
            let made = made.filter(|&func| func != heap::NO_MADE_FUNC);
            let name = made.and_then(|func| self.heap.fn_meta(pool, func)).map(|meta| String::from_utf16_lossy(meta.name.units(pool.units)));
            return format!("#<{}>", name.filter(|name| !name.is_empty() && name != "<anonymous>").as_deref().unwrap_or("Object"));
        }
        let to_string = match self.heap.readonly_prop(value, value::TO_STRING) {
            heap::ReadonlyProp::Value(to_string) => to_string,
            _ => Val::UNDEFINED,
        };
        if self.heap.is_error_object(value) || self.heap.is_error_to_string(to_string) {
            return self.error_text_readonly(program, value);
        }
        if self.heap.is_object_to_string(to_string)
        {
            const CONSTRUCTOR_U16: &[u16] = &[
                b'c' as u16, b'o' as u16, b'n' as u16, b's' as u16, b't' as u16, b'r' as u16,
                b'u' as u16, b'c' as u16, b't' as u16, b'o' as u16, b'r' as u16,
            ];
            if let Some(ctor_atom) = self.heap.lookup_atom(pool, CONSTRUCTOR_U16)
                && let heap::ReadonlyProp::Value(ctor) = self.heap.readonly_prop(value, ctor_atom)
                && (ctor.is_function() || self.heap.constructor(ctor).is_some())
                && self.heap.proxy_id(ctor).is_none()
                && let Some(name) = self.heap.function_own_name_readonly(pool, ctor)
                && !name.is_empty()
            {
                return format!("#<{name}>");
            }
        }
        self.heap.object_proto_tag(pool, value)
    }

    fn needs_new_message(&self, program: &Program, class: Val) -> String {
        let function = self.heap.constructor(class).unwrap_or(class);
        if let Some(None) = self.heap.function_source(program.pool(), function) {
            return format!("Constructor {} requires 'new'", self.function_name(program, class));
        }
        match self.function_name(program, class) {
            name if name.is_empty() => "Class constructors cannot be invoked without 'new'".into(),
            name => format!("Class constructor {name} cannot be invoked without 'new'"),
        }
    }

    fn function_name(&self, program: &Program, callee: Val) -> String {
        let func = match self.heap.constructor(callee).unwrap_or(callee).unpack() {
            V::Closure(index) => self.heap.closure(index).map(|rec| rec.func),
            V::Fn(func) => Some(func),
            _ => None,
        };
        let meta = func.and_then(|func| self.heap.fn_meta(program.pool(), func));
        meta.map(|meta| String::from_utf16_lossy(meta.name.units(program.pool().units))).unwrap_or_default()
    }

    /// A property key as it appears in `Cannot assign to read only property '…'`.
    fn property_name(&self, program: &Program, value: Val) -> String {
        match value.unpack() {
            V::Str(s) => units(program.pool(), &self.heap, s).lossy(),
            V::Num(n) => {
                let mut text = Vec::new();
                number_units(n, &mut text);
                String::from_utf16_lossy(&text)
            }
            V::BigInt(_) => self.heap.bigint_units(value, 10).map(|digits| String::from_utf16_lossy(&digits)).unwrap_or_default(),
            _ => self.describe(program, value),
        }
    }

    /// A function in an error message: `function f`.
    fn function_shown(&self, program: &Program, value: Val, kind: &str) -> String {
        format!("{kind} {}", self.function_name(program, value)).trim_end().into()
    }

    /// `X` in `Super constructor X of Q is not a constructor`: `#<Object>`, `null` for
    /// `null` and for an anonymous function.
    fn super_constructor_text(&self, program: &Program, value: Val) -> String {
        match value.unpack() {
            V::Null | V::Undefined => "null".into(),
            V::Fn(_) | V::Closure(_) => {
                let name = self.function_name(program, value);
                if name.is_empty() { "null".into() } else { name }
            }
            V::Object(_) if self.heap.constructor(value).is_some() => {
                let name = self.function_name(program, value);
                if name.is_empty() { "null".into() } else { name }
            }
            V::Object(_) | V::Array(_) => self.object_text(program, value),
            _ => self.describe(program, value),
        }
    }

    /// `Q` in that message.
    fn super_class_name(&self, program: &Program) -> String {
        let Some(frame) = program.frame(self.fault_pc) else { return "anonymous class".into() };
        // V8 names the function that ran `super`: the constructor, or an arrow in it.
        match frame.function.strip_prefix("new ").unwrap_or(&frame.function) {
            "<anonymous>" => "anonymous class".into(),
            name => name.to_string(),
        }
    }

    /// `value` in an error message: `undefined`, `5`, `"text"`, `#<Point>`.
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
                let text = units(program.pool(), &self.heap, s).lossy();
                let short: String = text.chars().take(24).collect();
                let more = if short.len() < text.len() { "..." } else { "" };
                format!("{short:?}{more}")
            }
            V::Fn(_) | V::Closure(_) => self.function_shown(program, value, "function"),
            V::Object(_) if self.heap.constructor(value).is_some() => self.function_shown(program, value, "class"),
            V::Object(_) | V::Cell(_) => self.object_text(program, value),
            V::Array(_) => "[object Array]".into(),
            V::Symbol(_) => match self.heap.symbol_description(value).unpack() {
                V::Str(text) => format!("Symbol({})", units(program.pool(), &self.heap, text).lossy()),
                _ => "Symbol()".into(),
            },
            V::BigInt(_) => "a BigInt".into(),
        }
    }

    /// A resumed task owns its bottom frame. Foreign calls above it start
    /// another stack, whose root is the callee saved at the program boundary.
    #[inline(always)]
    fn stack_root(&self) -> u64 {
        let tasks = &self.heap.tasks;
        match tasks.running.get(self.task_floor..).and_then(|active| active.last()) {
            Some(&index) => tasks.items[index as usize].closure,
            None => self.saved_call_stacks.last().map_or(0, |stack| stack.callee),
        }
    }

    pub(crate) fn capture_frames(&mut self, program: &Program, pc: Option<usize>, constructor: Val) -> Result<Val, RunError> {
        let Some(limit) = self.heap.stack_limit(program.pool()) else {
            return Ok(Val::UNDEFINED);
        };
        let function = self.heap.constructor(constructor).unwrap_or(constructor);
        let skip = match function.unpack() {
            V::Closure(index) => self.heap.closure(index).map(|rec| (rec.func, rec.identity)),
            V::Fn(func) => Some((func, 0)),
            _ => None,
        };
        let entries = self.trace_entries(program, pc, limit, skip);
        self.heap
            .new_array(entries.into_iter().map(|(id, _)| Val::num(f64::from(id))))
    }

    /// The register stack active at generator nesting depth `task_depth`.
    fn regs_at_task(&self, task_depth: usize) -> &[Val] {
        if let Some(&index) = self.heap.tasks.running.get(task_depth) {
            &self.heap.tasks.items[index as usize].regs
        } else {
            &self.regs
        }
    }

    fn program_by_base<'a>(&self, current: &'a Program, base: u32) -> &'a Program {
        if current.func_base == base {
            return current;
        }
        self.resolve_foreign(current, base).map(|(prog, _)| prog).unwrap_or(current)
    }

    fn task_receiver_source<'a>(&self, current: &'a Program, task: &task::Task) -> ReceiverSource<'a> {
        match task.receiver {
            task::TaskReceiver::None => ReceiverSource::None,
            task::TaskReceiver::Direct { this, callee } => ReceiverSource::Direct { this, callee },
            task::TaskReceiver::Method { obj, site_idx, first_arg, has_arg, is_spread } => {
                let program = self.program_by_base(current, task.program_base);
                ReceiverSource::TaskMethod { program, obj, site_idx, first_arg, has_arg, is_spread }
            }
        }
    }

    /// Captures raw caller receiver info at a task's first suspension (no property lookups).
    fn capture_task_receiver(&self, program: &Program, caller: &Frame) -> task::TaskReceiver {
        let call_pc = caller_pc(caller, self.heap.tasks.running.len(), &self.awaiting) as usize;
        let caller_base = caller.base as usize;
        let Some(insn) = program.insn(call_pc) else {
            return task::TaskReceiver::None;
        };
        let ops = &program.operands;
        match insn {
            Insn::CallThis { args, .. } | Insn::CallSpread { args, .. } => {
                let at = args as usize;
                let (Some(&callee_slot), Some(&this_slot)) = (ops.get(at), ops.get(at + 1)) else {
                    return task::TaskReceiver::None;
                };
                let (Some(&callee), Some(&this)) = (
                    self.regs.get(caller_base + callee_slot as usize),
                    self.regs.get(caller_base + this_slot as usize),
                ) else {
                    return task::TaskReceiver::None;
                };
                task::TaskReceiver::Direct { this, callee }
            }
            Insn::CallValue { args, .. } => match ops.get(args as usize).and_then(|&slot| self.regs.get(caller_base + slot as usize)) {
                Some(&callee) => task::TaskReceiver::Direct { this: Val::UNDEFINED, callee },
                None => task::TaskReceiver::None,
            },
            Insn::EachNext { kind } => {
                let (Some(&callee), Some(&this)) = (
                    self.regs.get(caller_base + each_reg::CALLEE),
                    self.regs.get(caller_base + each_reg::THIS),
                ) else {
                    return task::TaskReceiver::None;
                };
                let this = each_receiver(kind, this);
                task::TaskReceiver::Direct { this, callee }
            }
            Insn::CallMethod { args, .. } => {
                let at = args as usize;
                let Some(&site_idx) = ops.get(at) else {
                    return task::TaskReceiver::None;
                };
                let Some(site) = self.sites.get(site_idx as usize).or_else(|| program.sites.get(site_idx as usize)) else {
                    return task::TaskReceiver::None;
                };
                let Some(&obj) = self.regs.get(caller_base + site.obj as usize) else {
                    return task::TaskReceiver::None;
                };
                let argc = ops.get(at + 1).copied().unwrap_or(0) as usize;
                let first_arg = if argc > 0 {
                    ops.get(at + 2)
                        .and_then(|&slot| self.regs.get(caller_base + slot as usize))
                        .copied()
                        .unwrap_or(Val::UNDEFINED)
                } else {
                    Val::UNDEFINED
                };
                task::TaskReceiver::Method { obj, site_idx, first_arg, has_arg: argc > 0, is_spread: false }
            }
            Insn::CallMethodSpread { args, .. } => {
                let at = args as usize;
                let Some(&site_idx) = ops.get(at) else {
                    return task::TaskReceiver::None;
                };
                let Some(site) = self.sites.get(site_idx as usize).or_else(|| program.sites.get(site_idx as usize)) else {
                    return task::TaskReceiver::None;
                };
                let Some(&obj) = self.regs.get(caller_base + site.obj as usize) else {
                    return task::TaskReceiver::None;
                };
                task::TaskReceiver::Method { obj, site_idx, first_arg: Val::UNDEFINED, has_arg: false, is_spread: true }
            }
            _ => task::TaskReceiver::None,
        }
    }

    /// Every call running, from `pc` outward: its program, pc, closure and receiver source.
    /// Through the calls that resumed a generator, and those between programs.
    pub(crate) fn call_sites<'a>(&'a self, program: &'a Program, pc: u32) -> impl Iterator<Item = TraceSite<'a>> + 'a {
        let tasks = &self.heap.tasks;
        let running = tasks.running.get(self.task_floor..).unwrap_or_default();
        let current_task = tasks.running.len();
        let awaiting = &self.awaiting[..];
        let saved_callee = self.saved_call_stacks.last().map_or(0, |stack| stack.callee);
        let saved_receiver = self.saved_call_stacks.last().map_or(ReceiverSource::None, |stack| {
            ReceiverSource::Direct { this: stack.this, callee: stack.callee_val }
        });
        let current_root_receiver = match running.last() {
            Some(&index) => self.task_receiver_source(program, &tasks.items[index as usize]),
            None => saved_receiver,
        };
        let resumers = (0..running.len()).rev().flat_map(move |at| {
            let task = &tasks.items[running[at] as usize];
            let task_depth = self.task_floor + at;
            let root = at.checked_sub(1).map_or(saved_callee, |below| tasks.items[running[below] as usize].closure);
            let root_receiver = at.checked_sub(1).map_or(saved_receiver, |below| {
                self.task_receiver_source(program, &tasks.items[running[below] as usize])
            });
            let resumer_pc = caller_pc(&task.resumer, task_depth, awaiting);
            let ends = at.checked_sub(1).map(|below| running[below]);
            stack_sites(program, &task.frames, resumer_pc, root, root_receiver, task_depth, awaiting, &task.regs, ends)
        });
        let outer = (0..self.saved_call_stacks.len()).rev().flat_map(move |idx| {
            let stack = &self.saved_call_stacks[idx];
            // SAFETY: call_foreign_values keeps the program alive until it pops this stack.
            let stack_prog = unsafe { &*stack.program };
            let regs = self.regs_at_task(stack.task);
            let prev_task = idx.checked_sub(1).map_or(0, |i| self.saved_call_stacks[i].task);
            let ends = if stack.task > prev_task { tasks.running.get(stack.task - 1).copied() } else { None };
            let root_receiver = if let Some(task_id) = ends {
                self.task_receiver_source(stack_prog, &tasks.items[task_id as usize])
            } else if let Some(prev) = idx.checked_sub(1).map(|i| &self.saved_call_stacks[i]) {
                ReceiverSource::Direct { this: prev.this, callee: prev.callee_val }
            } else {
                ReceiverSource::None
            };
            stack_sites(stack_prog, &stack.frames, stack.pc, stack.root, root_receiver, stack.task, &stack.awaiting, regs, ends)
        });
        stack_sites(program, &self.frames, pc, self.stack_root(), current_root_receiver, current_task, awaiting, &self.regs, running.last().copied())
            .chain(resumers)
            .chain(outer)
    }

    /// The file, as a path or URL, of the innermost frame that is in one.
    fn caller_file(&self, program: &Program) -> Option<String> {
        self.call_sites(program, self.fault_pc as u32)
            .filter_map(|site| site.program.frame(site.pc as usize))
            .map(|frame| frame.file)
            .find(|file| (file.starts_with('/') || file.starts_with("file:")) && !file.ends_with(">.js"))
    }

    /// Where the innermost code on the stack that traces show is, as one has it:
    /// `f (/a/b.js:1:2)`.
    fn caller_place(&self, program: &Program) -> Option<String> {
        let frame = self.call_sites(program, self.fault_pc as u32).find_map(|site| site.program.frame(site.pc as usize))?;
        // The function's own name: not that of its class.
        let name = frame.function_name.as_deref().map_or("<anonymous>", |name| name.rsplit('.').next().unwrap_or(name));
        // As in V8: what has no name is not `eval` here, and in eval code it is where that was
        // called, or what it calls itself.
        let name = if frame.is_eval && name == "eval" || name == "<module>" { "<anonymous>" } else { name };
        Some(match frame.is_eval {
            true => format!("{name} ({})", load::eval_origin(&frame.file).unwrap_or(&frame.file)),
            false => format!("{name} ({}:{}:{})", frame.file, frame.line, frame.column),
        })
    }

    /// The frames of the stack, for a program to be told of.
    fn stack_frames(&mut self, program: &Program, pc: Option<usize>, limit: usize) -> Vec<StackFrame> {
        let entries = self.trace_entries(program, pc, limit, None);
        entries
            .into_iter()
            .filter_map(|(id, len)| self.heap.frames.get(id).map(|(rec, _)| rec.to_frame(len)))
            .collect()
    }

    /// Whether `callee` is function `frame_func`, or a closure or class of it.
    fn callee_is(&self, callee: Val, frame_func: u32) -> bool {
        self.heap.ctor_func(callee).is_some_and(|func| self.late.home(func) == frame_func)
    }

    /// The receiver and the function of frame `frame_func`, when a call of `callee` with `this`
    /// entered it: `callee` itself, or what a bound function, a proxy, `call`, `apply` or
    /// `Reflect.apply` passes the call to. `args`: the first two arguments, `None` for one that
    /// is not known.
    fn passed_to(&self, mut callee: Val, mut this: Val, mut args: [Option<Val>; 2], frame_func: u32) -> Option<(Val, Val)> {
        for _ in 0..1_000 {
            if self.callee_is(callee, frame_func) {
                return Some((this, callee));
            }
            if let Some(parts) = self.heap.bound_parts(callee) {
                let &[target, receiver, _, _, ref first @ ..] = self.heap.elements(parts) else { return None };
                let mut all = first.iter().map(|&arg| Some(arg)).chain(args);
                args = [all.next().flatten(), all.next().flatten()];
                (callee, this) = (target, receiver);
                continue;
            }
            match self.heap.ctor_func(callee).and_then(|func| self.heap.direct(func)).map(|entry| entry.direct) {
                Some(Direct::Call) => (callee, this, args) = (this, args[0]?, [args[1], None]),
                Some(Direct::Uncurried) => (callee, this, args) = (self.heap.uncurried(callee)?, args[0]?, [args[1], None]),
                Some(Direct::Apply) => (callee, this, args) = (this, args[0]?, [None; 2]),
                Some(Direct::ReflectApply) => (callee, this, args) = (args[0]?, args[1]?, [None; 2]),
                _ => {
                    let (target, handler) = self.heap.proxy_record(callee)?;
                    match self.heap.apply_trap(handler).filter(|trap| !trap.is_nullish()) {
                        Some(trap) => (callee, this, args) = (trap, handler, [Some(target), Some(this)]),
                        None => callee = target,
                    }
                }
            }
        }
        None
    }

    /// Resolves `(this, callee)` for a `CallMethod` / `CallMethodSpread` site without running user code.
    #[allow(clippy::too_many_arguments)]
    fn resolve_method_receiver(
        &self,
        caller_prog: &Program,
        obj: Val,
        site_idx: u32,
        args: [Option<Val>; 2],
        frame_func: u32,
    ) -> Option<(Val, Val)> {
        let site = self.sites.get(site_idx as usize).or_else(|| caller_prog.sites.get(site_idx as usize))?;
        let method = self.heap.value_cached(obj, site.ic).or_else(|| self.heap.data_get_readonly(obj, site.atom));
        match method {
            Some(method) => self.passed_to(method, obj, args, frame_func),
            // A proxy's `call` or `apply`, which it takes from its target.
            None => self.heap.proxy_id(obj).and_then(|_| self.passed_to(obj, args[0]?, [args[1], None], frame_func)),
        }
    }

    /// Resolves `(this, callee)` from a `ReceiverSource` for a frame of `frame_func`.
    fn resolve_receiver(&self, source: ReceiverSource<'_>, frame_func: u32) -> Option<(Val, Val)> {
        match source {
            ReceiverSource::None => None,
            ReceiverSource::Direct { this, callee } => {
                self.passed_to(callee, this, [None; 2], frame_func)
            }
            ReceiverSource::TaskMethod { program, obj, site_idx, first_arg, has_arg, is_spread } => {
                let first = if has_arg { Some(first_arg) } else { Some(Val::UNDEFINED).filter(|_| !is_spread) };
                self.resolve_method_receiver(program, obj, site_idx, [first, None], frame_func)
            }
            ReceiverSource::Caller { program, caller, task, awaiting, regs } => {
                let call_pc = caller_pc(caller, task, awaiting) as usize;
                let caller_base = caller.base as usize;
                let insn = program.insn(call_pc)?.plain();
                let ops = &program.operands;
                if let Some(called) = self.converting(caller, task, awaiting, frame_func) {
                    return Some(called);
                }
                let slot = |at: usize| Some(*regs.get(caller_base + *ops.get(at)? as usize)?);
                // The first two arguments of a call whose operands have their count at `at`.
                let given = |at: usize| {
                    let count = ops.get(at).map_or(0, |&count| count as usize);
                    [0, 1].map(|i| if i < count { slot(at + 1 + i) } else { Some(Val::UNDEFINED) })
                };
                match insn {
                    Insn::CallThis { args, .. } => {
                        let at = args as usize;
                        self.passed_to(slot(at)?, slot(at + 1)?, given(at + 2), frame_func)
                    }
                    Insn::CallSpread { args, .. } | Insn::CallForward { args, .. } => self.passed_to(slot(args as usize)?, slot(args as usize + 1)?, [None; 2], frame_func),
                    // `f.call(this, ...)` as a function of its own, which enters `f` itself.
                    Insn::CallValue { args, .. } => {
                        let (callee, args) = (slot(args as usize)?, given(args as usize + 1));
                        if let Some(called) = self.passed_to(callee, Val::UNDEFINED, args, frame_func) {
                            return Some(called);
                        }
                        self.callee_is(args[0]?, frame_func).then_some((args[1]?, args[0]?))
                    }
                    Insn::EachNext { kind } => {
                        let callee = *regs.get(caller_base + each_reg::CALLEE)?;
                        let this = each_receiver(kind, *regs.get(caller_base + each_reg::THIS)?);
                        self.passed_to(callee, this, [None; 2], frame_func)
                    }
                    Insn::CallMethod { args, .. } | Insn::CallMethodSpread { args, .. } => {
                        let at = args as usize;
                        let site_idx = *ops.get(at)?;
                        let site = self.sites.get(site_idx as usize).or_else(|| program.sites.get(site_idx as usize))?;
                        let obj = *regs.get(caller_base + site.obj as usize)?;
                        let args = if matches!(insn, Insn::CallMethod { .. }) { given(at + 1) } else { [None; 2] };
                        self.resolve_method_receiver(program, obj, site_idx, args, frame_func)
                    }
                    // A getter or setter, which has no name as a method.
                    Insn::GetProp { site, .. } | Insn::SetProp { site, .. } => {
                        let site = self.sites.get(site as usize).or_else(|| program.sites.get(site as usize))?;
                        Some((*regs.get(caller_base + site.obj as usize)?, Val::UNINIT))
                    }
                    Insn::GetIndex { obj, .. } | Insn::SetIndex { obj, .. } => {
                        Some((*regs.get(caller_base + obj as usize)?, Val::UNINIT))
                    }
                    _ => None,
                }
            }
        }
    }

    /// The object that the instruction `caller` returns to is converting by the method
    /// `frame_func` of its own, or the handler whose trap that is, and the method.
    fn converting(&self, caller: &Frame, task: usize, awaiting: &[Awaiting], frame_func: u32) -> Option<(Val, Val)> {
        let Awaiting { method, this, .. } = *Self::conversion(caller, task, awaiting)?;
        self.callee_is(method, frame_func).then_some((this, method))
    }

    /// What the instruction that made the frame `caller` waits for, when it called a method
    /// itself.
    fn conversion<'a>(caller: &Frame, task: usize, awaiting: &'a [Awaiting]) -> Option<&'a Awaiting> {
        awaiting.iter().rev().find(|a| {
            a.task == task && a.base == caller.base as usize && a.pc == caller.ret_pc as usize && a.method != Val::UNDEFINED
        })
    }

    /// The frame of built-in `callee` when it is one, for a call of it that made none:
    /// `String(object)` in the middle of the object's `toString`, `Map()` without `new`.
    fn frameless_call(&self, program: &Program, callee: Val) -> Option<heap::FrameRecord> {
        let func = self.late.home(self.heap.ctor_func(callee)?);
        let (program, local) = match program.is_local_func(func) {
            Some(local) => (program, local),
            None => self.resolve_foreign(program, func).ok()?,
        };
        let entry = program.funcs.get(local as usize)?.get().entry;
        let (Shown::BuiltIn, Some(frame)) = program.traced(entry as usize).filter(|_| entry != FuncInfo::LATER)? else {
            return None;
        };
        Some(heap::FrameRecord {
            type_name: None,
            function_name: frame.function_name.map(Box::from),
            method_name: None,
            file: StackFrame::NO_FILE.into(),
            line: 0,
            column: 0,
            is_constructor: false,
            is_async: false,
            is_toplevel: true,
            is_eval: false,
        })
    }

    /// What V8 calls the generator that runs `task`: its function's `name`. `None` when the
    /// function has none, or it is no generator.
    fn generator_name(&self, program: &Program, task: &task::Task) -> Option<String> {
        let made_by = self.program_by_base(program, task.program_base);
        let pc = task.pc.saturating_sub(1) as usize;
        let func = made_by.func_at(pc)? + made_by.func_base;
        let pool = program.pool();
        // The code `GeneratorFunction` makes has no name for V8 (see `site_entry`).
        if !self.heap.fn_meta(pool, func)?.generator
            || made_by.frame(pc).is_some_and(|frame| frame.is_eval && frame.function_name.as_deref() == Some("eval"))
        {
            return None;
        }
        let function = self.resolve_receiver(self.task_receiver_source(program, task), func).map_or(Val::function(func), |(_, callee)| callee);
        self.heap.function_own_name_readonly(pool, function).filter(|name| !name.is_empty())
    }

    /// The frame of the `next` that runs `task`, when it is a generator's: the VM runs those
    /// itself. V8 names a generator after its function.
    fn generator_next(&self, program: &Program, task: &task::Task) -> Option<heap::FrameRecord> {
        if task.asynchronous || task.by_job {
            return None;
        }
        let name = self.generator_name(program, task);
        Some(heap::FrameRecord::method(name.as_deref().unwrap_or("Generator"), "next"))
    }

    /// Whether the call a receiver was read from is of a value the library was given or
    /// looked up, with a receiver of its choice: `iterator.next`, a callback.
    fn called_by_value(&self, receiver: ReceiverSource<'_>) -> bool {
        if matches!(Self::call_of(receiver), Some(Insn::CallThis { .. } | Insn::EachNext { .. })) {
            return true;
        }
        let ReceiverSource::Caller { caller, task, awaiting, .. } = receiver else { return false };
        Self::conversion(caller, task, awaiting).is_some()
    }

    /// Whether the site `idx` is `Array.prototype.toString`, called to convert the array.
    fn converts_array(&self, memo: &StackMemo, idx: u32, receiver: ReceiverSource<'_>) -> bool {
        self.called_by_value(receiver)
            && memo.entries[idx as usize]
                .func
                .and_then(|func| self.resolve_receiver(receiver, func))
                .is_some_and(|(_, callee)| self.heap.is_array_to_string(callee))
    }

    /// Whether it is of a function by its name.
    fn called_by_name(receiver: ReceiverSource<'_>) -> bool {
        matches!(Self::call_of(receiver), Some(Insn::Call { .. }))
    }

    /// The call instruction a receiver was read from.
    fn call_of(receiver: ReceiverSource<'_>) -> Option<Insn> {
        let ReceiverSource::Caller { program, caller, task, awaiting, .. } = receiver else { return None };
        Some(program.insn(caller_pc(caller, task, awaiting) as usize)?)
    }

    /// How many helpers the iterator loop called with `receiver` runs through, and which of
    /// them is at work: that many for the method itself, and -1 for the array's iterator.
    fn loop_stages(&self, receiver: ReceiverSource<'_>) -> (usize, i32) {
        let ReceiverSource::Caller { caller, regs, .. } = receiver else { return (0, 0) };
        let at = caller.top as usize;
        let stages = match regs.get(at + each_reg::ARRAY).map(|chain| chain.unpack()) {
            Some(V::Array(chain)) => (self.heap.array_len(chain) as usize).saturating_sub(1) / 2,
            _ => 0,
        };
        (stages, regs.get(at + each_reg::LEN).and_then(|val| val.as_int()).unwrap_or(0))
    }

    /// The function called at the site that `receiver` was read from, when the VM converts
    /// its argument without entering it (`String(object)`).
    fn converting_call<'a>(receiver: ReceiverSource<'a>) -> Option<(&'a Program, Val)> {
        let ReceiverSource::Caller { program, caller, task, awaiting, regs } = receiver else { return None };
        awaiting.iter().rev().find(|a| {
            a.task == task
                && a.base == caller.base as usize
                && a.pc == caller.ret_pc as usize
                && matches!(a.stage, AwaitingStage::Text { .. })
        })?;
        let Insn::CallValue { args, .. } = program.insn(caller.ret_pc as usize)? else { return None };
        let slot = *program.operands.get(args as usize)?;
        Some((program, *regs.get(caller.base as usize + slot as usize)?))
    }

    /// Whether global function `func` is the constructor of a class that extends another.
    fn is_derived(&self, current: &Program, func: u32) -> bool {
        let func = self.late.home(func);
        let found = match current.is_local_func(func) {
            Some(local) => Some((current, local)),
            None => self.resolve_foreign(current, func).ok(),
        };
        found.and_then(|(program, local)| program.funcs.get(local as usize)).is_some_and(|info| info.get().parent_cell().is_some())
    }

    /// Trace name of global function `func` (own name or inferred display, without `"new "`).
    fn trace_fn_name_by_func(&self, current: &Program, func: u32) -> Option<String> {
        if let Some(meta) = self.heap.fn_meta(current.pool(), func)
            && let name = meta.name.units(current.pool().units)
            && !name.is_empty()
        {
            let name = String::from_utf16_lossy(name);
            if name != "<anonymous>" && name != "<module>" {
                return Some(name);
            }
        }
        let func = self.late.home(func);
        let (prog, local) = if let Some(local) = current.is_local_func(func) {
            (current, local)
        } else {
            self.resolve_foreign(current, func).ok()?
        };
        let entry = prog.funcs.get(local as usize)?.get().entry as usize;
        if entry == FuncInfo::LATER as usize {
            return None;
        }
        let frame = prog.frame(entry)?;
        let label = frame.function_name.as_deref()?;
        if label.is_empty() || label == "<anonymous>" || label == "<module>" {
            None
        } else {
            Some(label.to_string())
        }
    }

    fn receiver_type_text(&self, program: &Program, key: heap::ReceiverTypeKey) -> String {
        let pool = program.pool();
        let tag = |tag: String| {
            // What `Iterator.prototype.map` and the like give: V8 has them made by `Iterator`.
            if tag == "Iterator Helper" { "Iterator".into() } else { tag }
        };
        match key {
            heap::ReceiverTypeKey::Proxy => "Proxy".into(),
            heap::ReceiverTypeKey::Arguments => "Arguments".into(),
            heap::ReceiverTypeKey::Array => "Array".into(),
            heap::ReceiverTypeKey::Object => "Object".into(),
            heap::ReceiverTypeKey::Function => "Function".into(),
            heap::ReceiverTypeKey::FnId(func) => {
                self.trace_fn_name_by_func(program, func).unwrap_or_else(|| "Function".into())
            }
            heap::ReceiverTypeKey::TagConst(id) => tag(String::from_utf16_lossy(pool.get(id))),
            heap::ReceiverTypeKey::TagShort(buf) => {
                units(pool, &self.heap, value::S::Short(value::Short::from_padded(buf))).lossy()
            }
            heap::ReceiverTypeKey::TagAtom(atom) => tag(String::from_utf16_lossy(self.heap.atoms.name(pool, atom))),
        }
    }

    /// The frame of the built-in class a call without `new` was refused by, at `fault_pc`:
    /// V8 throws inside it.
    fn refused_call(&self, program: &Program) -> Option<StackFrame> {
        let base = self.frame_base();
        let reg = |slot: u32| self.regs.get(base + slot as usize).copied();
        let op = |at: u32| program.operands.get(at as usize).copied();
        let callee = match program.insn(self.fault_pc)? {
            Insn::CallValue { args, .. } | Insn::CallThis { args, .. } | Insn::CallSpread { args, .. } => reg(op(args)?)?,
            Insn::CallMethod { args, .. } | Insn::CallMethodSpread { args, .. } => {
                let at = op(args)? as usize;
                let site = self.sites.get(at).or_else(|| program.sites.get(at))?;
                self.heap.value_cached(reg(site.obj.into())?, site.ic)?
            }
            _ => return None,
        };
        Some(self.frameless_call(program, callee)?.to_frame(0))
    }

    /// Moves `top`, the place of the call of a method whose name is `name` long, to that of the
    /// read, when that is what failed (`read`). How much the place covers says where it is:
    /// `method_position` in vela-front.
    fn unread_place(top: &mut StackFrame, name: u32, read: bool) {
        let (back, len) = match top.len {
            len if len == name + 1 => (1, len),
            2 if name > 2 => (name, name),
            3 if name > 3 => (name + 1, name + 1),
            _ => return,
        };
        if !read {
            top.len = top.len.min(name);
        } else if top.column > back {
            (top.column, top.len) = (top.column - back, len);
        }
    }

    /// The length of the name of the method that the failed instruction was to read and call.
    fn unread_method(&self, program: &Program) -> Option<u32> {
        let (Insn::CallMethod { args, .. } | Insn::CallMethodSpread { args, .. }) = program.insn(self.fault_pc)?.plain() else {
            return None;
        };
        let at = *program.operands.get(args as usize)? as usize;
        let site = self.sites.get(at).or_else(|| program.sites.get(at))?;
        u32::try_from(self.heap.atoms.name(program.pool(), site.atom).len()).ok()
    }

    /// Memoizes static per-site information independent of receiver.
    fn site_entry(
        &self,
        memo: &mut StackMemo,
        table: &mut heap::FrameTable,
        program: &Program,
        pc: usize,
        made: bool,
        is_async: bool,
    ) -> Traced {
        let key = (program.func_base, pc, made, is_async);
        if let Some(&cached) = memo.known.get(&key) {
            return cached;
        }
        if let Some(each) = program.each_at_pc(pc).filter(|each| each.is_iter()) {
            return Traced::Loop(each);
        }
        let (built_in, raw) = match program.traced(pc) {
            Some((Shown::Next, Some(raw))) => {
                let name = raw.function_name.as_deref().unwrap_or_default();
                let (of, name) = name.split_once('.').unwrap_or(("Iterator", name));
                let next = Traced::Next(table.intern(heap::FrameRecord::method(of, name)));
                memo.known.insert(key, next);
                return next;
            }
            Some((shown, Some(raw))) => (shown == Shown::BuiltIn, raw),
            Some((Shown::Native, None)) => {
                memo.known.insert(key, Traced::Native);
                return Traced::Native;
            }
            _ => {
                memo.known.insert(key, Traced::Helper);
                return Traced::Helper;
            }
        };
        let pool = program.pool();
        let local = program.func_at(pc);
        let global = local.map(|l| l + program.func_base);
        let own_name = global
            .and_then(|g| self.heap.fn_meta(pool, g))
            .map(|meta| meta.name.units(pool.units))
            .filter(|name| !name.is_empty())
            .map(String::from_utf16_lossy)
            // What `Function` makes is `anonymous` to programs, and `eval` in V8's frames.
            .filter(|name| name != "<anonymous>" && !(raw.is_eval && name == "anonymous" && raw.function_name.as_deref() == Some("eval")));
        let is_derived = local
            .and_then(|l| program.funcs.get(l as usize))
            .is_some_and(|info| info.get().parent_cell().is_some());
        let label = raw.function_name.as_deref().unwrap_or("");
        // A CommonJS module's own code, which Node shows as a method without a name.
        let (label, module) = match label {
            "Object.<anonymous>" => ("", true),
            label => (label, false),
        };
        let default_record = if module {
            heap::FrameRecord {
                type_name: Some("Object".into()),
                function_name: None,
                method_name: None,
                file: raw.file.as_str().into(),
                line: raw.line,
                column: raw.column,
                is_constructor: false,
                is_async,
                is_toplevel: false,
                is_eval: raw.is_eval,
            }
        } else if raw.type_name.is_some() {
            heap::FrameRecord {
                type_name: raw.type_name.as_deref().map(Box::from),
                function_name: raw.function_name.as_deref().map(Box::from),
                method_name: raw.method_name.as_deref().map(Box::from),
                file: raw.file.as_str().into(),
                line: raw.line,
                column: raw.column,
                is_constructor: raw.is_constructor,
                is_async,
                is_toplevel: raw.is_toplevel,
                is_eval: raw.is_eval,
            }
        } else if made || raw.is_constructor && !built_in || program.is_promise_pc(pc) {
            let name = label.strip_prefix("new ").unwrap_or(label);
            let function_name =
                (!name.is_empty() && name != "<anonymous>" && name != "<module>").then(|| Box::from(name));
            heap::FrameRecord {
                type_name: None,
                function_name,
                method_name: None,
                file: raw.file.as_str().into(),
                line: raw.line,
                column: raw.column,
                is_constructor: true,
                is_async,
                is_toplevel: is_derived || built_in,
                is_eval: raw.is_eval,
            }
        } else if let Some(own) = own_name.as_deref()
            && let Some(class_name) = label.strip_suffix(own).and_then(|s| s.strip_suffix('.'))
            && !class_name.is_empty()
        {
            heap::FrameRecord {
                type_name: Some(class_name.into()),
                function_name: Some(own.into()),
                method_name: None,
                file: raw.file.as_str().into(),
                line: raw.line,
                column: raw.column,
                is_constructor: false,
                is_async,
                is_toplevel: false,
                is_eval: raw.is_eval,
            }
        } else {
            // `<module>` is kept for diagnostics; it is no name to a trace.
            let function_name = (!label.is_empty() && label != "<anonymous>").then(|| Box::from(label));
            heap::FrameRecord {
                type_name: None,
                function_name,
                method_name: None,
                file: raw.file.as_str().into(),
                line: raw.line,
                column: raw.column,
                is_constructor: false,
                is_async,
                is_toplevel: true,
                is_eval: raw.is_eval,
            }
        };
        let mut bare = default_record.clone();
        let default_id = table.intern(default_record);
        let fn_name: Box<str> = match own_name {
            // Some of V8's own are called more than their `name`: `DataView.prototype.getInt8`.
            _ if built_in && label.contains(".prototype.") => Box::from(label),
            Some(name) if !module => name.into(),
            _ if label.is_empty() || label == "<anonymous>" || label == "<module>" => Box::from(""),
            _ => Box::from(label),
        };
        let fn_atoms = {
            let last = fn_name.rsplit('.').next().unwrap_or(&fn_name);
            let lookup = |s: &str| {
                if s.is_empty() {
                    None
                } else {
                    let u: Vec<u16> = s.encode_utf16().collect();
                    self.heap.lookup_atom(pool, &u)
                }
            };
            [lookup(&fn_name), (last != &*fn_name).then(|| lookup(last)).flatten()]
        };
        let bare_id = if module || bare.is_constructor || bare.is_toplevel || program.func_at(pc).is_none() {
            default_id
        } else {
            bare.type_name = None;
            bare.method_name = None;
            bare.is_toplevel = true;
            table.intern(bare)
        };
        let idx = memo.entries.len() as u32;
        memo.entries.push(SiteMemo {
            default_id,
            bare_id,
            func: global,
            built_in,
            fn_name,
            fn_atoms,
            file: raw.file.into(),
            line: raw.line,
            column: raw.column,
            len: raw.len,
            is_async,
            is_eval: raw.is_eval,
        });
        memo.known.insert(key, Traced::Site(idx));
        Traced::Site(idx)
    }

    /// Resolves the call site `site_idx` of `memo` to `(heap_frame_id, source_len)` with zero
    /// allocation on repeat hits.
    #[allow(clippy::too_many_arguments)]
    fn resolve_frame_id(
        &self,
        memo: &mut StackMemo,
        table: &mut heap::FrameTable,
        program: &Program,
        made: bool,
        site_idx: u32,
        receiver: ReceiverSource<'_>,
    ) -> (u32, u32) {
        let site = &memo.entries[site_idx as usize];
        let entry_len = site.len;
        let pool = program.pool();
        let found = site.func.and_then(|func| self.resolve_receiver(receiver, func));
        // What is called by its name, with no receiver, is the function itself.
        let callee = found.map(|(_, callee)| callee).or(site.func.map(Val::function));
        // Of the built-ins, only those with a symbol as their key have no name in their code.
        let given: Option<Box<str>> = callee.filter(|_| !site.built_in || site.fn_name.is_empty()).and_then(|callee| self.heap.given_name(pool, callee)).and_then(|name| match name.unpack() {
            V::Str(name) => Some(Box::from(units(pool, &self.heap, name).lossy())),
            _ => None,
        });
        let named = |id: u32, table: &mut heap::FrameTable| match (&given, table.get(id)) {
            (Some(name), Some((record, _))) => {
                let function_name = Some(name.clone()).filter(|name| !name.is_empty());
                let record = heap::FrameRecord { function_name, ..record.clone() };
                (table.intern(record), entry_len)
            }
            _ => (id, entry_len),
        };
        let Some((recv, callee)) = found.filter(|_| !made) else {
            return named(site.default_id, table);
        };
        if recv.is_nullish() || self.heap.is_global_object(recv) {
            return named(site.bare_id, table);
        }
        let method_atom = self.heap.find_method_atom(pool, recv, callee, site.fn_atoms);
        let generator = self.heap.tasks.items.get(self.heap.task_of(recv) as usize);
        // By the name its function has now, which another of the same code may not have.
        let generator = generator.and_then(|task| self.generator_name(program, task));
        let type_key = || {
            self.heap.receiver_type_key(
                pool,
                recv,
                |func| {
                    self.heap.fn_meta(pool, func).is_some_and(|meta| !meta.name.units(pool.units).is_empty())
                        || self.trace_fn_name_by_func(program, func).is_some()
                },
                |func| self.is_derived(program, func),
            )
        };
        let (type_name, method_key) = match generator.map_or_else(|| Err(type_key()), Ok) {
            Ok(name) => (name, None),
            Err(Ok(type_key)) => {
                let method_key = (site_idx, type_key, method_atom);
                if given.is_none() && let Some(&id) = memo.methods.get(&method_key) {
                    return (id, entry_len);
                }
                (self.receiver_type_text(program, type_key), Some(method_key).filter(|_| given.is_none()))
            }
            Err(Err(tag)) => match tag.unpack() {
                V::Str(tag) => (units(pool, &self.heap, tag).lossy(), None),
                _ => ("Object".into(), None),
            },
        };
        let entry = &memo.entries[site_idx as usize];
        let id = table.intern(heap::FrameRecord {
            type_name: Some(type_name.into()),
            function_name: Some(given.unwrap_or_else(|| entry.fn_name.clone())).filter(|name| !name.is_empty()),
            method_name: method_atom.map(|a| String::from_utf16_lossy(self.heap.atoms.name(pool, a)).into()),
            file: entry.file.clone(),
            line: entry.line,
            column: entry.column,
            is_constructor: false,
            is_async: entry.is_async,
            is_toplevel: false,
            is_eval: entry.is_eval,
        });
        if let Some(method_key) = method_key {
            memo.methods.insert(method_key, id);
        }
        (id, entry_len)
    }

    /// The entry of the built-in that the program's own code called.
    fn called_entry(&self, memo: &mut StackMemo, table: &mut heap::FrameTable, called: Called<'_>) -> (u32, u32) {
        match called {
            Called::Site { program, made, idx, receiver, .. } => {
                self.resolve_frame_id(memo, table, program, made, idx, receiver)
            }
            Called::Pull { frame, .. } => (frame, 0),
            Called::Next(_, record) | Called::Unentered(record) => (table.intern(record), 0),
        }
    }

    /// Captures up to `limit` frames as `(heap_frame_id, source_len)`, dropping frames
    /// through `skip` when requested, followed by async frames.
    fn trace_entries(
        &mut self,
        program: &Program,
        pc: Option<usize>,
        limit: usize,
        mut skip: Option<(u32, u64)>,
    ) -> Vec<(u32, u32)> {
        let skip_promise = skip.is_some_and(|(func, _)| {
            self.heap.direct(func).is_some_and(|entry| entry.direct == Direct::NewPromise)
        });
        let skip_first = usize::from(pc.is_none());
        let mut out = Vec::new();
        let mut memo = std::mem::take(&mut self.stack_memo);
        let mut table = std::mem::take(&mut self.heap.frames);
        let sites = self.call_sites(program, pc.unwrap_or_default() as u32);
        let mut sites = sites.skip(skip_first).peekable();
        // The last built-in passed since the program's own code: the one that code called,
        // when it is next. The others are how the library does it.
        let mut called: Option<Called<'_>> = None;
        while out.len() < limit {
            let Some(site) = sites.next() else {
                if let Some(called) = called.take() {
                    out.push(self.called_entry(&mut memo, &mut table, called));
                }
                break;
            };
            let made = sites.peek().is_some_and(|next| next.program.constructs(next.pc as usize));
            let frame_pc = site.pc as usize;
            if let Some((func, identity)) = skip {
                if skip_promise && site.program.is_promise_pc(frame_pc) {
                    skip = None;
                } else if identity != 0 {
                    if site.closure == identity {
                        skip = None;
                    }
                } else if let Some(local) = site.program.is_local_func(func) {
                    let i = local as usize;
                    if site.program.funcs[i].get().entry as usize <= frame_pc
                        && site.program.funcs.get(i + 1).is_none_or(|next| frame_pc < next.get().entry as usize)
                    {
                        skip = None;
                    }
                }
                continue;
            }
            match self.site_entry(&mut memo, &mut table, site.program, frame_pc, made, false) {
                Traced::Helper => {
                    if let Some(Called::Pull { half, .. }) = &mut called {
                        *half = false;
                    }
                }
                Traced::Native => called = None,
                Traced::Next(frame) => {
                    if let Some(called) = called.take_if(|called| called.is_own()) {
                        out.push(self.called_entry(&mut memo, &mut table, called));
                    }
                    called = Some(Called::Pull { frame, half: Self::called_by_name(site.receiver) });
                }
                Traced::Loop(each) => {
                    if let Some(called) = called.take_if(|called| called.is_own()) {
                        out.push(self.called_entry(&mut memo, &mut table, called));
                    }
                    let (stages, within) = self.loop_stages(site.receiver);
                    let array_next = (within < 0).then(|| heap::FrameRecord::method("Array Iterator", "next"));
                    let nexts = stages.saturating_sub(within.max(0) as usize);
                    let nexts = std::iter::repeat_n(heap::FrameRecord::method("Iterator", "next"), nexts);
                    for record in array_next.into_iter().chain(nexts) {
                        if out.len() < limit {
                            out.push((table.intern(record), 0));
                        }
                    }
                    let of = if stages == 0 { "Array Iterator" } else { "Iterator" };
                    let name = each.name();
                    let name = name.split_once('.').map_or(name, |(_, method)| method);
                    called = Some(Called::Unentered(heap::FrameRecord::method(of, name)));
                }
                // V8 turns an array into text itself, unless its `join` is the program's.
                Traced::Site(idx)
                    if matches!(&called, Some(Called::Site { own: true, .. })) && self.converts_array(&memo, idx, site.receiver) =>
                {
                    called = None;
                }
                Traced::Site(idx) if memo.entries[idx as usize].built_in => {
                    // A generator is run by its own `next`, or by what asks that for more,
                    // which has a frame beside it.
                    if let Some(Called::Next(task, record)) = called.take_if(|called| matches!(called, Called::Next(..)))
                        && memo.entries[idx as usize]
                            .func
                            .and_then(|func| self.resolve_receiver(site.receiver, func))
                            .is_none_or(|(this, _)| self.heap.task_of(this) != task)
                        && out.len() + 1 < limit
                    {
                        out.push((table.intern(record), 0));
                    }
                    if let Some(called) = called.take_if(|called| called.is_own() && out.len() + 1 < limit) {
                        out.push(self.called_entry(&mut memo, &mut table, called));
                    }
                    let own = !made && self.called_by_value(site.receiver);
                    called = Some(Called::Site { program: site.program, made, idx, receiver: site.receiver, own });
                }
                Traced::Site(idx) => {
                    if let Some(called) = called.take() {
                        out.push(self.called_entry(&mut memo, &mut table, called));
                    }
                    if out.len() < limit {
                        out.push(self.resolve_frame_id(&mut memo, &mut table, site.program, made, idx, site.receiver));
                    }
                }
            }
            // Calls the VM made for a built-in without entering it.
            if let Some(task) = site.ends {
                if let Some(record) = self.generator_next(site.program, &self.heap.tasks.items[task as usize]) {
                    called = Some(Called::Next(task, record));
                }
            } else if let Some((program, callee)) = Self::converting_call(site.receiver)
                && let Some(record) = self.frameless_call(program, callee)
            {
                called = Some(Called::Unentered(record));
            }
        }
        drop(sites);
        self.stack_memo = memo;
        self.heap.frames = table;
        if skip.is_none() && out.len() < limit {
            self.async_frames(program, limit, &mut out);
        }
        out
    }

    /// Appends the async part of a stack trace to `out` up to `limit` total entries.
    fn async_frames(&mut self, program: &Program, limit: usize, out: &mut Vec<(u32, u32)>) {
        let pool = program.pool();
        if self.heap.in_finally() {
            let id = self.heap.frames.intern(heap::FrameRecord {
                type_name: None,
                function_name: None,
                method_name: None,
                file: Box::from(""),
                line: 0,
                column: 0,
                is_constructor: false,
                is_async: false,
                is_toplevel: true,
                is_eval: false,
            });
            out.push((id, 0));
        }
        let Some(mut promise) = self.heap.async_trace_start(pool) else {
            return;
        };
        for _ in 0..10_000 {
            if out.len() >= limit {
                break;
            }
            let Some(step) = self.heap.async_trace_step(pool, promise) else {
                break;
            };
            promise = match step {
                heap::AsyncStep::Await { task, pc, next } => {
                    let mut memo = std::mem::take(&mut self.stack_memo);
                    let mut table = std::mem::take(&mut self.heap.frames);
                    if let Some(task_rec) = self.heap.tasks.items.get(task as usize) {
                        let task_prog = self.program_by_base(program, task_rec.program_base);
                        let receiver = self.task_receiver_source(program, task_rec);
                        let await_pc = (pc as usize).saturating_sub(1);
                        if let Traced::Site(site) = self.site_entry(&mut memo, &mut table, task_prog, await_pc, false, true) {
                            out.push(self.resolve_frame_id(&mut memo, &mut table, task_prog, false, site, receiver));
                        }
                    }
                    self.stack_memo = memo;
                    self.heap.frames = table;
                    match next {
                        Some(next) => next,
                        None => break,
                    }
                }
                heap::AsyncStep::Executing { next } | heap::AsyncStep::Forward { next } => next,
                heap::AsyncStep::Combination { which, index, next } => {
                    let name = ["all", "allSettled", "any"].get(which as usize).copied().unwrap_or("all");
                    let id = self.heap.frames.intern(heap::FrameRecord {
                        type_name: Some(Box::from("Promise")),
                        function_name: Some(Box::from(name)),
                        method_name: Some(Box::from(name)),
                        file: format!("index {index}").into(),
                        line: 0,
                        column: 0,
                        is_constructor: false,
                        is_async: true,
                        is_toplevel: false,
                        is_eval: false,
                    });
                    out.push((id, 0));
                    next
                }
            };
        }
    }

    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    fn run_from<H: Host, const COUNT: bool, const HANDBACK: bool, const ONE: bool>(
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
        // `arith!` with a constant right operand.
        macro_rules! arith_imm {
            ($dst:expr, $a:expr, $imm:expr, $op:tt, $arith:expr) => {{
                let (a, b) = (r!($a), Val::int(i32::from($imm)));
                r!($dst) = match a.as_num() {
                    Some(x) => Val::num(x $op f64::from($imm)),
                    None => {
                        objects!();
                        self.heap.operate(pool, $arith, a, b)?
                    }
                };
            }};
        }
        // An operator meeting an object operand: converts directly or calls `objectOperator`,
        // writing `dst` or entering the conversion call.
        macro_rules! objects {
            () => {
                let at = self.fault_pc;
                match self.step_operator(program, program.known(at), at, pc, base, top, &limits)? {
                    OpStep::None => {}
                    OpStep::Entered { base: b, top: t, pc: entry } => {
                        tick!();
                        (base, top, pc) = (b, t, entry);
                        continue;
                    }
                    OpStep::Done => continue,
                    OpStep::Branch(_) => unreachable!("fused branch handled directly"),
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

        // With `ONE`, whether that one is done.
        let mut done = false;
        loop {
            // Between instructions every value is in a register: a safe point.
            if self.heap.due() {
                self.collect_heap(pool, top, limits.heap_bytes)?;
            }
            if ONE && std::mem::replace(&mut done, true) {
                return Ok(Exit::Handback { pc, base, top });
            }
            #[cfg(feature = "threaded")]
            if HANDBACK
                && threaded::THREADED[code[pc].get().tag() as usize]
                // The loop's code left at its first instruction: that is done here.
                && !matches!(code[pc].get(), Insn::Loop { .. })
            {
                return Ok(Exit::Handback { pc, base, top });
            }

            // Taken each time: a call may have loaded code, and its operands with it.
            let ops = &program.operands[..];
            let insn = program.real(code[pc].get()).ok_or(RunError::Fault(Fault::JumpRange))?;
            // Jump offsets count from the instruction itself.
            let here = pc;
            self.fault_pc = here;
            pc += 1;
            count!(instructions);
            match insn {
                Insn::Loop { .. } => unreachable!("`Program::real` gives what it stands for"),
                // First run of a function read lazily: its code, then it.
                Insn::Undecoded {} => {
                    self.read_to_run(program, here)?;
                    pc = here;
                    // It has machine code, which is for the other interpreter to enter.
                    if HANDBACK && matches!(code[here].get(), Insn::Loop { .. }) {
                        return Ok(Exit::Handback { pc, base, top });
                    }
                }
                // What `array.map(f)` and its kin called has returned.
                Insn::EachNext { kind: u16::MAX } => (pc, base, top) = self.iter_catch(program, host, limits, base)?,
                Insn::EachNext { kind } if kind == u16::MAX - 1 => {
                    (pc, base, top) = self.group_catch(program, host, limits, base)?;
                }
                Insn::EachNext { kind } => {
                    tick!();
                    let each = Each::ALL[kind as usize % Each::ALL.len()];
                    let given = r!(each_reg::GIVEN);
                    let step = self.each_next(program, host, limits, each, base, Some(given));
                    // An iterator's or groupBy's loop is over, or threw: its own handler is not for that.
                    if each.guarded() && !matches!(step, Ok(EachStep::Call { .. })) {
                        self.handlers.pop();
                    }
                    match step? {
                        EachStep::Call { func, captures, argc } => {
                            (base, top, pc) = self.each_enter(program, &limits, each, base, func, captures, argc)?;
                        }
                        // Returns from the loop's frame, as `return` does.
                        EachStep::Done(value) => match self.frames.pop().or_else(|| self.leave_task()) {
                            None => return Ok(Exit::Return(value)),
                            Some(caller) => {
                                pc = caller.ret_pc as usize;
                                base = caller.base as usize;
                                top = caller.top as usize;
                                r!(caller.dst) = value;
                                self.restore_realm();
                            }
                        },
                    }
                }
                Insn::PromiseDone { caught } => match self.promise_done(base, caught) {
                    Some((ret_pc, new_base, new_top)) => (pc, base, top) = (ret_pc, new_base, new_top),
                    None => return Ok(Exit::Return(Val::UNDEFINED)),
                },
                Insn::Undef { dst } => r!(dst) = Val::UNDEFINED,
                Insn::Null { dst } => r!(dst) = Val::NULL,
                Insn::Bool { dst, value } => r!(dst) = Val::bool(value),
                Insn::Num { dst, value } => r!(dst) = Val::num(program.nums[value as usize]),
                Insn::Int { dst, value } | Insn::IntIndex { dst, value } => r!(dst) = Val::int(value),
                Insn::IntTest { dst, imm, .. } | Insn::IntJump { dst, imm, .. } => r!(dst) = Val::int(imm.into()),
                Insn::Str { dst, value } => {
                    r!(dst) = program.string_constant(value).ok_or(Fault::StringRange)?;
                }
                Insn::ShortStr { units, dst } => r!(dst) = Val::short(value::Short::from_padded(units)),
                Insn::Fn { dst, func } => r!(dst) = self.materialize(program, func)?,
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
                Insn::AddImm { typed, dst, a, imm } => {
                    if typed {
                        count!(typed_ops);
                    } else {
                        count!(generic_ops);
                    }
                    let (a, b) = (r!(a), Val::int(i32::from(imm)));
                    if !a.is_num() {
                        objects!();
                    }
                    r!(dst) = match a.unpack() {
                        V::Num(x) => Val::num(x + f64::from(imm)),
                        V::Str(_) | V::Object(_) | V::Array(_) => self.heap.concat(pool, a, b)?,
                        _ => self.heap.operate(pool, Arith::Add, a, b)?,
                    }
                }
                // The latch's `inc` alone: the `Jump` after it runs the loop's test.
                Insn::IncLoop { reg, .. } => {
                    count!(generic_ops);
                    let value = r!(reg);
                    if !value.is_num() {
                        objects!();
                    }
                    r!(reg) = match value.as_num() {
                        Some(n) => Val::num(n + 1.0),
                        None => self.heap.operate(pool, Arith::Inc, value, value)?,
                    };
                }
                // The latch's `add` alone: the `Jump` after it runs the loop's test.
                Insn::AddLoop { reg, step, .. } => {
                    // Typed when its loop is: the `Jump` after it goes to a number-only test.
                    // (`pc` is already past this instruction: at that `Jump`.)
                    let typed = match program.insn(pc) {
                        Some(Insn::Jump { target }) => {
                            matches!(program.insn(target as usize), Some(Insn::JumpIfNotLessNum { .. }))
                        }
                        _ => false,
                    };
                    if typed {
                        count!(typed_ops);
                    } else {
                        count!(generic_ops);
                    }
                    let (a, b) = (r!(reg), Val::int(i32::from(step)));
                    if !a.is_num() {
                        objects!();
                    }
                    r!(reg) = match a.unpack() {
                        V::Num(x) => Val::num(x + f64::from(step)),
                        V::Str(_) | V::Object(_) | V::Array(_) => self.heap.concat(pool, a, b)?,
                        _ => self.heap.operate(pool, Arith::Add, a, b)?,
                    }
                }
                Insn::UnitAt { point, dst, text, at } => {
                    count!(generic_ops);
                    r!(dst) = self.unit_at(program, r!(text), r!(at), point);
                }
                Insn::StrictEqImm { dst, a, imm } => {
                    count!(generic_ops);
                    r!(dst) = Val::bool(r!(a).as_num() == Some(f64::from(imm)));
                }
                Insn::SubImm { typed, dst, a, imm } => {
                    if typed {
                        count!(typed_ops);
                    } else {
                        count!(generic_ops);
                    }
                    arith_imm!(dst, a, imm, -, Arith::Sub)
                }
                Insn::MulImm { typed, dst, a, imm } => {
                    if typed {
                        count!(typed_ops);
                    } else {
                        count!(generic_ops);
                    }
                    arith_imm!(dst, a, imm, *, Arith::Mul)
                }
                Insn::RemImm { typed, dst, a, imm } => {
                    if typed {
                        count!(typed_ops);
                    } else {
                        count!(generic_ops);
                    }
                    let (a, b) = (r!(a), Val::int(i32::from(imm)));
                    r!(dst) = match a.as_num() {
                        Some(x) => Val::num(crate::value::js_rem(x, f64::from(imm))),
                        None => {
                            objects!();
                            self.heap.operate(pool, Arith::Rem, a, b)?
                        }
                    };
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
                    r!(dst) = Val::str(value::TYPE_NAME_IDS + immediate::type_of(&self.heap, r!(src)) as u32);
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
                    r!(dst) = Val::num(crate::value::js_rem(a, b));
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
                    r!(dst) = self.heap.bigint_ref_val(&program.bigints[value as usize]);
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
                        return Err(RunError::Fault(Fault::SetLocalUnset));
                    }
                    r!(slot) = r!(src);
                }
                Insn::SetLocal { slot, src } => {
                    if r!(slot) == Val::UNINIT {
                        return Err(RunError::Fault(Fault::SetLocalUnset));
                    }
                    r!(slot) = r!(src);
                }
                Insn::GetLocal { dst, slot } => {
                    let value = r!(slot);
                    if value == Val::UNINIT {
                        return Err(RunError::Fault(Fault::LocalUnset));
                    }
                    r!(dst) = value;
                }
                Insn::NewCell { slot } => r!(slot) = self.heap.new_cell(),
                Insn::InitCell { slot, src } | Insn::SetCell { slot, src } => {
                    let V::Cell(cell) = r!(slot).unpack() else {
                        return Err(RunError::Fault(Fault::LocalUndeclared));
                    };
                    let value = self.regs[base + src as usize];
                    let Some(entry) = self.heap.cell_mut(cell) else {
                        return Err(RunError::Fault(Fault::CellRange));
                    };
                    if matches!(insn, Insn::InitCell { .. }) != (*entry == Val::UNINIT) {
                        return Err(RunError::Fault(Fault::SetLocalUnset));
                    }
                    *entry = value;
                }
                Insn::InitGlobal { src, cell } | Insn::SetGlobal { src, cell } => {
                    let value = r!(src);
                    let Some(entry) = self.heap.cell_mut(cell) else {
                        return Err(RunError::Fault(Fault::GlobalRange));
                    };
                    if matches!(insn, Insn::InitGlobal { .. }) != (*entry == Val::UNINIT) {
                        return Err(RunError::Fault(Fault::SetGlobalUnset));
                    }
                    *entry = value;
                }
                Insn::GetGlobal { dst, cell } | Insn::GetGlobalIndex { dst, cell } | Insn::GetGlobalProp { dst, cell } => {
                    let value = match self.heap.cell_mut(cell) {
                        Some(value) if *value == Val::UNINIT => {
                            return Err(RunError::Fault(Fault::GlobalUnset));
                        }
                        Some(value) => *value,
                        None => return Err(RunError::Fault(Fault::GlobalRange)),
                    };
                    r!(dst) = value;
                }
                Insn::GetCell { dst, slot } | Insn::GetCellGet { dst, slot } | Insn::GetCellInc { dst, slot } => {
                    let V::Cell(cell) = r!(slot).unpack() else {
                        return Err(RunError::Fault(Fault::LocalUndeclared));
                    };
                    let Some(&mut value) = self.heap.cell_mut(cell) else {
                        return Err(RunError::Fault(Fault::CellRange));
                    };
                    if value == Val::UNINIT {
                        return Err(RunError::Fault(Fault::LocalUnset));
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
                            return Err(RunError::Fault(Fault::LocalUndeclared));
                        };
                        cells.push(cell);
                    }
                    let realm = self.realm_for_new(program, func);
                    let closure = self.closure_in(program, func, &cells, realm);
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
                        true,
                    )?;
                }
                Insn::GetFree { dst, args } | Insn::SetFree { dst, args } => {
                    // `[site, callee, len, slots...]`
                    let list = args as usize;
                    let site = self.sites[ops[list] as usize];
                    let realm = self.current_realm;
                    let done = if matches!(insn, Insn::GetFree { .. }) {
                        self.heap.free_ic(pool, realm, site.atom).and_then(|(_, ic)| self.heap.free_cached(realm, ic))
                    } else {
                        let value = r!(ops[list + 2 + ops[list + 2] as usize]);
                        self.heap.set_free(pool, realm, site.atom, value).map(|_| value)
                    };
                    if let Some(value) = done {
                        r!(dst) = value;
                        continue;
                    }
                    tick!();
                    count!(calls);
                    let (func, captures) = match r!(ops[list + 1]).unpack() {
                        V::Fn(func) => (func, None),
                        V::Closure(index) => {
                            let rec = self.heap.closure(index).ok_or(Fault::ClosureRange)?;
                            (rec.func, Some(rec))
                        }
                        _ => return Err(RunError::Fault(Fault::NotFunction)),
                    };
                    (base, top, pc) = self.enter(
                        program,
                        func,
                        r!(ops[list + 1]),
                        captures,
                        Val::UNDEFINED,
                        args + 2,
                        base,
                        top,
                        pc,
                        dst.into(),
                        &limits,
                        false,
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
                                return Err(RunError::Fault(Fault::NeedsNew));
                            }
                            Some(ClassCall::Construct) => {
                                (base, top, pc) = self.enter_new(program, value, args, base, top, pc, dst.into(), &limits)?;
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
                                .ok_or(Fault::ClosureRange)?;
                            (rec.func, Some(rec))
                        }
                        _ => return Err(RunError::Fault(Fault::NotFunction)),
                    };
                    // What only the VM does: the prelude's own is for what this leaves to it.
                    if let Some(entry) = self.heap.direct(func).filter(|entry| matches!(entry.direct, Direct::SortItems)) {
                        self.fault_pc = pc;
                        let argc = self.pass_args(program, args, base, top);
                        let done = self.call_direct(
                            program, host, limits, entry, value, captures, Val::UNDEFINED, argc, top,
                        )?;
                        if let Some(value) = done {
                            r!(dst) = value;
                            continue;
                        }
                    }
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
                        false,
                    )?;
                }
                Insn::HostCall { dst, args } => {
                    // `[import, len, slots...]`
                    let import = ops[args as usize];
                    count!(host_calls);
                    let argc = self.pass_args(program, args + 1, base, top);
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
                    r!(dst) = self.host_call(program, host, id, top, argc, limits)?;
                }
                Insn::NewObject { dst } => r!(dst) = self.heap.new_object(0)?,
                Insn::GetProp { dst, site: index } | Insn::GetPropGet { dst, site: index } | Insn::GetPropBranch { dst, site: index } => {
                    let site = self.sites[index as usize];
                    let target = r!(site.obj);
                    r!(dst) = match self.heap.value_cached(target, site.ic) {
                        Some(value) => value,
                        None => {
                            if !site.new_prototype {
                                match self.step_proxy(program, target, site.atom, ProxyOp::Get, here, base, top, &limits)? {
                                    ProxyStep::None => {}
                                    ProxyStep::Value(got) => {
                                        r!(dst) = got;
                                        continue;
                                    }
                                    ProxyStep::Entered { base: b, top: t, pc: entry } => {
                                        tick!();
                                        (base, top, pc) = (b, t, entry);
                                        continue;
                                    }
                                }
                            }
                            if let Some(ic) = self.heap.site_ic(pool, target, site.atom) {
                                self.cache(index as usize, ic);
                            }
                            self.heap.get_site(pool, target, site)?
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
                Insn::DefineProp { src, site: index } => {
                    let site = self.sites[index as usize];
                    let (target, value) = (r!(site.obj), r!(src));
                    if self.heap.set_cached(target, site.ic, value).is_none()
                        && let Some(ic) = self.heap.define_data(pool, target, site.atom, value)?
                    {
                        self.cache(index as usize, ic);
                    }
                }
                Insn::GetIndex { dst, obj, key } => {
                    let (target, key) = (r!(obj), r!(key));
                    let key = if target.is_nullish() { key } else { self.index_key(program.pool(), here, base, top, key)? };
                    r!(dst) = self.heap.get_index(pool, target, key)?;
                }
                Insn::SetIndex { obj, key, src } => {
                    let (target, key) = (r!(obj), r!(key));
                    let key = if target.is_nullish() { key } else { self.index_key(program.pool(), here, base, top, key)? };
                    self.heap.set_index(pool, target, key, r!(src))?;
                }
                Insn::PrivateGet { dst, obj, key } => r!(dst) = self.heap.private_get(pool, r!(obj), r!(key))?,
                Insn::PrivateSet { obj, key, src } => self.heap.private_set(pool, r!(obj), r!(key), r!(src))?,
                Insn::PrivateAdd { obj, key, src } => self.heap.private_add(pool, r!(obj), r!(key), r!(src), false)?,
                Insn::NewGenerator { dst, callee } => r!(dst) = self.heap.new_generator(pool, r!(callee))?,
                Insn::StepNext { .. } => {}
                Insn::StepResult { result } => {
                    if !r!(result).converts() {
                        return Err(RunError::Fault(Fault::StepNotObject));
                    }
                }
                Insn::LastResult { dst, src } => r!(dst) = self.heap.new_iterator_result(pool, r!(src), true)?,
                Insn::ForInStill { dst, args } => {
                    let at = args as usize;
                    let (target, name, deletions) = (r!(ops[at]), r!(ops[at + 1]), r!(ops[at + 2]));
                    let still = if self.heap.for_in_still_fast(target, deletions) {
                        true
                    } else {
                        let deletions = deletions.as_num().unwrap_or(0.0);
                        self.heap.for_in_still(pool, target, name, deletions)?
                    };
                    r!(dst) = Val::bool(still);
                }
                Insn::IteratorMethod { dst, src } => r!(dst) = self.heap.iterator_method(r!(src)),
                Insn::WalkNext { dst, store, at } => r!(dst) = self.heap.walk_next(r!(store), r!(at))?,
                Insn::WalkItem { dst, args } => {
                    let at = args as usize;
                    let (store, next) = (r!(ops[at]), r!(ops[at + 1]));
                    r!(dst) = match self.heap.walked_item(store, next, r!(ops[at + 2]))? {
                        Some(item) => item,
                        None => self.heap.walked_entry(store, next)?,
                    };
                }
                Insn::WithHas { dst, site } => {
                    let site = self.sites[site as usize];
                    r!(dst) = Val::bool(self.heap.with_has(pool, r!(site.obj), site.atom)?);
                }
                Insn::HasProp { dst, key, obj } => {
                    let (target, key) = (r!(obj), r!(key));
                    let key = if target.converts() { self.index_key(program.pool(), here, base, top, key)? } else { key };
                    r!(dst) = Val::bool(match self.heap.has_index(target, key) {
                        Some(found) => found,
                        None => {
                            let atom = self.heap.key(pool, key)?;
                            self.heap.has(pool, target, atom)?
                        }
                    });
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
                Insn::ArrayNext { dst, obj, key } => match self.heap.array_pass(r!(obj), r!(key)).or_else(|()| self.heap.string_pass(pool, r!(obj), r!(key))) {
                    Ok(Some((value, next))) => {
                        r!(key) = next;
                        r!(dst) = value;
                        pc += 2;
                    }
                    Ok(None) => {}
                    Err(()) => pc += 1,
                },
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
                    let builtin = if self.calls_by_name(index, target) {
                        self.heap.call_builtin(pool, target, site.atom, &self.native_args)?
                    } else {
                        None
                    };
                    if let Some(value) = builtin {
                        r!(dst) = value;
                    } else {
                        let callee = match self.heap.value_cached(target, site.ic) {
                            Some(value) => value,
                            None => self.method_callee(pool, index, target, here, base, top)?,
                        };
                        tick!();
                        count!(calls);
                        if self.heap.needs_new(callee) {
                            return Err(RunError::Fault(Fault::NeedsNew));
                        }
                        if self.heap.class_call(callee) == Some(ClassCall::Construct) {
                            (base, top, pc) = self.enter_new(program, callee, args, base, top, pc, dst.into(), &limits)?;
                            continue;
                        }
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
                                    .ok_or(Fault::ClosureRange)?;
                                (rec.func, Some(rec))
                            }
                            _ => return Err(RunError::Fault(Fault::NotFunction)),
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
                            false,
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
                    if self.heap.needs_new(callee) {
                        return Err(RunError::Fault(Fault::NeedsNew));
                    }
                    let armed = self.heap.take_construct_receiver(this);
                    // `super()`, not the `new` itself: that one's frame shows in traces.
                    let inner = armed && self.heap.constructing.is_some_and(|(_, class)| class != callee);
                    let callee = if inner { self.runs_for(program, callee) } else { callee };
                    if inner && !self.heap.constructible(pool, callee) {
                        return Err(RunError::Fault(Fault::NotConstructor));
                    }
                    if !armed && self.heap.class_call(callee) == Some(ClassCall::Construct) {
                        (base, top, pc) = self.enter_new(program, callee, args + 2, base, top, pc, dst.into(), &limits)?;
                        continue;
                    }
                    let callee = self.heap.constructor(callee).unwrap_or(callee);
                    let (func, captures) = match callee.unpack() {
                        V::Fn(func) => (func, None),
                        V::Closure(index) => {
                            let rec = self
                                .heap
                                .closure(index)
                                .ok_or(Fault::ClosureRange)?;
                            (rec.func, Some(rec))
                        }
                        _ => return Err(RunError::Fault(Fault::NotFunction)),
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
                        false,
                    )?;
                }
                Insn::This { dst, .. } => r!(dst) = self.this_arg,
                Insn::Callee { dst } => r!(dst) = self.callee,
                Insn::ResumeMode { dst } => r!(dst) = self.resume_mode,
                Insn::Suspend { dst, src } => {
                    let value = r!(src);
                    let Some(next) = self.suspend(program, value, dst, pc, base, top)? else {
                        return Ok(Exit::Return(value));
                    };
                    (pc, base, top) = next;
                }
                Insn::Yield { dst, src } => {
                    let value = r!(src);
                    match self.yield_step(program, value, dst, pc, base, top)? {
                        YieldStep::Drained => {}
                        YieldStep::Suspended(next_pc, next_base, next_top) => {
                            (pc, base, top) = (next_pc, next_base, next_top);
                        }
                        YieldStep::Return(result) => return Ok(Exit::Return(result)),
                    }
                }
                Insn::Resume { dst, args } => {
                    (pc, base, top) = self.resume_step(program, args, dst, pc, base, top, &limits)?;
                }
                Insn::AsyncStep { dst, args } => match self.async_step(program, args, base)? {
                    Some(value) => r!(dst) = value,
                    None => (base, top, pc) = self.enter_async_step(program, args, dst, pc, base, top, &limits)?,
                },
                Insn::Native { dst, args } | Insn::ArrayIs { dst, args } => {
                    // `[native, len, slots...]`
                    let at = args as usize;
                    let len = ops[at + 1] as usize;
                    self.native_args.clear();
                    for &slot in &ops[at + 2..at + 2 + len] {
                        self.native_args.push(self.regs[base + slot as usize]);
                    }
                    let args = std::mem::take(&mut self.native_args);
                    let value = loop {
                        match native::call(self, program, ops[at], &args) {
                            Err(RunError::Fault(Fault::StillWaits)) if host.interrupted() => {
                                self.heap.stop_waiting();
                                break Err(RunError::Interrupted);
                            }
                            // Who asked for one instruction has the host do that, and asks again.
                            Err(RunError::Fault(Fault::StillWaits)) if !(ONE && host.asked()) => {}
                            value => break value,
                        }
                    };
                    self.native_args = args;
                    r!(dst) = value?;
                }
                Insn::Stack { dst } => {
                    let text = stack_text("", &self.stack_frames(program, Some(here), TRACE_FRAMES));
                    let units: Vec<u16> = text.encode_utf16().collect();
                    r!(dst) = self.heap.alloc_str(&units)?;
                }
                Insn::Intrinsics { dst, args } => {
                    // `[len, slots...]`
                    let at = args as usize;
                    let len = (ops[at] as usize).min(self.heap.intrinsics.len());
                    for i in 0..len {
                        self.heap.set_intrinsic(pool, i, r!(ops[at + 1 + i]))?;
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
                    let target = r!(array);
                    self.extend_array(pool, target, r!(src))?;
                    r!(dst) = target;
                }
                Insn::CallForward { dst, args } => {
                    tick!();
                    count!(calls);
                    match self.call_forward(program, limits, args, dst, base, top, pc)? {
                        Made::Value(value) => r!(dst) = value,
                        Made::Entered { pc: entry, base: entered, top: end } => (pc, base, top) = (entry, entered, end),
                    }
                }
                Insn::CallSpread { dst, args } => {
                    tick!();
                    count!(calls);
                    match self.call_spread(program, host, limits, args, dst, base, top, pc)? {
                        Made::Value(value) => r!(dst) = value,
                        Made::Entered { pc: entry, base: entered, top: end } => (pc, base, top) = (entry, entered, end),
                    }
                }
                Insn::CallMethodSpread { dst, args } => {
                    tick!();
                    count!(calls);
                    match self.call_method_spread(program, host, limits, args, dst, base, top, here, pc)? {
                        Made::Value(value) => r!(dst) = value,
                        Made::Entered { pc: entry, base: entered, top: end } => (pc, base, top) = (entry, entered, end),
                    }
                }
                Insn::NewObjectProto { dst, proto, callee, .. } => {
                    if callee != load::NO_CALLEE && !self.heap.constructible(pool, r!(callee)) {
                        return Err(RunError::Fault(Fault::NotConstructor));
                    }
                    let prototype = if callee != load::NO_CALLEE { self.heap.instance_proto(r!(proto)) } else { self.heap.literal_proto(r!(proto)) };
                    let prototype = self.heap.prototype_object(pool, prototype)?;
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
                        _ => match self.awaited(here, base, top) {
                            Some(result) => result.truthy(),
                            None => match self.step_operator(program, insn, here, here, base, top, &limits)? {
                                OpStep::None => less!(a, b),
                                OpStep::Entered { base: b, top: t, pc: entry } => {
                                    tick!();
                                    (base, top, pc) = (b, t, entry);
                                    continue;
                                }
                                OpStep::Branch(less) => less,
                                OpStep::Done => unreachable!("fused branch has no dst"),
                            },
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
                        _ => match self.awaited(here, base, top) {
                            Some(result) => result.truthy(),
                            None => match self.step_operator(program, insn, here, here, base, top, &limits)? {
                                OpStep::None => less!(b, a),
                                OpStep::Entered { base: b, top: t, pc: entry } => {
                                    tick!();
                                    (base, top, pc) = (b, t, entry);
                                    continue;
                                }
                                OpStep::Branch(greater) => greater,
                                OpStep::Done => unreachable!("fused branch has no dst"),
                            },
                        },
                    };
                    if !greater {
                        jump!(target(here, offset.into()));
                    }
                }
                Insn::JumpIfNotStrictEq { a, b, target: offset } => {
                    count!(generic_ops);
                    if !strict_eq(pool, &self.heap, r!(a), r!(b)) {
                        jump!(target(here, offset.into()));
                    }
                }
                Insn::JumpIfStrictEq { a, b, target: offset } => {
                    count!(generic_ops);
                    if strict_eq(pool, &self.heap, r!(a), r!(b)) {
                        jump!(target(here, offset.into()));
                    }
                }
                Insn::JumpIfNotIs { value, test, target: offset } => {
                    count!(generic_ops);
                    if !immediate::is(&self.heap, test, r!(value)) {
                        jump!(target(here, offset.into()));
                    }
                }
                Insn::JumpIfIs { value, test, target: offset } => {
                    count!(generic_ops);
                    if immediate::is(&self.heap, test, r!(value)) {
                        jump!(target(here, offset.into()));
                    }
                }
                Insn::JumpIfOrder { test, a, imm, target: offset } => {
                    count!(typed_ops);
                    let V::Num(a) = r!(a).unpack() else { return Err(type_violation()) };
                    if load::order::jumps(test, a, load::order::constant(test, imm).into()) {
                        jump!(target(here, offset.into()));
                    }
                }
                Insn::Switch { src, table } => {
                    count!(generic_ops);
                    jump!(target(here, switch::find(program, &self.heap, table, r!(src))));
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
                Insn::TryEnter { passes, slot, target } => self.handlers.push(Catch {
                    frames: self.frames.len() as u32,
                    base: base as u32,
                    top: top as u32,
                    pc: target,
                    slot,
                    passes,
                }),
                Insn::ArmSuper {} => self.heap.construct_call = true,
                Insn::TryExit { count } => {
                    let keep = self.handlers.len().saturating_sub(usize::from(count));
                    self.handlers.truncate(keep);
                }
                Insn::Throw { src } => {
                    let value = r!(src);
                    (pc, base, top) = self.throw_value(program, value, limits)?;
                }
                Insn::Return { .. } | Insn::ReturnIs { .. } => {
                    let value = match insn {
                        Insn::ReturnIs { value } => value.val(),
                        Insn::Return { src } => r!(src),
                        _ => unreachable!("matched above"),
                    };
                    // At the bottom of a generator's stack: back to the one that resumed it.
                    match self.frames.pop() {
                        None => match self.return_from_task(program.func_base, value) {
                            None => return Ok(Exit::Return(value)),
                            Some(next) => (pc, base, top) = next?,
                        },
                        Some(frame) => {
                            pc = frame.ret_pc as usize;
                            base = frame.base as usize;
                            top = frame.top as usize;
                            r!(frame.dst) = value;
                            self.restore_realm();
                        }
                    }
                }
            }
        }
    }
}

/// The lines of an error's `stack` before its frames, which Node prints for an uncaught
/// error: `Error [ERR_X]: message` where `summary` is `Error: message`. `None` when the
/// stack does not carry the summary's message, as a replaced `stack` may not.
fn stack_header(stack: &str, summary: &str) -> Option<String> {
    let end = stack.find("\n    at ").unwrap_or(stack.len());
    let header = stack[..end].trim_end();
    let message = summary.split_once(": ").map_or(summary, |(_, message)| message);
    (header != summary && !message.is_empty() && header.ends_with(message)).then(|| header.to_string())
}

#[cfg(all(feature = "pairs", feature = "threaded"))]
impl Program {
    /// What ran in it, for the `pairs` feature.
    pub fn ran(&self) -> String {
        pairs::functions(self)
    }
}
