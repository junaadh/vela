//! Versioned, register-based IR for Vela.
//!
//! Registers are local to a basic block. Values cross block boundaries only as
//! block arguments, so the verifier needs no global dominance analysis.

pub mod ffi;
pub mod json;
mod packed;
pub mod reach;

pub use packed::{HostText, Packed};

use rustc_hash::FxHashMap as HashMap;
use std::fmt;
use std::sync::Arc;

/// V8's `--allow-natives-syntax`: whether code read from now on may have `%Name(…)` calls. One flag
/// for the process, as V8's.
pub static NATIVES_SYNTAX: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// V8's `--random-seed`, what `Math.random` starts from: 0 for something else each time.
pub static RANDOM_SEED: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// A function's source text, as `Function.prototype.toString` gives it: a range of its
/// file's text, which every function of the file shares.
#[derive(Clone)]
pub struct SourceText {
    pub text: FileText,
    /// Byte offsets into `text`.
    pub start: u32,
    pub end: u32,
}

/// A file's text, which its functions' [SourceText]s share.
#[derive(Clone)]
pub enum FileText {
    Shared(Arc<str>),
    /// Bytes built into Vela (its library's sources), read as text only where asked: a
    /// program that never prints the library's functions never reads them.
    Built(&'static [u8]),
    /// The same, packed.
    Packed(&'static Packed),
}

impl FileText {
    /// The text in `range`; `None` when that is not text.
    pub fn get(&self, range: std::ops::Range<usize>) -> Option<&str> {
        match self {
            FileText::Shared(text) => text.get(range),
            FileText::Built(bytes) => std::str::from_utf8(bytes.get(range)?).ok(),
            FileText::Packed(text) => text.get(range),
        }
    }

    pub fn as_bytes(&self) -> &[u8] {
        match self {
            FileText::Shared(text) => text.as_bytes(),
            FileText::Built(bytes) => bytes,
            FileText::Packed(text) => text.as_bytes(),
        }
    }

    /// Whether the two are the same file's text, not only equal texts.
    pub fn same(&self, other: &FileText) -> bool {
        std::ptr::eq(self.as_bytes(), other.as_bytes())
    }
}

impl Default for FileText {
    fn default() -> Self {
        FileText::Built(b"")
    }
}

impl From<Arc<str>> for FileText {
    fn from(text: Arc<str>) -> Self {
        FileText::Shared(text)
    }
}

impl SourceText {
    pub fn get(&self) -> &str {
        self.text.get(self.start as usize..self.end as usize).unwrap_or_default()
    }

    /// Text of its own (the IR text form's `source "..."`).
    pub fn new(text: &str) -> Self {
        SourceText { text: FileText::Shared(Arc::from(text)), start: 0, end: text.len() as u32 }
    }
}

/// Written as its place only: what reads it back has the file's text.
impl serde::Serialize for SourceText {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        (self.start, self.end).serialize(to)
    }
}

impl<'de> serde::Deserialize<'de> for SourceText {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let (start, end) = serde::Deserialize::deserialize(from)?;
        Ok(SourceText { text: FileText::default(), start, end })
    }
}

/// Equal when the text is, wherever it sits in its file.
impl PartialEq for SourceText {
    fn eq(&self, other: &Self) -> bool {
        self.get() == other.get()
    }
}

impl fmt::Debug for SourceText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SourceText({}..{})", self.start, self.end)
    }
}

pub mod text;

pub const IR_VERSION: u16 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Reg(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BlockId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Type {
    /// Any JavaScript value, including values that contradict TS annotations.
    Value,
    Number,
    String,
    Boolean,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Evidence {
    Annotation,
    LocalInference,
    RuntimeCheck,
    HostConversion,
    Observation,
}

/// Advisory type information. It never changes the runtime contract by itself.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TypeSlot {
    pub block: BlockId,
    pub reg: Reg,
    pub proposed: Type,
    pub evidence: Evidence,
}

/// A function a program has when its entry's result is a promise (a module awaits at
/// its top level): the host reads the value it settles with, once the loop is done.
pub const ASYNC_ENTRY: &str = "@async_entry";

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Module {
    pub version: u16,
    pub functions: Vec<Function>,
}

impl Default for Module {
    fn default() -> Self {
        Self {
            version: IR_VERSION,
            functions: Vec::new(),
        }
    }
}

/// Where code came from: the 1-based line and column (in characters) where it starts,
/// and how many characters it covers on that line. All zero when unknown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Loc {
    pub line: u32,
    pub column: u32,
    pub len: u32,
}

impl Loc {
    pub fn is_known(self) -> bool {
        self.line != 0
    }
}

/// What stack traces show of a function.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Shown {
    /// Its place in its file. One without a file is a [Shown::Helper].
    #[default]
    Place,
    /// Its place in code that `eval` or `Function` made. The file is the name the code gives
    /// itself, or `eval at f (/a/b.js:1:2), <anonymous>`.
    Eval,
    /// A built-in that programs call (`JSON.parse`): its name and no place, when the
    /// library did not call it itself. A call of a value a program can give or replace
    /// (`iterator.next`) is not one of the library's own.
    BuiltIn,
    /// Nothing: code the library or the compiler calls on the way.
    Helper,
    /// Nothing, and nothing of the built-ins it calls: it stands in for code that Node
    /// has in C++.
    Native,
    /// The work of a built-in's `next`, which the library also calls in its place: a
    /// [Shown::BuiltIn] with the name of that `next`, unless the `next` itself called it.
    Next,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Function {
    pub name: String,
    /// The name stack traces show (`area`, `Point.norm`, `new Point`). Empty: `name`.
    pub display: String,
    /// The source file the function came from, for locations. Empty when unknown and for
    /// the library's (see `shown`).
    pub file: String,
    pub shown: Shown,
    pub locals: u32,
    pub captures: u32,
    /// How many of them, from the first, are variables that nothing writes once they have a value: for a
    /// `var`, which begins as `undefined`, one that is not. What they have then can be built into code.
    #[serde(default)]
    pub fixed: u32,
    /// The last parameter is a rest parameter: it receives the remaining arguments as an
    /// array.
    pub rest: bool,
    /// The rest parameter holds how many arguments there are in all, and no array is made: the
    /// function reads nothing of `arguments` but its length.
    pub counting: bool,
    /// The source name of each local slot, for error messages; empty for slots the
    /// program cannot name. May be shorter than `locals`.
    pub names: Vec<String>,
    /// The source name of each global the function reads, for error messages.
    pub global_names: Vec<(u32, String)>,
    /// The local that holds a derived constructor's `this`, unset until `super()` returns,
    /// in the constructor and its arrows. For error messages.
    pub derived_this: Option<u32>,
    /// The captured local that holds a derived constructor's parent (`%parent`), when this
    /// constructor captured it. `Object.setPrototypeOf` of the class writes that cell.
    pub parent_cell: Option<u32>,
    /// A derived class's default constructor with no fields: it only passes its arguments
    /// on. Its rest parameter then holds how many there are, for `Op::CallForward`.
    pub forwarding: bool,
    /// As JavaScript sees the function: its `name` property (`""` when anonymous)...
    pub js_name: String,
    /// ...its `length` (parameters before the first default or rest)...
    pub length: u32,
    /// ...and whether `new` can call it (an ordinary function: not an arrow or method).
    pub constructible: bool,
    /// A generator function: its `prototype` and `[[Prototype]]` are the generator ones.
    pub generator: bool,
    /// An async function: its `[[Prototype]]` is %AsyncFunction.prototype%.
    pub is_async: bool,
    /// Each evaluation makes a new function object, as for nested functions; a module's
    /// own functions are one value each.
    pub fresh: bool,
    /// User code: the function runs in the `vm` realm that created it. Prelude and
    /// Node library functions inherit the caller's realm instead.
    pub realm_bound: bool,
    /// A sloppy function: a missing receiver is the realm's global object.
    pub sloppy: bool,
    /// Its source text; `None` for built-in (prelude) and generated functions, which
    /// show as `function name() { [native code] }`.
    pub source: Option<SourceText>,
    /// None: a stub, which a [FunctionSource] has the code of.
    pub blocks: Vec<Block>,
    pub type_slots: Vec<TypeSlot>,
}

/// The functions and globals of a module added to a running program that modules added later
/// name as this one does.
#[derive(Clone, Debug, Default)]
pub struct Shares {
    pub functions: Vec<String>,
    pub globals: Vec<u32>,
}

/// Where a running program gets the code of functions left out of a module, each the first
/// time it is called.
pub trait FunctionSource {
    /// Function `name` whole, last, after the functions inside it, which may be stubs in
    /// turn. It is asked for once.
    fn compile(&mut self, name: &str) -> Result<Vec<Function>, String>;
}

impl fmt::Debug for dyn FunctionSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FunctionSource")
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Block {
    pub id: BlockId,
    pub params: Vec<(Reg, Type)>,
    pub instructions: Vec<Instruction>,
    pub terminator: Terminator,
    /// Where the terminator came from (a `throw`, say).
    pub loc: Loc,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Instruction {
    pub dst: Reg,
    pub op: Op,
    pub loc: Loc,
}

/// The operators of [`Op::JsNumeric`]: both operands become numbers, and the bitwise
/// ones then 32-bit integers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum NumericOp {
    /// `**`
    Pow,
    /// `&`
    BitAnd,
    /// `|`
    BitOr,
    /// `^`
    BitXor,
    /// `<<`
    Shl,
    /// `>>`
    Shr,
    /// `>>>`
    UShr,
}

/// What `-`, `*`, `/`, `%`, `**` and the bitwise operators give on values of these
/// types: a number when either is one (a BigInt with a number throws), otherwise a number
/// or a BigInt.
pub fn arithmetic(a: Type, b: Type) -> Type {
    if a == Type::Number || b == Type::Number { Type::Number } else { Type::Value }
}

/// The numeric conversions and steps that BigInts need their own instructions for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum UnaryOp {
    /// `+a`: ToNumber, which a BigInt refuses.
    ToNumber,
    /// ToNumeric: a number or a BigInt, what `a++` gives back.
    ToNumeric,
    /// `a + 1` for a numeric `a`, in its own type.
    Inc,
    /// `a - 1` for a numeric `a`.
    Dec,
}

impl UnaryOp {
    pub const ALL: [UnaryOp; 4] = [UnaryOp::ToNumber, UnaryOp::ToNumeric, UnaryOp::Inc, UnaryOp::Dec];

    /// The name in the text form.
    pub fn name(self) -> &'static str {
        match self {
            UnaryOp::ToNumber => "js_to_number",
            UnaryOp::ToNumeric => "js_to_numeric",
            UnaryOp::Inc => "js_inc",
            UnaryOp::Dec => "js_dec",
        }
    }
}

impl NumericOp {
    pub const ALL: [NumericOp; 7] = [
        NumericOp::Pow,
        NumericOp::BitAnd,
        NumericOp::BitOr,
        NumericOp::BitXor,
        NumericOp::Shl,
        NumericOp::Shr,
        NumericOp::UShr,
    ];

    /// The name in the text form.
    pub fn name(self) -> &'static str {
        match self {
            NumericOp::Pow => "js_pow",
            NumericOp::BitAnd => "js_bit_and",
            NumericOp::BitOr => "js_bit_or",
            NumericOp::BitXor => "js_bit_xor",
            NumericOp::Shl => "js_shl",
            NumericOp::Shr => "js_shr",
            NumericOp::UShr => "js_ushr",
        }
    }
}

/// The steps of an async function the VM takes itself. While promise hooks are on, or when
/// a step runs JavaScript (a `then` getter), the prelude's function does it instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AsyncOp {
    /// Makes the function's promise.
    Start,
    /// `[promise, value]`: has the function resumed once `value` settles.
    Await,
    /// `[promise, value]`: the body returned `value`.
    Resolve,
    /// `[promise, reason]`: the body threw.
    Reject,
}

impl AsyncOp {
    pub const ALL: [(AsyncOp, &str); 4] = [
        (AsyncOp::Start, "start"),
        (AsyncOp::Await, "await"),
        (AsyncOp::Resolve, "resolve"),
        (AsyncOp::Reject, "reject"),
    ];

    pub fn name(self) -> &'static str {
        AsyncOp::ALL[self as usize].1
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Op {
    ConstNumber(f64),
    /// A BigInt literal: its decimal digits, `-` first when negative.
    ConstBigInt(String),
    ConstString(Vec<u16>),
    Undefined,
    Null,
    ConstBoolean(bool),
    /// Box a specialized value for a general JavaScript operation or return.
    ToValue(Reg),
    /// Full ECMAScript addition; the VM must implement ToPrimitive and coercion.
    JsAdd(Reg, Reg),
    /// Raw numeric addition; operands must already have passed a guard.
    NumberAdd(Reg, Reg),
    NumberSub(Reg, Reg),
    NumberMul(Reg, Reg),
    NumberDiv(Reg, Reg),
    NumberLess(Reg, Reg),
    NumberNeg(Reg),
    StringAdd(Reg, Reg),
    JsSub(Reg, Reg),
    JsMul(Reg, Reg),
    JsDiv(Reg, Reg),
    JsLess(Reg, Reg),
    /// `a > b`: `b < a`, converting `a` first, as JavaScript does.
    JsGreater(Reg, Reg),
    Truthy(Reg),
    /// Whether the value is no object: a primitive, `undefined` or `null`.
    Primitive(Reg),
    /// Whether a template literal takes the value as it is: a primitive that is no symbol, so
    /// that converting it runs nothing and cannot throw.
    PlainPart(Reg),
    JsNeg(Reg),
    /// `a <= b`: false when either side converts to NaN, so not `!(b < a)`.
    JsLessEq(Reg, Reg),
    /// `a >= b`: `b <= a`, converting `a` first.
    JsGreaterEq(Reg, Reg),
    NumberLessEq(Reg, Reg),
    /// `a % b`: the remainder takes the sign of `a`.
    JsRem(Reg, Reg),
    NumberRem(Reg, Reg),
    /// `===`.
    StrictEq(Reg, Reg),
    /// `==`: `null` and `undefined` equal each other; numbers, strings and booleans
    /// compare after conversion to numbers.
    LooseEq(Reg, Reg),
    /// `!`: the negation of `truthy`.
    Not(Reg),
    /// `typeof`.
    TypeOf(Reg),
    /// `**` and the bitwise operators, on any values: the result is a number.
    JsNumeric(NumericOp, Reg, Reg),
    /// `~`.
    JsBitNot(Reg),
    /// A numeric conversion or step on any value (see [UnaryOp]).
    JsUnary(UnaryOp, Reg),
    /// Starts a `try` region: until the matching `TryExit`, a `throw` here or in any
    /// function called from here jumps to `handler`, whose one parameter (a `value`)
    /// receives the thrown value. Handlers nest, innermost first. True for a handler that
    /// throws the value on when it is done (`finally`): it was thrown where it was first.
    TryEnter(BlockId, bool),
    /// Ends the innermost `count` `try` regions.
    TryExit(u32),
    LocalDeclare(u32),
    LocalInit(u32, Reg),
    LocalSet(u32, Reg),
    LocalGet(u32),
    /// Module-level `let` and `const`, shared by every function: one numbering across
    /// the program. They start uninitialized at each top-level call, with the same TDZ
    /// checks as locals.
    GlobalInit(u32, Reg),
    GlobalSet(u32, Reg),
    GlobalGet(u32),
    /// Reads an initialized, uncaptured local that holds a value of the given concrete type.
    /// No TDZ or tag check: the front end proves the slot was written by `TypedSet`.
    TypedGet(u32, Type),
    /// Writes a concrete-typed register to an uncaptured local, without a TDZ check.
    TypedSet(u32, Reg),
    Closure {
        function: String,
        captures: Vec<u32>,
    },
    CallValue {
        callee: Reg,
        args: Vec<Reg>,
    },
    Call {
        function: String,
        args: Vec<Reg>,
    },
    HostCall {
        module: String,
        export: String,
        args: Vec<Reg>,
    },
    /// `{}`: a new object with no properties.
    NewObject,
    /// `object.name`. Fails on `undefined` and `null`.
    GetProp(Reg, Vec<u16>),
    /// Reads the global object's property `name`, a name nothing declares; calls
    /// `callee(args...)` where only that can tell: the property is not there, code runs in
    /// a `vm` context, or a classic script's `let` may have the name.
    FreeGet { name: Vec<u16>, callee: Reg, args: Vec<Reg> },
    /// Writes the last of `args` there, likewise.
    FreeSet { name: Vec<u16>, callee: Reg, args: Vec<Reg> },
    /// Prototype for the provisional receiver of `new`. A Proxy's construct
    /// trap may return its own object without ever reading `prototype`.
    NewPrototype(Reg),
    /// `object.name = value`. The result is `value`. Fails on primitives.
    SetProp(Reg, Vec<u16>, Reg),
    /// `object.name` defined as a writable, enumerable, configurable data property, as a
    /// literal's `{ name: value }` does: no setter on the prototypes sees it.
    DefineProp(Reg, Vec<u16>, Reg),
    /// `object[key]`: the key is converted to a property name.
    GetIndex(Reg, Reg),
    /// `object[key] = value`. The result is `value`.
    SetIndex(Reg, Reg, Reg),
    /// `key in object`. Fails unless `object` is an object.
    HasProp(Reg, Reg),
    /// Whether `object`, a `with`'s, is asked for `name`: it has it, and its
    /// `[Symbol.unscopables]` does not hide it.
    WithHas(Reg, Vec<u16>),
    /// `[a, b, ...]`: a new array of these elements.
    NewArray(Vec<Reg>),
    /// `object.name(args...)`. Arrays and strings have built-in methods; on anything else
    /// the property is read and called, without `this`.
    CallMethod {
        object: Reg,
        name: Vec<u16>,
        args: Vec<Reg>,
    },
    /// The current length of an array or string that `for...of` iterates. Fails on
    /// anything else (`not iterable`).
    IterLen(Reg),
    /// The receiver of the current call: the object of a method call, the new object of
    /// a constructor call, `undefined` for a plain call. Only meaningful as a function's
    /// first instruction.
    This,
    /// The function being called, as a value. Only meaningful as a function's first
    /// instruction, as `This`.
    Callee,
    /// Suspends the generator running this frame, handing `value` to whoever resumed it
    /// (on its first suspension, to its caller, the frame moving to a stack of its own).
    /// The result is the value the next resumption sends.
    Suspend(Reg),
    /// Plain `yield value` in a sync generator: drains into the active sink array if one
    /// is armed, else builds `{ value, done: false }` and suspends as `Suspend` does.
    Yield(Reg),
    /// How the frame was resumed, right after a `Suspend`: 0 `next`, 1 `throw`, 2
    /// `return`.
    ResumeMode,
    /// Resumes generator object `gen`'s frame, sending `value` with mode `mode`. The
    /// result is what it yields, or returns.
    Resume(Reg, Reg, Reg),
    /// A new object whose prototype is `proto` (an object, or `null`). Fails on anything
    /// else, which is how `new` rejects what is not a class.
    NewObjectProto(Reg),
    /// `new callee`'s object: as `NewObjectProto(proto)`, failing first when `callee` is a
    /// function `new` cannot call (an arrow, a method, a generator).
    NewInstance(Reg, Reg),
    /// A class: an object that `new` and `super()` call through `ctor`.
    MakeClass(Reg),
    /// Calls `callee` (a function, or a class's constructor) with `this` as its receiver.
    CallThis {
        callee: Reg,
        this: Reg,
        args: Vec<Reg>,
    },
    /// `new`'s result: `value` when it is an object, else `object`.
    ConstructResult(Reg, Reg),
    /// `value instanceof class`.
    InstanceOf(Reg, Reg),
    /// Copies `src`'s own properties onto `target` except the named ones: object spread
    /// `{...src}` and object rest `{a, ...rest}`. Arrays and strings give their indices;
    /// other values have none. The result is `target`.
    CopyProps {
        target: Reg,
        src: Reg,
        excluded: Vec<Vec<u16>>,
    },
    /// Appends `value` to the array. The result is the array.
    ArrayPush(Reg, Reg),
    /// Appends what `...iterable` spreads (an array's elements, a string's code units),
    /// failing on anything else. The result is the array.
    ArrayExtend(Reg, Reg),
    /// Calls `callee` (a function, or a class's constructor) with receiver `this`, `lead`
    /// arguments first, and the elements of array `args` after: `f(a, b, ...xs)`.
    CallSpread { callee: Reg, this: Reg, args: Reg, lead: Vec<Reg> },
    /// Before the call `super(...)` makes, its arguments read: the call initializes this
    /// object. Without it `Error`, callable without `new`, would make another.
    ArmSuper,
    /// `super(...args)` in a `forwarding` function: calls `callee` with the `given`
    /// arguments the function was called with, which wait where its frame ends.
    CallForward { callee: Reg, this: Reg, given: Reg },
    /// Registers what the VM itself uses, in order: the classes it instantiates for its
    /// own errors (`Error`, `TypeError`, `RangeError`, `ReferenceError`), the
    /// prototypes of arrays, strings and numbers, and the function `+` calls when an
    /// operand is an object. Run once, by the prelude.
    Intrinsics(Vec<Reg>),
    /// Built-in function `name` (a Rust one: `floor`, `keys`, ...) on `args`. Only
    /// the prelude emits it.
    Native { name: String, args: Vec<Reg> },
    /// A step of an async function (see [AsyncOp]) on `args`.
    AsyncStep { step: AsyncOp, args: Vec<Reg> },
    /// The JavaScript stack trace here, one `    at name (file:line:column)` line per
    /// frame, innermost first, without the prelude's frames. For `Error`'s `stack`.
    Stack,
    /// `object.name(...xs)`: like `CallMethod` (built-in methods first), with the
    /// elements of array `args` as arguments.
    CallMethodSpread {
        object: Reg,
        name: Vec<u16>,
        args: Reg,
    },
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Target {
    pub block: BlockId,
    pub args: Vec<Reg>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Terminator {
    Return(Reg),
    /// Throws to the innermost `try` region, unwinding calls; with none, the call fails.
    Throw(Reg),
    Jump(Target),
    Branch {
        condition: Reg,
        on_true: Target,
        on_false: Target,
    },
    /// On success, the leading arguments must match `values` in order.
    /// The checked arguments are refined to `ty`. Other arguments retain their types.
    Guard {
        ty: Type,
        values: Vec<Reg>,
        on_match: Target,
        on_other: Target,
    },
    /// To the first case that `value` is `===` to, or else to `default`.
    Switch {
        value: Reg,
        cases: Vec<(Case, Target)>,
        default: Target,
    },
}

/// What a [`Terminator::Switch`] compares with.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Case {
    Number(f64),
    String(Vec<u16>),
}

impl Terminator {
    /// Where it can go, in order.
    pub fn targets(&self) -> impl Iterator<Item = &Target> {
        let (cases, first, second): (&[_], _, _) = match self {
            Terminator::Return(_) | Terminator::Throw(_) => (&[], None, None),
            Terminator::Jump(target) => (&[], Some(target), None),
            Terminator::Branch { on_true, on_false, .. } => (&[], Some(on_true), Some(on_false)),
            Terminator::Guard { on_match, on_other, .. } => (&[], Some(on_match), Some(on_other)),
            Terminator::Switch { cases, default, .. } => (cases, Some(default), None),
        };
        cases.iter().map(|(_, target)| target).chain(first).chain(second)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifyError {
    pub function: String,
    pub block: Option<BlockId>,
    pub message: String,
}

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.block {
            Some(id) => write!(f, "{}: block {}: {}", self.function, id.0, self.message),
            None => write!(f, "{}: {}", self.function, self.message),
        }
    }
}

impl std::error::Error for VerifyError {}

pub fn verify(module: &Module) -> Result<(), Vec<VerifyError>> {
    verify_linked(module, |_| None)
}

/// [`verify`] for a module whose code may also call the functions of another module it is
/// lowered after. `linked` gives the capture count of one, by its name.
pub fn verify_linked(module: &Module, linked: impl Fn(&str) -> Option<u32>) -> Result<(), Vec<VerifyError>> {
    verify_first(module, module.functions.len(), linked)
}

/// [`verify_linked`], but only the code of the module's first `count` functions.
pub fn verify_first(module: &Module, count: usize, linked: impl Fn(&str) -> Option<u32>) -> Result<(), Vec<VerifyError>> {
    let mut errors = Vec::new();
    if module.version != IR_VERSION {
        errors.push(VerifyError {
            function: "<module>".into(),
            block: None,
            message: format!(
                "unsupported IR version {}; expected {IR_VERSION}",
                module.version
            ),
        });
    }
    let mut names: HashMap<&str, u32> = HashMap::with_capacity_and_hasher(module.functions.len(), Default::default());
    for function in &module.functions {
        if names
            .insert(function.name.as_str(), function.captures)
            .is_some()
            || linked(&function.name).is_some()
        {
            errors.push(error(function, None, "duplicate function name"));
        }
    }
    let captures = |name: &str| names.get(name).copied().or_else(|| linked(name));
    for function in &module.functions[..count] {
        verify_function(function, &captures, &mut errors);
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn error(function: &Function, block: Option<BlockId>, message: impl Into<String>) -> VerifyError {
    VerifyError {
        function: function.name.clone(),
        block,
        message: message.into(),
    }
}

fn verify_function(function: &Function, captures_of: &dyn Fn(&str) -> Option<u32>, errors: &mut Vec<VerifyError>) {
    if function.blocks.is_empty() {
        errors.push(error(function, None, "function has no entry block"));
        return;
    }
    if function.captures > function.locals {
        errors.push(error(function, None, "more captures than local slots"));
    }
    if function.blocks[0]
        .params
        .iter()
        .any(|(_, ty)| *ty != Type::Value)
    {
        errors.push(error(
            function,
            Some(function.blocks[0].id),
            "entry parameters must be JS values",
        ));
    }
    let captured: rustc_hash::FxHashSet<u32> = function
        .blocks
        .iter()
        .flat_map(|block| &block.instructions)
        .filter_map(|instruction| match &instruction.op {
            Op::Closure { captures, .. } => Some(captures.iter().copied()),
            _ => None,
        })
        .flatten()
        .chain(0..function.captures)
        .collect();
    let mut blocks = HashMap::default();
    for block in &function.blocks {
        if blocks.insert(block.id, block).is_some() {
            errors.push(error(function, Some(block.id), "duplicate block ID"));
        }
    }
    for block in &function.blocks {
        let at = Some(block.id);
        let mut regs = HashMap::default();
        for &(reg, ty) in &block.params {
            if regs.insert(reg, ty).is_some() {
                errors.push(error(
                    function,
                    at,
                    format!("register %{} defined twice", reg.0),
                ));
            }
        }
        for instruction in &block.instructions {
            let slots = match &instruction.op {
                Op::LocalDeclare(slot)
                | Op::LocalInit(slot, _)
                | Op::LocalSet(slot, _)
                | Op::LocalGet(slot)
                | Op::TypedGet(slot, _)
                | Op::TypedSet(slot, _) => std::slice::from_ref(slot),
                Op::Closure { captures, .. } => captures.as_slice(),
                _ => &[],
            };
            for slot in slots {
                if *slot >= function.locals {
                    errors.push(error(
                        function,
                        at,
                        format!("local slot {slot} does not exist"),
                    ));
                }
            }
            if matches!(&instruction.op, Op::LocalDeclare(slot) if *slot < function.captures) {
                errors.push(error(function, at, "cannot redeclare a capture slot"));
            }
            if let Op::TypedGet(slot, _) | Op::TypedSet(slot, _) = &instruction.op
                && captured.contains(slot)
            {
                errors.push(error(
                    function,
                    at,
                    format!("typed access to captured local slot {slot}"),
                ));
            }
            let ty_of = |reg: &Reg| regs.get(reg).copied().unwrap_or(Type::Value);
            let (operands, operand_type, result_type): (Vec<Reg>, Option<Type>, Type) =
                match &instruction.op {
                    Op::ConstNumber(_) => (vec![], None, Type::Number),
                    Op::TypedGet(_, ty) => {
                        if *ty == Type::Value {
                            errors.push(error(function, at, "typed_get requires a concrete type"));
                        }
                        (vec![], None, *ty)
                    }
                    Op::TypedSet(_, src) => {
                        let ty = ty_of(src);
                        if regs.contains_key(src) && ty == Type::Value {
                            errors.push(error(
                                function,
                                at,
                                format!(
                                    "typed_set requires a concrete operand; %{} is a value",
                                    src.0
                                ),
                            ));
                        }
                        (vec![*src], None, ty)
                    }
                    Op::NumberNeg(src) => (vec![*src], Some(Type::Number), Type::Number),
                    Op::ConstString(_) => (vec![], None, Type::String),
                    Op::ConstBoolean(_) => (vec![], None, Type::Boolean),
                    Op::Undefined | Op::Null => (vec![], None, Type::Value),
                    Op::ToValue(src) => (vec![*src], None, Type::Value),
                    Op::Truthy(src) | Op::Primitive(src) | Op::PlainPart(src) => (vec![*src], Some(Type::Value), Type::Boolean),
                    // A BigInt operand gives a BigInt.
                    Op::JsNeg(src) => (vec![*src], Some(Type::Value), Type::Value),
                    Op::JsUnary(op, src) => {
                        let ty = if *op == UnaryOp::ToNumber { Type::Number } else { Type::Value };
                        (vec![*src], Some(Type::Value), ty)
                    }
                    Op::ConstBigInt(_) => (vec![], None, Type::Value),
                    Op::Not(src) => (vec![*src], Some(Type::Value), Type::Boolean),
                    Op::TypeOf(src) => (vec![*src], Some(Type::Value), Type::String),
                    Op::JsBitNot(src) => (vec![*src], Some(Type::Value), arithmetic(ty_of(src), Type::Value)),
                    Op::TryEnter(handler, _) => {
                        let takes_one_value = blocks.get(handler).is_some_and(|block| {
                            matches!(block.params.as_slice(), [(_, Type::Value)])
                        });
                        if !takes_one_value {
                            errors.push(error(
                                function,
                                at,
                                format!(
                                    "try handler block {} must exist and take one value",
                                    handler.0
                                ),
                            ));
                        }
                        (vec![], None, Type::Value)
                    }
                    Op::TryExit(_) | Op::ArmSuper => (vec![], None, Type::Value),
                    Op::JsNumeric(_, a, b) => (vec![*a, *b], Some(Type::Value), arithmetic(ty_of(a), ty_of(b))),
                    Op::JsLessEq(a, b) | Op::JsGreaterEq(a, b) | Op::StrictEq(a, b) | Op::LooseEq(a, b) => {
                        (vec![*a, *b], Some(Type::Value), Type::Boolean)
                    }
                    Op::JsRem(a, b) => (vec![*a, *b], Some(Type::Value), arithmetic(ty_of(a), ty_of(b))),
                    Op::NumberLessEq(a, b) => (vec![*a, *b], Some(Type::Number), Type::Boolean),
                    Op::NumberRem(a, b) => (vec![*a, *b], Some(Type::Number), Type::Number),
                    Op::LocalDeclare(_) | Op::LocalGet(_) | Op::GlobalGet(_) => {
                        (vec![], None, Type::Value)
                    }
                    Op::LocalInit(_, src)
                    | Op::LocalSet(_, src)
                    | Op::GlobalInit(_, src)
                    | Op::GlobalSet(_, src) => {
                        (vec![*src], Some(Type::Value), Type::Value)
                    }
                    Op::Closure {
                        function: callee,
                        captures,
                    } => {
                        if captures_of(callee)
                            .map(|count| count as usize)
                            != Some(captures.len())
                        {
                            errors.push(error(
                                function,
                                at,
                                format!("invalid closure target or capture count for {callee}"),
                            ));
                        }
                        (vec![], None, Type::Value)
                    }
                    Op::CallValue { callee, args } | Op::FreeGet { callee, args, .. } | Op::FreeSet { callee, args, .. } => {
                        let mut operands = vec![*callee];
                        operands.extend(args);
                        (operands, Some(Type::Value), Type::Value)
                    }
                    // Addition with a string operand always produces a string.
                    Op::JsAdd(a, b) => {
                        let ty = if ty_of(a) == Type::String || ty_of(b) == Type::String {
                            Type::String
                        } else {
                            Type::Value
                        };
                        (vec![*a, *b], Some(Type::Value), ty)
                    }
                    Op::JsSub(a, b) | Op::JsMul(a, b) | Op::JsDiv(a, b) => {
                        (vec![*a, *b], Some(Type::Value), arithmetic(ty_of(a), ty_of(b)))
                    }
                    Op::JsLess(a, b) | Op::JsGreater(a, b) => (vec![*a, *b], Some(Type::Value), Type::Boolean),
                    Op::NumberAdd(a, b)
                    | Op::NumberSub(a, b)
                    | Op::NumberMul(a, b)
                    | Op::NumberDiv(a, b) => (vec![*a, *b], Some(Type::Number), Type::Number),
                    Op::NumberLess(a, b) => (vec![*a, *b], Some(Type::Number), Type::Boolean),
                    Op::StringAdd(a, b) => (vec![*a, *b], Some(Type::String), Type::String),
                    Op::Call {
                        function: callee,
                        args,
                    } => {
                        if captures_of(callee) != Some(0) {
                            errors.push(error(
                                function,
                                at,
                                format!(
                                    "unknown function or direct call to a closure body: {callee}"
                                ),
                            ));
                        }
                        (args.clone(), Some(Type::Value), Type::Value)
                    }
                    Op::HostCall { args, .. } => (args.clone(), Some(Type::Value), Type::Value),
                    Op::NewObject => (vec![], None, Type::Value),
                    Op::GetProp(object, _) | Op::NewPrototype(object) => (vec![*object], Some(Type::Value), Type::Value),
                    Op::SetProp(object, _, value) | Op::DefineProp(object, _, value) => {
                        (vec![*object, *value], Some(Type::Value), Type::Value)
                    }
                    Op::GetIndex(object, key) => (vec![*object, *key], Some(Type::Value), Type::Value),
                    Op::SetIndex(object, key, value) => {
                        (vec![*object, *key, *value], Some(Type::Value), Type::Value)
                    }
                    Op::HasProp(key, object) => (vec![*key, *object], Some(Type::Value), Type::Boolean),
                    Op::WithHas(object, _) => (vec![*object], Some(Type::Value), Type::Boolean),
                    Op::NewArray(items) => (items.clone(), Some(Type::Value), Type::Value),
                    Op::CallMethod { object, args, .. } => {
                        let mut operands = vec![*object];
                        operands.extend(args);
                        (operands, Some(Type::Value), Type::Value)
                    }
                    Op::IterLen(iterable) => (vec![*iterable], Some(Type::Value), Type::Number),
                    Op::This | Op::Callee | Op::ResumeMode => (vec![], None, Type::Value),
                    Op::Suspend(value) | Op::Yield(value) => (vec![*value], Some(Type::Value), Type::Value),
                    Op::Resume(generator, value, mode) => (vec![*generator, *value, *mode], Some(Type::Value), Type::Value),
                    Op::Stack => (vec![], None, Type::String),
                    Op::AsyncStep { args, .. } => (args.clone(), Some(Type::Value), Type::Value),
                    Op::Native { name, args } => {
                        let result = if name == "concat" { Type::String } else { Type::Value };
                        (args.clone(), Some(Type::Value), result)
                    }
                    Op::NewObjectProto(a) | Op::MakeClass(a) => {
                        (vec![*a], Some(Type::Value), Type::Value)
                    }
                    Op::NewInstance(a, b) => (vec![*a, *b], Some(Type::Value), Type::Value),
                    Op::CallThis { callee, this, args } => {
                        let mut operands = vec![*callee, *this];
                        operands.extend(args);
                        (operands, Some(Type::Value), Type::Value)
                    }
                    Op::ConstructResult(a, b) => (vec![*a, *b], Some(Type::Value), Type::Value),
                    Op::InstanceOf(a, b) => (vec![*a, *b], Some(Type::Value), Type::Boolean),
                    Op::CopyProps { target, src, .. } => {
                        (vec![*target, *src], Some(Type::Value), Type::Value)
                    }
                    Op::ArrayPush(a, b) | Op::ArrayExtend(a, b) => {
                        (vec![*a, *b], Some(Type::Value), Type::Value)
                    }
                    Op::CallSpread { callee, this, args, lead } => {
                        let mut operands = vec![*callee, *this, *args];
                        operands.extend(lead);
                        (operands, Some(Type::Value), Type::Value)
                    }
                    Op::CallForward { callee, this, given } => {
                        (vec![*callee, *this, *given], Some(Type::Value), Type::Value)
                    }
                    Op::Intrinsics(classes) => (classes.clone(), Some(Type::Value), Type::Value),
                    Op::CallMethodSpread { object, args, .. } => {
                        (vec![*object, *args], Some(Type::Value), Type::Value)
                    }
                };
            for operand in operands {
                check_reg(function, at, &regs, operand, operand_type, errors);
            }
            if regs.insert(instruction.dst, result_type).is_some() {
                errors.push(error(
                    function,
                    at,
                    format!("register %{} defined twice", instruction.dst.0),
                ));
            }
        }

        match &block.terminator {
            Terminator::Return(reg) | Terminator::Throw(reg) => {
                check_reg(function, at, &regs, *reg, Some(Type::Value), errors);
            }
            Terminator::Jump(target) => {
                check_target(function, at, &regs, &blocks, target, None, errors)
            }
            Terminator::Branch {
                condition,
                on_true,
                on_false,
            } => {
                check_reg(function, at, &regs, *condition, Some(Type::Boolean), errors);
                check_target(function, at, &regs, &blocks, on_true, None, errors);
                check_target(function, at, &regs, &blocks, on_false, None, errors);
            }
            Terminator::Guard {
                ty,
                values,
                on_match,
                on_other,
            } => {
                if *ty == Type::Value || values.is_empty() || !on_match.args.starts_with(values) {
                    errors.push(error(
                        function,
                        at,
                        "guard requires a concrete type and must pass all checked values first",
                    ));
                }
                for &value in values {
                    check_reg(function, at, &regs, value, Some(Type::Value), errors);
                }
                check_target(
                    function,
                    at,
                    &regs,
                    &blocks,
                    on_match,
                    Some((*ty, values.len())),
                    errors,
                );
                check_target(function, at, &regs, &blocks, on_other, None, errors);
            }
            Terminator::Switch { value, .. } => {
                check_reg(function, at, &regs, *value, Some(Type::Value), errors);
                for target in block.terminator.targets() {
                    check_target(function, at, &regs, &blocks, target, None, errors);
                }
            }
        }
        for slot in function
            .type_slots
            .iter()
            .filter(|slot| slot.block == block.id)
        {
            if let Some(actual) = regs.get(&slot.reg) {
                if *actual != Type::Value && *actual != slot.proposed {
                    errors.push(error(
                        function,
                        at,
                        format!("type slot for %{} conflicts with IR type", slot.reg.0),
                    ));
                }
            } else {
                errors.push(error(
                    function,
                    at,
                    format!("type slot refers to undefined register %{}", slot.reg.0),
                ));
            }
        }
    }
    for slot in &function.type_slots {
        if !blocks.contains_key(&slot.block) {
            errors.push(error(
                function,
                None,
                format!("type slot refers to missing block {}", slot.block.0),
            ));
        }
    }
}

/// Every concrete type is a JS value, so a typed register may flow where a value is expected.
pub fn assignable(actual: Type, expected: Type) -> bool {
    actual == expected || expected == Type::Value
}

fn check_reg(
    function: &Function,
    at: Option<BlockId>,
    regs: &HashMap<Reg, Type>,
    reg: Reg,
    expected: Option<Type>,
    errors: &mut Vec<VerifyError>,
) {
    match regs.get(&reg) {
        None => errors.push(error(
            function,
            at,
            format!("use of undefined register %{}", reg.0),
        )),
        Some(actual) if expected.is_some_and(|ty| !assignable(*actual, ty)) => errors.push(error(
            function,
            at,
            format!(
                "register %{} has type {actual:?}; expected {:?}",
                reg.0,
                expected.unwrap()
            ),
        )),
        _ => {}
    }
}

fn check_target(
    function: &Function,
    at: Option<BlockId>,
    regs: &HashMap<Reg, Type>,
    blocks: &HashMap<BlockId, &Block>,
    target: &Target,
    refinement: Option<(Type, usize)>,
    errors: &mut Vec<VerifyError>,
) {
    let Some(dest) = blocks.get(&target.block) else {
        errors.push(error(
            function,
            at,
            format!("target block {} does not exist", target.block.0),
        ));
        return;
    };
    if target.args.len() != dest.params.len() {
        errors.push(error(
            function,
            at,
            format!(
                "target block {} takes {} arguments; got {}",
                target.block.0,
                dest.params.len(),
                target.args.len(),
            ),
        ));
    }
    for (index, (arg, (_, expected))) in target.args.iter().zip(&dest.params).enumerate() {
        let actual = refinement
            .filter(|(_, count)| index < *count)
            .map(|(ty, _)| ty)
            .or_else(|| regs.get(arg).copied());
        match actual {
            None => errors.push(error(
                function,
                at,
                format!("use of undefined register %{}", arg.0),
            )),
            Some(actual) if !assignable(actual, *expected) => errors.push(error(
                function,
                at,
                format!(
                    "target block {} argument {} has type {actual:?}; expected {expected:?}",
                    target.block.0, index,
                ),
            )),
            _ => {}
        }
    }
}
