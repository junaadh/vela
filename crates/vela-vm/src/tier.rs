//! Hot loops as machine code: what the interpreter hands to a compiler, and how it runs what
//! comes back (docs/ledger.md section 13).
//!
//! Every program starts in the interpreter. Where a backward jump finds its steps spent
//! ([Vm::refuel](crate::Vm)), the loop it goes to is one the time goes into: nothing is counted
//! on the fast paths. A loop that is met often enough becomes a [Region], which a [Compiler]
//! makes code of, at once or ahead of time. The instruction at the loop's start is then
//! `Insn::Loop`, which runs that code.
//!
//! Compiled code works on the interpreter's own frame and leaves at an instruction, with the
//! frame as the interpreter would have it there: whatever it has no fast way for, it leaves
//! before that instruction did anything, and the interpreter does it.
//!
//! A region says nothing of where it is: its places count from the loop's start and its
//! constants are values. So the same loop is the same region in every program and run, and
//! code made of it ahead of time is found by the region itself.

mod fails;
mod functions;
mod jobs;
mod library;
mod one;
mod only;
mod steps;
pub use one::{enter_everywhere, everywhere};
pub(crate) use functions::Visit;

pub(crate) use functions::{ENTRY, FIRST, Out};
pub use functions::{Of, Straight, Found, Guess, Guesses, Hint, Inline, moved};
pub use fails::LARGEST;
pub use functions::{ABOVE, Asked, Gave, Helpers, LeftOut, Shim, Way, helpers, layout_of_calls, left, ways};

use std::any::Any;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

use crate::heap::Heap;
use crate::heap::buffers::ElementKind;
use crate::load::{Insn, Site, order, target};
use crate::table::Table;
use crate::value::{CHAR_CODE_AT, CODE_POINT_AT, DATA_GETS, DATA_KINDS, MATH_GLOBAL, MATH_NAMES, Val};
use crate::{FastMap, Program, Vm};
use vela_ir::Type;

/// How a value's bits say what it is.
pub mod bits {
    use crate::value::{self, Val};

    /// A number in its integer form has this in its top 17 bits, and an `i32` in the low 32.
    pub const INT_TOP: u64 = value::INT_TOP;
    pub const INT_SHIFT: i64 = 47;
    /// Any other number is its own bits, which are at most this.
    pub const NUM_MAX: u64 = value::NUM_MAX;
    pub const UNDEFINED: u64 = Val::UNDEFINED.raw_bits();
    pub const NULL: u64 = Val::NULL.raw_bits();
    pub const FALSE: u64 = Val::FALSE.raw_bits();
    pub const LONG_STR: u64 = crate::heap::LONG_STR as u64;
    /// A string has one of these in its top 16 bits: the first a constant's id, or with
    /// `SHORT_BIT` a short string itself, its length from bit `SHORT_LEN`; the second a heap
    /// string, its length in the bits of `HEAP_LEN`.
    pub const STR_TOP: u64 = value::TAG_STR;
    pub const HEAP_STR_TOP: u64 = value::TAG_HEAP_STR;
    pub const STR_SHIFT: i64 = 48;
    /// A function has one of these in its top 16 bits.
    pub const FN_TOP: u64 = value::TAG_FN;
    pub const CLOSURE_TOP: u64 = value::TAG_CLOSURE;
    /// The one empty string constant: no other constant or short string is empty.
    pub const EMPTY_STRING: u64 = Val::str(value::EMPTY).raw_bits();
    pub const SHORT_BIT: u64 = value::SHORT_BIT;
    pub const SHORT_LEN: i64 = 40;
    pub const HEAP_LEN: u64 = 0xFF_FFFF;
    /// Where a heap string's bits have its block's number, which is as wide as the length.
    pub const HEAP_BLOCK: i64 = 24;
    /// One more than `FALSE`.
    pub const TRUE: u64 = Val::TRUE.raw_bits();
    /// A variable before its declaration ran.
    pub const UNINIT: u64 = Val::UNINIT.raw_bits();
    /// A captured variable's cell has this in its top 16 bits, and its number in the low 32.
    pub const CELL_TOP: u64 = value::TAG_CELL;
    pub const CELL_SHIFT: i64 = 48;
    /// An object has this in its top 17 bits, an array the next, and the number of its record in
    /// the low 32.
    pub const OBJECT_TOP: u64 = value::TAG_OBJECT << 1;
    pub const ARRAY_TOP: u64 = value::TAG_OBJECT << 1 | 1;
    pub const OBJECT_SHIFT: i64 = 47;
    /// An array's element that is not there.
    pub const HOLE: u64 = Val::HOLE.raw_bits();
    /// The one NaN that is a number: others have the bits of other values.
    pub const NAN: u64 = f64::NAN.to_bits();

    const _: () = assert!(TRUE == FALSE + 1);
}

/// What `typeof` says, by the number [Op::JumpTest] has for it.
pub mod types {
    pub const UNDEFINED: u16 = 0;
    pub const OBJECT: u16 = 1;
    pub const BOOLEAN: u16 = 2;
    pub const NUMBER: u16 = 3;
    pub const STRING: u16 = 4;
    pub const FUNCTION: u16 = 5;
}

/// Where the fields of the heap's records are, which are `u32`s but for an array's flags.
pub mod layout {
    use crate::heap::buffers::Elements;
    use crate::heap::{ArrayRec, Ic, ObjectRec};
    use crate::load::Site;
    use std::mem::offset_of;

    pub use crate::heap::text_at;
    /// A string constant's place in [Context::strs], and its length there.
    pub const STR: usize = size_of::<crate::value::Str>();
    pub const STR_LEN: usize = offset_of!(crate::value::Str, len);
    pub const ARRAY: usize = size_of::<ArrayRec>();
    pub const ARRAY_START: usize = offset_of!(ArrayRec, start);
    pub const ARRAY_LEN: usize = offset_of!(ArrayRec, len);
    pub const ARRAY_CAPACITY: usize = offset_of!(ArrayRec, capacity);
    /// A `u16`; the fast ways are for arrays with none.
    pub const ARRAY_FLAGS: usize = offset_of!(ArrayRec, flags);
    pub const SPARSE: u16 = crate::heap::SPARSE;
    pub const OBJECT: usize = size_of::<ObjectRec>();
    pub const OBJECT_SHAPE: usize = offset_of!(ObjectRec, shape);
    pub const OBJECT_MADE_FUNC: usize = offset_of!(ObjectRec, made_func);
    pub const OBJECT_START: usize = offset_of!(ObjectRec, start);
    pub const OBJECT_CAPACITY: usize = offset_of!(ObjectRec, capacity);
    /// A site, and in it what its cache found last: with structure `SHAPE` the property is in
    /// `SLOT` of the object itself if `HOLDER` is `OWN`; a write leaves structure `NEXT`.
    pub const SITE: usize = size_of::<Site>();
    const IC: usize = offset_of!(Site, ic);
    pub const SITE_SHAPE: usize = IC + offset_of!(Ic, shape);
    pub const SITE_SLOT: usize = IC + offset_of!(Ic, slot);
    pub const SITE_NEXT: usize = IC + offset_of!(Ic, next);
    pub const SITE_HOLDER: usize = IC + offset_of!(Ic, holder);
    pub const OWN: u32 = crate::shape::NO_PROTO;
    /// The holder of a property that no object of the chain has; and the chain, with how many
    /// changes it had.
    pub const ABSENT: u32 = crate::heap::ABSENT;
    pub const SITE_CHAIN: usize = IC + offset_of!(Ic, chain) + crate::heap::CHAIN_ID;
    pub const SITE_COUNT: usize = IC + offset_of!(Ic, chain) + crate::heap::CHAIN_COUNT;
    /// Where in a site its cache is, and where in a cache its parts are.
    pub const SITE_IC: usize = IC;
    pub const IC_SHAPE: usize = offset_of!(Ic, shape);
    pub const IC_SLOT: usize = offset_of!(Ic, slot);
    pub const IC_NEXT: usize = offset_of!(Ic, next);
    pub const IC_HOLDER: usize = offset_of!(Ic, holder);
    pub const IC_CHAIN: usize = offset_of!(Ic, chain) + crate::heap::CHAIN_ID;
    pub const IC_COUNT: usize = offset_of!(Ic, chain) + crate::heap::CHAIN_COUNT;
    pub const SITE_ATOM: usize = offset_of!(Site, atom);
    pub const OBJECT_WATCHED: usize = offset_of!(ObjectRec, watched);
    /// Where an array's record says what has its own properties, and that it has none.
    pub const ARRAY_PROPS: usize = offset_of!(ArrayRec, props);
    pub const NO_OBJECT: u32 = crate::heap::NO_OBJECT;
    /// The `shape` of a cache for strings, and for arrays with no properties.
    pub const STRINGS: u32 = crate::heap::STRINGS;
    pub const ARRAYS: u32 = crate::heap::ARRAYS;
    /// The tables all sites share: where their entries are and the shift of a hash; the size of
    /// an entry, and where it has its structure, its name and its cache.
    pub const SHARED_AT: usize = crate::heap::SHARED_AT;
    pub const SHARED_SHIFT: usize = crate::heap::SHARED_SHIFT;
    pub const ENTRY: usize = crate::heap::ENTRY;
    pub const ENTRY_SHAPE: usize = crate::heap::ENTRY_SHAPE;
    pub const ENTRY_ATOM: usize = crate::heap::ENTRY_ATOM;
    pub const ENTRY_IC: usize = crate::heap::ENTRY_IC;
    pub const HASH_SHAPE: u32 = crate::heap::HASH_SHAPE;
    pub const HASH_ATOM: u32 = crate::heap::HASH_ATOM;
    /// An object's kinds, a byte, and the number it has as one: for one that is only
    /// something of the host's, and that a view of a buffer, the view's.
    pub const OBJECT_KINDS: usize = offset_of!(ObjectRec, kinds);
    pub const OBJECT_LINK: usize = offset_of!(ObjectRec, link);
    pub const HOST_ONLY: u8 = crate::heap::record::Kind::Host.bit();
    /// Of an object that is a class, which `typeof` says is a function.
    pub const CLASS_KIND: u8 = crate::heap::record::Kind::Class.bit();
    /// That number from [VIEW_SHIFT] on says it is a view, and below that which.
    pub const VIEW_SHIFT: i64 = 30;
    pub const VIEW_TOP: u64 = (crate::heap::buffers::VIEW_TAG >> VIEW_SHIFT) as u64;
    /// Where a view's elements are (see [Context::views]).
    pub const VIEW: usize = size_of::<Elements>();
    pub const VIEW_BASE: usize = offset_of!(Elements, base);
    pub const VIEW_LEN: usize = offset_of!(Elements, length);
    pub const VIEW_KIND: usize = offset_of!(Elements, kind);
    /// The kind of a view that is a `DataView`.
    pub const DATA_VIEW: u8 = crate::heap::buffers::DATA_VIEW;
    /// A plan of `new` for code ([Context::stored]), its parts, and how many places there are.
    pub mod stored {
        pub use crate::heap::plans::stored::*;
    }
    /// What code that takes a ready object changes in the heap ([Context::heap]).
    pub mod taken {
        pub use crate::heap::taken::*;
    }
    /// All of them, for what depends on them to say so.
    pub const ALL: [usize; 64] = [
        text_at::BLOCK, text_at::BLOCK_START, text_at::BLOCK_SIZE, text_at::BLOCKS, text_at::BYTES, text_at::UNITS, text_at::PROTO,
        text_at::SHAPE, text_at::SLOTS, text_at::METHODS,
        OBJECT_MADE_FUNC, stored::VALUES_COUNT, taken::ROOT,
        stored::SIZE, stored::CLASS, stored::PROTO, stored::SHAPE, stored::FUNC, stored::CHAIN_ID, stored::CHAIN_COUNT, stored::FIELDS,
        stored::ARGUMENTS, stored::VALUES, stored::COUNT, taken::ALLOCATED, taken::TRIGGER, taken::STRESS, taken::BYTES,
        OBJECT_KINDS, OBJECT_LINK, HOST_ONLY as usize, CLASS_KIND as usize, VIEW_TOP as usize, VIEW, VIEW_BASE, VIEW_LEN, VIEW_KIND,
        ARRAY, ARRAY_START, ARRAY_LEN, ARRAY_CAPACITY, ARRAY_FLAGS, OBJECT, OBJECT_SHAPE, OBJECT_START, OBJECT_CAPACITY, SITE, SITE_SHAPE,
        SITE_SLOT, SITE_NEXT, SITE_HOLDER, SITE_CHAIN, SITE_COUNT, SITE_ATOM, OBJECT_WATCHED, ARRAY_PROPS, SHARED_AT, SHARED_SHIFT, ENTRY,
        ENTRY_SHAPE, ENTRY_ATOM, ENTRY_IC, STRINGS as usize, ARRAYS as usize,
    ];
}

/// How two numbers are ordered, a bit each: none is set when one is NaN.
pub mod orders {
    pub const LESS: u8 = super::order::LESS as u8;
    pub const EQUAL: u8 = super::order::EQUAL as u8;
    pub const GREATER: u8 = super::order::GREATER as u8;
    /// With `EQUAL` alone, of a whole function: `===`, which has an answer for all values.
    pub const STRICT: u8 = 8;
    /// The same, `==`: of all values but objects that are to be converted.
    pub const LOOSE: u8 = 16;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Operand {
    Slot(u16),
    Int(i32),
}

/// A variable that is not in the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Variable {
    /// A captured one, whose cell the slot holds.
    Captured(u16),
    /// The module's, by its place in [Region::globals].
    Global(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Arith {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    /// `Add` for `++` and a counter, which is of numbers also when it is given a string.
    Step,
    /// `**`, which gives a float.
    Pow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Bitwise {
    And,
    Or,
    Xor,
    Shl,
    Shr,
    UShr,
}

/// What a step does with the frame's slots. An operand it has no fast way for (for all but
/// `Move` and `JumpNumber`, one that is no number) has the code leave.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    /// `dst` is the value with these bits.
    Const { dst: u16, bits: u64 },
    Move { dst: u16, src: u16 },
    /// `Move`, which leaves when `src` is uninitialized.
    Read { dst: u16, src: u16 },
    /// `Move`, which leaves unless `dst` is initialized, or with `first` when it is.
    Write { first: bool, dst: u16, src: u16 },
    /// `Read` and `Write` of a variable that is not in the frame.
    Load { dst: u16, from: Variable },
    Store { first: bool, to: Variable, src: u16 },
    /// Element `key` of an array that has it, or of a typed array.
    Element { dst: u16, array: u16, key: u16 },
    /// Writes it, or one more at the end where there is room.
    SetElement { array: u16, key: u16, src: u16 },
    /// Goes on when an array has an element `key` or a hole there; to `end` past its last.
    Within { array: u16, key: u16, end: i32, other: Option<i32> },
    ArrayLength { dst: u16, array: u16 },
    /// The object's own property that the cache of `site` (its place in [Region::sites]) finds.
    Property { dst: u16, object: u16, site: u32 },
    SetProperty { object: u16, site: u32, src: u16 },
    Arith { op: Arith, dst: u16, a: Operand, b: Operand },
    Bitwise { op: Bitwise, dst: u16, a: Operand, b: Operand },
    Negate { dst: u16, src: u16 },
    /// `+src`.
    Number { dst: u16, src: u16 },
    /// Whether `a` and `b` are in one of these `orders`.
    Order { orders: u8, dst: u16, a: Operand, b: Operand },
    /// Whether `src` is true, or with `not` false. It may be a boolean, `undefined` or `null`.
    Truthy { not: bool, dst: u16, src: u16 },
    Jump { to: i32 },
    JumpOrder { orders: u8, a: Operand, b: Operand, yes: i32, no: i32 },
    JumpTruthy { src: u16, yes: i32, no: i32 },
    /// On whether `src` is a number.
    JumpNumber { src: u16, yes: i32, no: i32 },
    /// On whether `src` has the bits `one` or `other`, which are of no number.
    JumpIs { src: u16, one: u64, other: u64, yes: i32, no: i32 },
    // Only in whole functions:
    /// On whether `src` passes `test` (see [crate::immediate]).
    JumpTest { src: u16, test: u16, yes: i32, no: i32 },
    /// To where [Region::switches] says.
    Switch { src: u16, table: u32 },
    /// The unit of a string, or the code point with `point`.
    UnitAt { point: bool, dst: u16, text: u16, at: u16 },
    /// What the function was called on, and itself.
    This { dst: u16 },
    Callee { dst: u16 },
    /// Calls it with the `count` slots from `args` on in [Region::lists]; it returns to the
    /// instruction after ([Callee::takes]), one of [Region::entries], with `dst` written.
    /// With `spread` the last argument is an array of the last ones.
    Call { dst: u16, callee: Callee, args: u32, count: u16, spread: bool },
    Return { src: u16 },
    ReturnIs { bits: u64 },
    /// The `length` of an array or a string, or the property that `site` is for.
    Length { dst: u16, object: u16, site: u32 },
    /// A name nothing declares, by `site`.
    Free { dst: u16, site: u32 },
    /// One of [Region::values].
    Given { dst: u16, at: u32 },
    /// A new value, with the `count` slots from `args` on in [Region::lists].
    Make { dst: u16, what: Make, args: u32, count: u16 },
    /// `new callee`, whose prototype is `proto`: this and the two instructions after it. The object
    /// is in `dst`, what the constructor returns in `result`, and what `new` gives in `made`.
    New { dst: u16, proto: u16, callee: u16, result: u16, made: u16, args: u32, count: u16 },
    /// The last of those, when the constructor returned.
    Constructed { dst: u16, value: u16, object: u16 },
    /// `super.key`, of a method whose home object is `home`.
    SuperProperty { dst: u16, home: u16, key: u16 },
    /// What the runtime answers without running JavaScript, of up to three slots.
    Ask { what: Ask, dst: u16, a: u16, b: u16, c: u16 },
    /// Defines the own property that `site` is for.
    DefineProperty { object: u16, site: u32, src: u16 },
    /// A `Switch` with strings: where the program's table `words` says, one of those in
    /// [Region::switches], whose numbers are how far that is. `words`: its place in
    /// [Region::values].
    SwitchText { src: u16, table: u32, words: u32 },
    /// From here on what is thrown goes to `target`, an entry, in `slot`; with `passes` it is
    /// thrown on from there.
    TryEnter { passes: bool, slot: u16, target: i32 },
    /// Ends the last `count` of those.
    TryExit { count: u16 },
    /// Whether an array is surely gone through by index.
    PlainArray { dst: u16, src: u16, strings: bool },
    /// How the generator or async function was resumed.
    Mode { dst: u16 },
    /// An `await`, or what of the next two has no code to go on in: the runtime goes to the stack
    /// that goes on, and into the code there. `enters`: to a generator, and not back from one.
    Cross { enters: bool },
    /// A step of `for...of`: the next of `iterator`, by its method `next`, goes to `value`, and the
    /// loop on at `item`; or at `done` after the last.
    StepInto { iterator: u16, next: u16, value: u16, item: i32, done: i32 },
    /// `yield src`, which gives `dst` when the generator goes on.
    Yield { dst: u16, src: u16 },
    /// What the runtime does with the `Vm` itself, by the operands at the place in the program that
    /// [Region::values] has at `args`.
    Runtime { what: Runtime, dst: u16, args: u32 },
    /// Goes to who catches it, which is the runtime's to find.
    Throw,
    /// Leaves the instruction to the interpreter.
    Leave,
    // Only in loops:
    /// `callee`, a [Callee::Method] or a [Callee::Slot], called on `a` and, when it takes two, `b`:
    /// done when it is the built-in `like`. `a` and `b` are its first two arguments, `a` twice
    /// when there is one; `c`, of a `DataView`'s, the byte order when it was given.
    Math { like: Like, dst: u16, callee: Callee, a: u16, b: u16, c: Option<u16> },
}

/// What [Op::Ask] asks. The last three give nothing for `dst`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Ask {
    TypeOf,
    InstanceOf,
    /// `a in b`.
    Has,
    PrivateGet,
    /// Whether `for...in` over `a` still visits `b`; `c`: the deletions there were.
    ForInStill,
    /// Of a `for...of` over a `Set` or `Map`: where it goes on, and what is there.
    WalkNext,
    WalkItem,
    IteratorMethod,
    /// Adds `b` to array `a`, which it gives.
    ArrayPush,
    /// Adds the elements of array `b`.
    ArrayExtend,
    /// What an async function does, of its promise `a`: makes it, waits for `b`, or ends with it.
    AsyncStart,
    AsyncAwait,
    AsyncResolve,
    /// What a generator gives at its end, for what it returned.
    LastResult,
    /// The object of generator function `a`.
    NewGenerator,
    /// Nothing, when `a` is an object: what `next()` gives has to be one.
    /// `a + b`, which is a string.
    Join,
    StepResult,
    PrivateSet,
    PrivateAdd,
}

impl Ask {
    pub const COUNT: usize = Self::PrivateAdd as usize + 1;

    pub fn writes(self) -> bool {
        matches!(self, Self::StepResult | Self::PrivateSet | Self::PrivateAdd)
    }
}

/// What [Op::Runtime] does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Runtime {
    /// Something of the prelude's that is in Rust. It runs no JavaScript.
    Native,
    /// A function of the host's, which may run anything.
    Host,
    /// Object spread, and the rest of a pattern.
    CopyProperties,
}

/// What [Op::Make] makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Make {
    /// `{}`.
    Object,
    /// Of these elements.
    Array,
    /// A captured variable's.
    Cell,
    /// Of the function whose number is this one of [Region::values], which captures these cells.
    Closure(u32),
}

impl Make {
    /// It as two numbers.
    pub fn words(self) -> (u32, u32) {
        match self {
            Self::Object => (0, 0),
            Self::Array => (1, 0),
            Self::Cell => (2, 0),
            Self::Closure(func) => (3, func),
        }
    }
}

/// A built-in that code does itself, where a method of its name turns out to be it
/// ([Context::likes]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Like {
    Sqrt,
    Abs,
    Floor,
    Ceil,
    Trunc,
    Min,
    Max,
    Imul,
    Fround,
    Clz32,
    Push,
    /// `DataView.prototype.get*` of numbers, by the kind it reads.
    Get(ElementKind),
    /// And `set*`.
    Set(ElementKind),
    /// Of a string, where whole functions do them; loops have [Op::UnitAt] for these.
    CharCodeAt,
    CodePointAt,
    Round,
    Sign,
    /// A function of `Math` that code calls in the runtime, numbers in and a number out: its
    /// place in [MATH].
    Math(u8),
    /// `Array.isArray`, which the value's bits tell but for an object.
    IsArray,
    /// `pop` of a plain array that has an element at its end.
    Pop,
}

/// The functions of [Like::Math]: the native's id and how many numbers it takes.
pub(crate) const MATH: [(u32, u32); 22] = {
    use crate::native::id::*;
    [(ACOS, 1), (ACOSH, 1), (ASIN, 1), (ASINH, 1), (ATAN, 1), (ATANH, 1), (ATAN2, 2), (CBRT, 1), (COS, 1), (COSH, 1), (EXP, 1), (EXPM1, 1), (LOG, 1), (LOG1P, 1), (LOG10, 1), (LOG2, 1), (POW, 2), (SIN, 1), (SINH, 1), (TAN, 1), (TANH, 1), (HYPOT, 2)]
};

/// Where `pow` is in [MATH], which `**` calls too.
pub const MATH_POW: u8 = 16;

const _: () = assert!(MATH[MATH_POW as usize].0 == crate::native::id::POW);

impl Like {
    pub const COUNT: usize = 13 + 2 * 12 + 4 + MATH.len();

    /// As a number below [Like::COUNT].
    pub fn code(self) -> usize {
        match self {
            Self::Sqrt => 0,
            Self::Abs => 1,
            Self::Floor => 2,
            Self::Ceil => 3,
            Self::Trunc => 4,
            Self::Min => 5,
            Self::Max => 6,
            Self::Imul => 7,
            Self::Fround => 8,
            Self::Clz32 => 9,
            Self::Push => 10,
            Self::Get(kind) => 11 + kind as usize,
            Self::Set(kind) => 23 + kind as usize,
            Self::CharCodeAt => 35,
            Self::CodePointAt => 36,
            Self::Round => 37,
            Self::Sign => 38,
            Self::Math(at) => 39 + at as usize,
            Self::IsArray => 39 + MATH.len(),
            Self::Pop => 40 + MATH.len(),
        }
    }

    /// The one that a method named by `atom` may be.
    fn named(atom: u32) -> Option<Self> {
        use crate::value::{ABS, CEIL, CLZ32, FLOOR, FROUND, IMUL, MAX, MIN, PUSH, SQRT, TRUNC};
        Some(match atom {
            SQRT => Self::Sqrt,
            ABS => Self::Abs,
            FLOOR => Self::Floor,
            CEIL => Self::Ceil,
            TRUNC => Self::Trunc,
            MIN => Self::Min,
            MAX => Self::Max,
            IMUL => Self::Imul,
            FROUND => Self::Fround,
            CLZ32 => Self::Clz32,
            PUSH => Self::Push,
            crate::value::POP => Self::Pop,
            CHAR_CODE_AT => Self::CharCodeAt,
            CODE_POINT_AT => Self::CodePointAt,
            crate::value::ROUND => Self::Round,
            crate::value::SIGN => Self::Sign,
            crate::value::IS_ARRAY => Self::IsArray,
            _ if atom >= MATH_NAMES => {
                let at = atom - MATH_NAMES;
                Self::Math(u8::try_from(at).ok().filter(|&at| usize::from(at) < MATH.len())?)
            }
            _ => {
                let at = atom.checked_sub(DATA_GETS)? as usize;
                match DATA_KINDS.get(at) {
                    Some(&kind) => Self::Get(kind),
                    None => Self::Set(*DATA_KINDS.get(at - DATA_KINDS.len())?),
                }
            }
        })
    }

    /// Whether code does it with `count` arguments. Those of a `DataView` may leave out the
    /// byte order.
    pub fn takes(self, count: u32) -> bool {
        match self {
            Self::Pop => count == 0,
            Self::Min | Self::Max | Self::Imul => count == 2,
            Self::Get(_) => count == 1 || count == 2,
            Self::Set(_) => count == 2 || count == 3,
            Self::Math(at) => count == MATH[usize::from(at)].1,
            _ => count == 1,
        }
    }

    /// Whether code rounds to do it, which not every processor has an instruction for.
    pub fn rounds(self) -> bool {
        matches!(self, Self::Floor | Self::Ceil | Self::Trunc | Self::Round)
    }

    /// Whether what it gives is mostly an index or a count, which then goes on in the form of
    /// whole numbers.
    pub fn whole_result(self) -> bool {
        !matches!(self, Self::Sqrt | Self::Fround | Self::Math(_))
    }

    /// Whether only `Math`'s in a loop is taken for it: objects of the program often have a
    /// method of its name, which the loop would leave for.
    fn common_name(self) -> bool {
        matches!(self, Self::Round | Self::Sign | Self::Math(_))
    }

    /// Whether it reads a unit of the string it is called on.
    pub fn of_string(self) -> bool {
        matches!(self, Self::CharCodeAt | Self::CodePointAt)
    }

    /// Whether it is a method of the object it is called on, which code then looks at.
    pub fn of_view(self) -> bool {
        matches!(self, Self::Get(_) | Self::Set(_))
    }
}

/// What a call calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Callee {
    /// The function that is this one of [Region::values].
    Known(u32),
    Slot(u16),
    /// On `this`, when that is no construction. `like`: by the name it was read by, it may be a
    /// built-in that code does itself.
    On { callee: u16, this: u16, like: Option<Like> },
    /// The property that the cache of `site` finds, on the object that has it. `like`: by its
    /// name, it may be a built-in that code does itself.
    Method { object: u16, site: u32, like: Option<Like> },
    /// The getter that finds, on the object; or it is a property like any other.
    Getter { object: u16, site: u32 },
    /// The constructor of `class`, for `super(...)`.
    Super { class: u16, this: u16 },
}

impl Callee {
    /// The slot it reads to find what to call.
    fn slot(self) -> Option<u16> {
        match self {
            Self::Slot(slot) => Some(slot),
            Self::Method { object, .. } => Some(object),
            _ => None,
        }
    }

    /// How many instructions the call is.
    pub fn takes(self) -> i32 {
        if let Self::Super { .. } = self { 2 } else { 1 }
    }
}

impl Op {
    /// Whether the step after it is reached only by a jump.
    pub fn ends(&self) -> bool {
        matches!(
            self,
            Op::Jump { .. }
                | Op::JumpOrder { .. }
                | Op::JumpTruthy { .. }
                | Op::JumpNumber { .. }
                | Op::JumpIs { .. }
                | Op::JumpTest { .. }
                | Op::Switch { .. }
                | Op::SwitchText { .. }
                | Op::Call { .. }
                | Op::New { .. }
                | Op::Return { .. }
                | Op::ReturnIs { .. }
                | Op::Cross { .. }
                | Op::StepInto { .. }
                | Op::Yield { .. }
                | Op::Throw
                | Op::Leave
        )
    }

    /// Where it may jump to, but for a `Switch`.
    pub fn targets(&self) -> impl Iterator<Item = i32> + use<> {
        let (first, second) = match *self {
            Op::Jump { to } => (Some(to), None),
            Op::Within { end, other, .. } => (Some(end), other),
            Op::StepInto { item, done, .. } => (Some(item), Some(done)),
            Op::JumpOrder { yes, no, .. }
            | Op::JumpTruthy { yes, no, .. }
            | Op::JumpNumber { yes, no, .. }
            | Op::JumpIs { yes, no, .. }
            | Op::JumpTest { yes, no, .. } => (Some(yes), Some(no)),
            _ => (None, None),
        };
        first.into_iter().chain(second)
    }

    /// The slot it writes.
    pub fn dst(&self) -> Option<u16> {
        match *self {
            Op::Const { dst, .. }
            | Op::Move { dst, .. }
            | Op::Read { dst, .. }
            | Op::Write { dst, .. }
            | Op::Load { dst, .. }
            | Op::Element { dst, .. }
            | Op::ArrayLength { dst, .. }
            | Op::Property { dst, .. }
            | Op::Arith { dst, .. }
            | Op::Bitwise { dst, .. }
            | Op::Negate { dst, .. }
            | Op::Number { dst, .. }
            | Op::Order { dst, .. }
            | Op::Truthy { dst, .. }
            | Op::UnitAt { dst, .. }
            | Op::This { dst }
            | Op::Callee { dst }
            | Op::Make { dst, .. }
            | Op::Given { dst, .. }
            | Op::Length { dst, .. }
            | Op::Free { dst, .. }
            | Op::Constructed { dst, .. }
            | Op::SuperProperty { dst, .. }
            | Op::Mode { dst }
            | Op::Runtime { dst, .. }
            | Op::PlainArray { dst, .. }
            | Op::Math { dst, .. } => Some(dst),
            Op::Ask { what, dst, .. } => (!what.writes()).then_some(dst),
            Op::DefineProperty { .. } | Op::SwitchText { .. } | Op::TryEnter { .. } | Op::TryExit { .. } => None,
            // A call's is written when it returns, as the next two's are.
            Op::Call { .. }
            | Op::StepInto { .. }
            | Op::Yield { .. }
            | Op::New { .. }
            | Op::JumpTest { .. }
            | Op::Switch { .. }
            | Op::Return { .. }
            | Op::ReturnIs { .. }
            | Op::Cross { .. }
            | Op::Throw
            | Op::Leave
            | Op::Store { .. }
            | Op::SetElement { .. }
            | Op::SetProperty { .. }
            | Op::Within { .. }
            | Op::Jump { .. }
            | Op::JumpOrder { .. }
            | Op::JumpTruthy { .. }
            | Op::JumpNumber { .. }
            | Op::JumpIs { .. } => None,
        }
    }

    /// The slots it reads, but for those in [Region::lists].
    pub fn sources(&self) -> impl Iterator<Item = u16> + use<> {
        let slot = |operand| match operand {
            Operand::Slot(slot) => Some(slot),
            Operand::Int(_) => None,
        };
        let cell = |variable| match variable {
            Variable::Captured(slot) => Some(slot),
            Variable::Global(_) => None,
        };
        let (mut third, mut fourth, mut fifth) = (None, None, None);
        let (a, b) = match *self {
            Op::Const { .. }
            | Op::Jump { .. }
            | Op::This { .. }
            | Op::Callee { .. }
            | Op::Call { .. }
            | Op::ReturnIs { .. }
            | Op::Make { .. }
            | Op::Given { .. }
            | Op::Free { .. }
            | Op::Mode { .. }
            | Op::Cross { .. }
            | Op::Runtime { .. }
            | Op::Throw
            | Op::Leave => (None, None),
            Op::Length { object, .. } => (Some(object), None),
            Op::Math { callee, a, b, c, .. } => {
                third = Some(b);
                fourth = c;
                if let Callee::On { this, .. } = callee {
                    fifth = Some(this);
                }
                (callee.slot(), Some(a))
            }
            Op::Yield { dst, src } => (Some(src), Some(dst)),
            Op::StepInto { iterator, next, value, .. } => {
                third = Some(value);
                (Some(iterator), Some(next))
            }
            Op::UnitAt { text, at, .. } => (Some(text), Some(at)),
            Op::JumpTest { src, .. } | Op::Switch { src, .. } | Op::Return { src } | Op::PlainArray { src, .. } => (Some(src), None),
            Op::New { proto, callee, .. } => (Some(proto), Some(callee)),
            Op::Ask { a, b, c, .. } => {
                third = Some(c);
                (Some(a), Some(b))
            }
            Op::DefineProperty { object, src, .. } => (Some(object), Some(src)),
            Op::SwitchText { src, .. } => (Some(src), None),
            // The slot is written, by who throws.
            Op::TryEnter { slot, .. } => (Some(slot), None),
            Op::TryExit { .. } => (None, None),
            Op::Constructed { value, object, .. } => (Some(value), Some(object)),
            Op::SuperProperty { home, key, .. } => (Some(home), Some(key)),
            Op::Element { array, key, .. } | Op::Within { array, key, .. } => (Some(array), Some(key)),
            Op::SetElement { array, key, src } => {
                third = Some(src);
                (Some(array), Some(key))
            }
            Op::ArrayLength { array: object, .. } | Op::Property { object, .. } => (Some(object), None),
            Op::SetProperty { object, src, .. } => (Some(object), Some(src)),
            Op::Move { src, .. }
            | Op::Read { src, .. }
            | Op::Negate { src, .. }
            | Op::Number { src, .. }
            | Op::Truthy { src, .. }
            | Op::JumpTruthy { src, .. }
            | Op::JumpNumber { src, .. }
            | Op::JumpIs { src, .. } => (Some(src), None),
            Op::Write { dst, src, .. } => (Some(src), Some(dst)),
            Op::Load { from, .. } => (cell(from), None),
            Op::Store { to, src, .. } => (Some(src), cell(to)),
            Op::Arith { a, b, .. } | Op::Bitwise { a, b, .. } | Op::Order { a, b, .. } | Op::JumpOrder { a, b, .. } => (slot(a), slot(b)),
        };
        a.into_iter().chain(b).chain(third).chain(fourth).chain(fifth)
    }

    /// A loop's, with other slots: `read` for those it reads and `write` for the one it writes.
    pub fn renamed(mut self, read: impl Fn(u16) -> u16, write: impl Fn(u16) -> u16) -> Self {
        let operand = |operand: &mut Operand| {
            if let Operand::Slot(slot) = operand {
                *slot = read(*slot);
            }
        };
        let variable = |variable: &mut Variable| {
            if let Variable::Captured(slot) = variable {
                *slot = read(*slot);
            }
        };
        match &mut self {
            Op::Const { .. } | Op::Jump { .. } | Op::Free { .. } => {}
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
            Op::UnitAt { text, at, .. } => (*text, *at) = (read(*text), read(*at)),
            Op::Move { src, .. }
            | Op::Read { src, .. }
            // The variable is one, before and after.
            | Op::Write { src, .. }
            | Op::Negate { src, .. }
            | Op::Number { src, .. }
            | Op::Truthy { src, .. }
            | Op::JumpTruthy { src, .. }
            | Op::JumpNumber { src, .. }
            | Op::JumpIs { src, .. } => *src = read(*src),
            Op::Load { from, .. } => variable(from),
            Op::Store { to, src, .. } => {
                variable(to);
                *src = read(*src);
            }
            Op::Element { array, key, .. } | Op::Within { array, key, .. } => (*array, *key) = (read(*array), read(*key)),
            Op::SetElement { array, key, src } => (*array, *key, *src) = (read(*array), read(*key), read(*src)),
            Op::ArrayLength { array: object, .. } | Op::Property { object, .. } => *object = read(*object),
            Op::Math { callee, a, b, c, .. } => {
                match callee {
                    Callee::Method { object: slot, .. } | Callee::Slot(slot) => *slot = read(*slot),
                    Callee::On { callee, this, .. } => (*callee, *this) = (read(*callee), read(*this)),
                    _ => {}
                }
                (*a, *b, *c) = (read(*a), read(*b), c.map(&read));
            }
            Op::SetProperty { object, src, .. } => (*object, *src) = (read(*object), read(*src)),
            Op::Arith { a, b, .. } | Op::Bitwise { a, b, .. } | Op::Order { a, b, .. } | Op::JumpOrder { a, b, .. } => {
                operand(a);
                operand(b);
            }
        }
        match &mut self {
            Op::Const { dst, .. }
            | Op::Move { dst, .. }
            | Op::Read { dst, .. }
            | Op::Write { dst, .. }
            | Op::Load { dst, .. }
            | Op::Element { dst, .. }
            | Op::ArrayLength { dst, .. }
            | Op::Property { dst, .. }
            | Op::Arith { dst, .. }
            | Op::Bitwise { dst, .. }
            | Op::Negate { dst, .. }
            | Op::Number { dst, .. }
            | Op::Order { dst, .. }
            | Op::Truthy { dst, .. }
            | Op::Free { dst, .. }
            | Op::UnitAt { dst, .. }
            | Op::Math { dst, .. } => *dst = write(*dst),
            _ => {}
        }
        self
    }

    /// It as numbers, no two alike.
    fn words(&self) -> [u64; 6] {
        let operand = |operand| match operand {
            Operand::Slot(slot) => u64::from(slot),
            Operand::Int(int) => 1 << 32 | u64::from(int as u32),
        };
        let variable = |variable| match variable {
            Variable::Captured(slot) => u64::from(slot),
            Variable::Global(global) => 1 << 32 | u64::from(global),
        };
        let place = |place: i32| u64::from(place as u32);
        match *self {
            Op::Const { dst, bits } => [0, dst.into(), bits, 0, 0, 0],
            Op::Move { dst, src } => [1, dst.into(), src.into(), 0, 0, 0],
            Op::Read { dst, src } => [2, dst.into(), src.into(), 0, 0, 0],
            Op::Write { first, dst, src } => [3, dst.into(), src.into(), first.into(), 0, 0],
            Op::Arith { op, dst, a, b } => [4, dst.into(), operand(a), operand(b), op as u64, 0],
            Op::Bitwise { op, dst, a, b } => [5, dst.into(), operand(a), operand(b), op as u64, 0],
            Op::Negate { dst, src } => [6, dst.into(), src.into(), 0, 0, 0],
            Op::Number { dst, src } => [7, dst.into(), src.into(), 0, 0, 0],
            Op::Order { orders, dst, a, b } => [8, dst.into(), operand(a), operand(b), orders.into(), 0],
            Op::Truthy { not, dst, src } => [9, dst.into(), src.into(), not.into(), 0, 0],
            Op::Jump { to } => [10, place(to), 0, 0, 0, 0],
            Op::JumpOrder { orders, a, b, yes, no } => [11, operand(a), operand(b), orders.into(), place(yes), place(no)],
            Op::JumpTruthy { src, yes, no } => [12, src.into(), place(yes), place(no), 0, 0],
            Op::JumpNumber { src, yes, no } => [13, src.into(), place(yes), place(no), 0, 0],
            Op::Load { dst, from } => [14, dst.into(), variable(from), 0, 0, 0],
            Op::Store { first, to, src } => [15, variable(to), src.into(), first.into(), 0, 0],
            Op::Element { dst, array, key } => [16, dst.into(), array.into(), key.into(), 0, 0],
            Op::SetElement { array, key, src } => [17, array.into(), key.into(), src.into(), 0, 0],
            Op::Within { array, key, end, other } => [18, array.into(), key.into(), place(end), other.map_or(0, |other| place(other) + 1), 0],
            Op::ArrayLength { dst, array } => [19, dst.into(), array.into(), 0, 0, 0],
            Op::Property { dst, object, site } => [20, dst.into(), object.into(), site.into(), 0, 0],
            Op::SetProperty { object, site, src } => [21, object.into(), site.into(), src.into(), 0, 0],
            Op::JumpIs { src, one, other, yes, no } => [22, src.into(), one, other, place(yes), place(no)],
            Op::JumpTest { src, test, yes, no } => [23, src.into(), test.into(), place(yes), place(no), 0],
            Op::Switch { src, table } => [24, src.into(), table.into(), 0, 0, 0],
            Op::UnitAt { point, dst, text, at } => [25, dst.into(), text.into(), at.into(), point.into(), 0],
            Op::This { dst } => [26, dst.into(), 0, 0, 0, 0],
            Op::Callee { dst } => [27, dst.into(), 0, 0, 0, 0],
            Op::Call { dst, callee, args, count, spread } => {
                let (kind, a, b) = match callee {
                    Callee::Known(at) => (28, at.into(), 0),
                    Callee::Slot(slot) => (29, slot.into(), 0),
                    Callee::On { callee, this, like } => (30, callee.into(), u64::from(this) | like.map_or(0, |like| like.code() as u64 + 1) << 32),
                    Callee::Method { object, site, like } => (31, object.into(), u64::from(site) | like.map_or(0, |like| like.code() as u64 + 1) << 32),
                    Callee::Getter { object, site } => (39, object.into(), site.into()),
                    Callee::Super { class, this } => (40, class.into(), this.into()),
                };
                [kind, dst.into(), a, b, args.into(), u64::from(count) | u64::from(spread) << 16]
            }
            Op::Return { src } => [32, src.into(), 0, 0, 0, 0],
            Op::ReturnIs { bits } => [33, bits, 0, 0, 0, 0],
            Op::Leave => [34, 0, 0, 0, 0, 0],
            Op::Math { like, dst, callee, a, b, c } => {
                let (object, site) = match callee {
                    Callee::Method { object, site, .. } => (object, u64::from(site) + 1),
                    Callee::On { callee, this, .. } => (callee, 1 << 32 | u64::from(this)),
                    _ => (callee.slot().unwrap_or(0), 0),
                };
                let c = c.map_or(0, |c| u64::from(c) + 1);
                [56, u64::from(dst) << 32 | u64::from(object), site, like.code() as u64, a.into(), u64::from(b) | c << 16]
            }
            Op::Mode { dst } => [50, dst.into(), 0, 0, 0, 0],
            Op::Cross { enters } => [51, enters.into(), 0, 0, 0, 0],
            Op::StepInto { iterator, next, value, item, done } => [52, iterator.into(), next.into(), value.into(), place(item), place(done)],
            Op::Yield { dst, src } => [53, dst.into(), src.into(), 0, 0, 0],
            Op::Runtime { what, dst, args } => [54, what as u64, dst.into(), args.into(), 0, 0],
            Op::Throw => [55, 0, 0, 0, 0, 0],
            Op::Length { dst, object, site } => [48, dst.into(), object.into(), site.into(), 0, 0],
            Op::Free { dst, site } => [49, dst.into(), site.into(), 0, 0, 0],
            Op::Given { dst, at } => [47, dst.into(), at.into(), 0, 0, 0],
            Op::Make { dst, what, args, count } => {
                let (kind, func) = what.words();
                [35, dst.into(), kind.into(), func.into(), args.into(), count.into()]
            }
            Op::New { dst, proto, callee, result, made, args, count } => {
                [36, u64::from(dst) << 32 | u64::from(proto), u64::from(callee) << 32 | u64::from(result), made.into(), args.into(), count.into()]
            }
            Op::Constructed { dst, value, object } => [37, dst.into(), value.into(), object.into(), 0, 0],
            Op::Ask { what, dst, a, b, c } => [42, what as u64, dst.into(), a.into(), b.into(), c.into()],
            Op::DefineProperty { object, site, src } => [43, object.into(), site.into(), src.into(), 0, 0],
            Op::SwitchText { src, table, words } => [44, src.into(), table.into(), words.into(), 0, 0],
            Op::TryEnter { passes, slot, target } => [45, passes.into(), slot.into(), place(target), 0, 0],
            Op::TryExit { count } => [46, count.into(), 0, 0, 0, 0],
            Op::SuperProperty { dst, home, key } => [41, dst.into(), home.into(), key.into(), 0, 0],
            Op::PlainArray { dst, src, strings } => [38, dst.into(), src.into(), strings.into(), 0, 0],
        }
    }
}

/// An instruction, or a part of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Step {
    /// The instruction. A jump from it to a place that is not after it spends a step.
    pub from: i32,
    /// Where the interpreter goes on when the code leaves here.
    pub leave: i32,
    pub op: Op,
}

/// A loop: all the instructions on a way from its start back to it that compiled code can do. Or,
/// with [Region::function], all of a function. Places are counted from its start, which is 0.
#[derive(Clone, Debug, Default)]
pub struct Region {
    /// The last is a jump.
    pub steps: Vec<Step>,
    /// Where in `steps` each place is that a jump goes to. One that is not here is outside.
    pub labels: Vec<(i32, u32)>,
    /// How many of the frame's slots it uses, from the first.
    pub slots: u32,
    /// The cells of the module's variables it uses. Where they are is the program's affair, so
    /// the code gets them when it runs, and [Region::key] does not have them.
    pub globals: Vec<u32>,
    /// Its property sites, likewise.
    pub sites: Vec<u32>,
    /// What a call of it does to its frame, when it is a function.
    pub function: Option<Frame>,
    /// The places it is entered at beside its start, in order.
    pub entries: Vec<i32>,
    /// Those of them that only [enter_everywhere] asks for, in order: the interpreter has no
    /// `Insn::Loop` there.
    pub quiet: Vec<i32>,
    /// The slots of its calls' arguments, and where its `Switch`es go.
    pub lists: Vec<u16>,
    pub switches: Vec<Cases>,
    /// What it names that has another number each time the program's files are loaded: strings,
    /// functions and tables. As with `globals`, the code gets them when it runs.
    pub values: Vec<u64>,
    /// For the second compiler: what it takes for granted. Code made with it is of this run
    /// alone, and its [Region::key] does not tell it from other code.
    pub guesses: Option<Box<Guesses>>,
    /// For the second compiler: the one loop, from and to, that the code is of; it leaves for the
    /// rest of the function, which may be long and says nothing of the loop. The steps are all
    /// of the function's still, for what is read after it.
    pub only: Option<(i32, i32)>,
}

impl Region {
    /// The instruction of the last jump back to `head`, which ends its loop.
    pub fn loop_end(&self, head: i32) -> Option<i32> {
        self.steps.iter().filter(|step| step.from >= head && step.op.targets().any(|to| to == head)).map(|step| step.from).max()
    }

    /// Where a running function may go over into the second compiler's code: the places that jumps
    /// back go to, which are entries already, by their number in [Region::entries]. Not those
    /// after which `this` or the function itself is still read: a call hands them to the code.
    pub fn heads(&self) -> Vec<(usize, i32)> {
        let late = |place: i32| self.steps.iter().any(|step| step.from >= place && matches!(step.op, Op::This { .. } | Op::Callee { .. }));
        // Not where the function begins: calls get its code by that place, and take it from its start.
        self.entries.iter().copied().enumerate().filter(|&(_, place)| place != 0 && self.written(place) && self.loop_end(place).is_some() && !late(place)).collect()
    }

    /// Whether the code of `place` is to be written: all is, or one loop ([Region::only]).
    pub fn written(&self, place: i32) -> bool {
        self.only.is_none_or(|(first, last)| (first..=last).contains(&place))
    }
}

/// A function's frame: its parameters, then the variables a call clears, the captured ones first.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub params: u32,
    pub captures: u32,
    pub cleared: u32,
    /// All of it.
    pub slots: u32,
    /// The last parameter says how many arguments there are.
    pub counting: bool,
}

/// Where a `Switch` goes for a number, and for all else.
#[derive(Clone, Debug)]
pub struct Cases {
    pub cases: Vec<(i32, i32)>,
    pub default: i32,
}

/// What a value is, as far as code can be made for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A number in its integer form.
    Int,
    /// Any other number.
    Float,
    Bool,
    Other,
}

impl Kind {
    /// The kind of what is of one or the other: a number is the same value in both forms.
    pub fn or(self, other: Self) -> Self {
        match (self, other) {
            _ if self == other => self,
            (Self::Int | Self::Float, Self::Int | Self::Float) => Self::Float,
            _ => Self::Other,
        }
    }

    pub fn of(bits: u64) -> Self {
        match bits {
            bits::FALSE | bits::TRUE => Self::Bool,
            _ if bits >> bits::INT_SHIFT == bits::INT_TOP => Self::Int,
            _ if bits <= bits::NUM_MAX => Self::Float,
            _ => Self::Other,
        }
    }
}

/// What is known of a loop that is hot.
pub struct Seen {
    /// What each of the region's slots had, from the first, when it was about to go round again.
    pub slots: Vec<Kind>,
    /// What each of its steps that reads the heap would find there now, as far as that is known.
    pub found: Vec<Option<Kind>>,
    /// The typed array that each step reads or writes now, or asks the length of: what it has.
    pub typed: Vec<Option<ElementKind>>,
    /// Code was made for it before, and left too often: what that took for granted was wrong.
    pub again: bool,
}

/// The most instructions of a loop, and of a function that is compiled while the program runs.
const MOST: usize = 2000;
/// The most of any function: the rest of one with more is done one instruction at a time. What makes
/// the code has no room for many more.
const MOST_OF_ALL: usize = 1 << 14;

impl Region {
    /// It as bytes: regions with the same ones are the same code.
    pub fn key(&self) -> Vec<u8> {
        let mut key = Vec::with_capacity(self.steps.len() * 56);
        for step in &self.steps {
            key.extend_from_slice(&step.from.to_le_bytes());
            key.extend_from_slice(&step.leave.to_le_bytes());
            key.extend(step.op.words().into_iter().flat_map(u64::to_le_bytes));
        }
        if let Some(Frame { params, captures, cleared, slots, counting }) = self.function {
            let mut words = vec![params, captures, cleared, slots, counting.into(), self.entries.len() as u32, self.lists.len() as u32];
            // Where each kind of its constants begins.
            words.extend([self.sites.len(), self.globals.len(), self.values.len()].map(|len| len as u32));
            words.extend(self.entries.iter().map(|&place| place as u32));
            words.extend(self.lists.iter().map(|&slot| u32::from(slot)));
            for table in &self.switches {
                words.extend([table.default as u32, table.cases.len() as u32]);
                words.extend(table.cases.iter().flat_map(|&(value, to)| [value as u32, to as u32]));
            }
            key.extend(words.into_iter().flat_map(u32::to_le_bytes));
        }
        key
    }

    /// The loop that starts at `start`, if there is one that code can go round in. `sites`: the
    /// program's, with those of code loaded since.
    fn of(program: &Program, sites: &[Site], start: usize) -> Option<Self> {
        let mut found: BTreeMap<usize, Vec<Step>> = BTreeMap::new();
        let mut before: FastMap<usize, Vec<usize>> = FastMap::default();
        let mut next = vec![start];
        while let Some(pc) = next.pop() {
            if found.contains_key(&pc) {
                continue;
            }
            let Some(steps) = steps(program, pc, start, &mut Names::new(sites)) else { continue };
            for to in after(&steps, pc, start) {
                before.entry(to).or_default().push(pc);
                next.push(to);
            }
            found.insert(pc, steps);
            if found.len() > MOST {
                return None;
            }
        }
        // Only what leads back to the start.
        let mut kept = BTreeSet::new();
        let mut next = before.get(&start)?.clone();
        while let Some(pc) = next.pop() {
            if kept.insert(pc) {
                next.extend(before.get(&pc).into_iter().flatten());
            }
        }
        Self::laid_out(program, sites, &kept, start)
    }

    /// The region of the instructions at `kept`.
    fn laid_out(program: &Program, sites: &[Site], kept: &BTreeSet<usize>, start: usize) -> Option<Self> {
        let mut all: Vec<Step> = Vec::new();
        let mut places = BTreeMap::new();
        let mut names = Names::new(sites);
        for &pc in kept {
            let from = place(pc, start);
            places.insert(from, all.len() as u32);
            all.extend(steps(program, pc, start, &mut names)?);
            if !all.last()?.op.ends() && !kept.contains(&(pc + 1)) {
                all.push(Step { from, leave: from + 1, op: Op::Jump { to: from + 1 } });
            }
        }
        let steps = all;
        let mut targets: BTreeSet<i32> = steps.iter().flat_map(|step| step.op.targets()).collect();
        targets.insert(0);
        let labels = targets.into_iter().filter_map(|to| Some((to, *places.get(&to)?))).collect();
        let slots = steps.iter().flat_map(|step| step.op.sources().chain(step.op.dst())).max().map_or(0, |slot| u32::from(slot) + 1);
        Some(Self { steps, labels, slots, globals: names.globals, sites: names.used, ..Self::default() })
    }
}

/// What a region's steps name by their order in it.
struct Names<'a> {
    sites: &'a [Site],
    globals: Vec<u32>,
    used: Vec<u32>,
    /// Of a whole function, which has more instructions than a loop.
    whole: bool,
    lists: Vec<u16>,
    switches: Vec<Cases>,
    values: Vec<u64>,
    /// Where `values`, `globals` and `used` have what, once they are long.
    places: [FastMap<u64, u32>; 3],
}

impl<'a> Names<'a> {
    fn new(sites: &'a [Site]) -> Self {
        Self { sites, globals: Vec::new(), used: Vec::new(), whole: false, lists: Vec::new(), switches: Vec::new(), values: Vec::new(), places: Default::default() }
    }

    fn whole(sites: &'a [Site]) -> Self {
        Self { whole: true, ..Self::new(sites) }
    }

    fn value(&mut self, value: u64) -> u32 {
        place_of(&mut self.values, &mut self.places[0], value)
    }

    fn global(&mut self, cell: u32) -> Variable {
        Variable::Global(place_of(&mut self.globals, &mut self.places[1], cell))
    }

    /// The object, the property and the place of site number `site`.
    fn site(&mut self, site: u32) -> Option<(u16, u32, u32)> {
        let found = self.sites.get(site as usize)?;
        Some((found.obj, found.atom, place_of(&mut self.used, &mut self.places[2], site)))
    }
}

/// Where `item` is in `list`, at the end if it was not there. `places` is the list's own, and has
/// the first of it, or all.
fn place_of<T: Copy + Into<u64>>(list: &mut Vec<T>, places: &mut FastMap<u64, u32>, item: T) -> u32 {
    /// As long as this, looking through it is quicker.
    const SHORT: usize = 32;
    let item_bits = item.into();
    let found = if list.len() <= SHORT {
        list.iter().position(|&known| known.into() == item_bits).map(|at| at as u32)
    } else {
        for (at, &known) in list.iter().enumerate().skip(places.len()) {
            places.insert(known.into(), at as u32);
        }
        places.get(&item_bits).copied()
    };
    found.unwrap_or_else(|| {
        list.push(item);
        list.len() as u32 - 1
    })
}

/// `pc` as a place: code is much shorter than an `i32` counts.
fn place(pc: usize, start: usize) -> i32 {
    (pc as isize - start as isize) as i32
}

/// The instructions that may run after the one at `pc`, whose steps are `steps`.
fn after(steps: &[Step], pc: usize, start: usize) -> Vec<usize> {
    let mut all: Vec<usize> = steps.iter().flat_map(|step| step.op.targets()).map(|to| start.wrapping_add_signed(to as isize)).collect();
    if steps.last().is_some_and(|step| !step.op.ends()) {
        all.push(pc + 1);
    }
    all.dedup();
    all
}

/// The instruction at `pc` as steps of the region from `start`; `None` for one that compiled
/// code leaves to the interpreter.
fn steps(program: &Program, pc: usize, start: usize, names: &mut Names) -> Option<Vec<Step>> {
    use Operand::{Int, Slot};
    use orders::{EQUAL, GREATER, LESS, LOOSE, STRICT};
    let from = place(pc, start);
    let same = if names.whole { EQUAL | STRICT } else { EQUAL };
    let to = |offset: i16| place(target(pc, offset.into()), start);
    let on = from + 1;
    let arith = |op, dst, a, b| Op::Arith { op, dst, a: Slot(a), b };
    let bitwise = |op, dst, a, b| Op::Bitwise { op, dst, a: Slot(a), b: Slot(b) };
    let order = |orders, dst, a, b| Op::Order { orders, dst, a: Slot(a), b: Slot(b) };
    let unless = |orders, a, b, target| Op::JumpOrder { orders, a: Slot(a), b: Slot(b), yes: on, no: to(target) };
    // A test and a jump that are one with it stand after it as they are.
    let op = match program.insn(pc)?.plain() {
        Insn::Undef { dst } => Op::Const { dst, bits: bits::UNDEFINED },
        Insn::Null { dst } => Op::Const { dst, bits: bits::NULL },
        Insn::Bool { dst, value } => Op::Const { dst, bits: Val::bool(value).raw_bits() },
        Insn::Num { dst, value } => Op::Const { dst, bits: Val::num(*program.nums.get(value as usize)?).raw_bits() },
        Insn::Int { dst, value } => Op::Const { dst, bits: Val::int(value).raw_bits() },
        Insn::Clear { slot } => Op::Const { dst: slot, bits: bits::UNINIT },
        Insn::Move { dst, src } => Op::Move { dst, src },
        Insn::GetLocal { dst, slot } => Op::Read { dst, src: slot },
        Insn::SetLocal { slot, src } => Op::Write { first: false, dst: slot, src },
        Insn::InitLocal { slot, src } => Op::Write { first: true, dst: slot, src },
        Insn::GetCell { dst, slot } => Op::Load { dst, from: Variable::Captured(slot) },
        Insn::SetCell { slot, src } => Op::Store { first: false, to: Variable::Captured(slot), src },
        Insn::InitCell { slot, src } => Op::Store { first: true, to: Variable::Captured(slot), src },
        Insn::GetGlobal { dst, cell } => Op::Load { dst, from: names.global(cell) },
        Insn::SetGlobal { src, cell } => Op::Store { first: false, to: names.global(cell), src },
        Insn::InitGlobal { src, cell } => Op::Store { first: true, to: names.global(cell), src },
        Insn::GetIndex { dst, obj, key } => Op::Element { dst, array: obj, key },
        Insn::SetIndex { obj, key, src } => Op::SetElement { array: obj, key, src },
        Insn::IterLen { dst, src } => Op::ArrayLength { dst, array: src },
        Insn::GetProp { dst, site } => {
            let (object, atom, site) = names.site(site)?;
            // An array's, as good as always.
            match atom == crate::value::LENGTH {
                // Of an array or a string, or a property like any other.
                true if names.whole => Op::Length { dst, object, site },
                true => Op::ArrayLength { dst, array: object },
                false => Op::Property { dst, object, site },
            }
        }
        Insn::SetProp { src, site } => {
            let (object, _, site) = names.site(site)?;
            Op::SetProperty { object, site, src }
        }
        // The next instruction leaves the loop; the one after makes the pass in steps, for all
        // that is left to the interpreter here.
        Insn::ArrayNext { dst, obj, key } if dst != obj && dst != key && obj != key => {
            let leave = from + 2;
            // In a whole function what is not an array goes there in code: the instruction
            // after next may well go round for the rest of the loop.
            let other = names.whole.then_some(leave);
            return Some(vec![
                Step { from, leave, op: Op::Within { array: obj, key, end: on, other } },
                Step { from, leave, op: Op::Element { dst, array: obj, key } },
                Step { from, leave, op: arith(Arith::Step, key, key, Int(1)) },
                Step { from, leave, op: Op::Jump { to: from + 3 } },
            ]);
        }
        Insn::Add { dst, a, b } | Insn::AddNum { dst, a, b } => arith(Arith::Add, dst, a, Slot(b)),
        Insn::Sub { dst, a, b } | Insn::SubNum { dst, a, b } => arith(Arith::Sub, dst, a, Slot(b)),
        Insn::Mul { dst, a, b } | Insn::MulNum { dst, a, b } => arith(Arith::Mul, dst, a, Slot(b)),
        Insn::Div { dst, a, b } | Insn::DivNum { dst, a, b } => arith(Arith::Div, dst, a, Slot(b)),
        Insn::Rem { dst, a, b } | Insn::RemNum { dst, a, b } => arith(Arith::Rem, dst, a, Slot(b)),
        Insn::Pow { dst, a, b } => arith(Arith::Pow, dst, a, Slot(b)),
        Insn::AddImm { dst, a, imm, .. } => arith(Arith::Add, dst, a, Int(imm.into())),
        Insn::SubImm { dst, a, imm, .. } => arith(Arith::Sub, dst, a, Int(imm.into())),
        Insn::MulImm { dst, a, imm, .. } => arith(Arith::Mul, dst, a, Int(imm.into())),
        Insn::RemImm { dst, a, imm, .. } => arith(Arith::Rem, dst, a, Int(imm.into())),
        Insn::Inc { dst, src } => arith(Arith::Step, dst, src, Int(1)),
        Insn::Dec { dst, src } => arith(Arith::Sub, dst, src, Int(1)),
        Insn::Neg { dst, src } | Insn::NegNum { dst, src } => Op::Negate { dst, src },
        Insn::ToNumber { dst, src } | Insn::ToNumeric { dst, src } => Op::Number { dst, src },
        Insn::BitAnd { dst, a, b } => bitwise(Bitwise::And, dst, a, b),
        Insn::BitOr { dst, a, b } => bitwise(Bitwise::Or, dst, a, b),
        Insn::BitXor { dst, a, b } => bitwise(Bitwise::Xor, dst, a, b),
        Insn::Shl { dst, a, b } => bitwise(Bitwise::Shl, dst, a, b),
        Insn::Shr { dst, a, b } => bitwise(Bitwise::Shr, dst, a, b),
        Insn::UShr { dst, a, b } => bitwise(Bitwise::UShr, dst, a, b),
        Insn::BitNot { dst, src } => Op::Bitwise { op: Bitwise::Xor, dst, a: Slot(src), b: Int(-1) },
        Insn::Less { dst, a, b } | Insn::LessNum { dst, a, b } => order(LESS, dst, a, b),
        Insn::LessEq { dst, a, b } | Insn::LessEqNum { dst, a, b } => order(LESS | EQUAL, dst, a, b),
        Insn::Greater { dst, a, b } => order(GREATER, dst, a, b),
        Insn::GreaterEq { dst, a, b } => order(GREATER | EQUAL, dst, a, b),
        Insn::StrictEq { dst, a, b } => order(same, dst, a, b),
        Insn::LooseEq { dst, a, b } => order(if names.whole { EQUAL | LOOSE } else { EQUAL }, dst, a, b),
        Insn::StrictEqImm { dst, a, imm } => Op::Order { orders: same, dst, a: Slot(a), b: Int(imm.into()) },
        Insn::Truthy { dst, src } => Op::Truthy { not: false, dst, src },
        Insn::Not { dst, src } => Op::Truthy { not: true, dst, src },
        Insn::Jump { target } => Op::Jump { to: place(target as usize, start) },
        Insn::Branch { cond, on_true, on_false } => Op::JumpTruthy { src: cond, yes: to(on_true), no: to(on_false) },
        Insn::JumpIfNotLess { a, b, target } | Insn::JumpIfNotLessNum { a, b, target } => unless(LESS, a, b, target),
        Insn::JumpIfNotGreater { a, b, target } => unless(GREATER, a, b, target),
        Insn::JumpIfNotStrictEq { a, b, target } => unless(same, a, b, target),
        Insn::JumpIfStrictEq { a, b, target } => Op::JumpOrder { orders: same, a: Slot(a), b: Slot(b), yes: to(target), no: on },
        Insn::JumpIfNotIs { value, test, target } => is(value, test, on, to(target), names.whole)?,
        Insn::JumpIfIs { value, test, target } => is(value, test, to(target), on, names.whole)?,
        Insn::JumpIfOrder { test, a, imm, target } => {
            let (yes, no) = if test & order::FAILS == 0 { (to(target), on) } else { (on, to(target)) };
            let orders = test as u8 & (LESS | EQUAL | GREATER);
            Op::JumpOrder { orders, a: Slot(a), b: Int(order::constant(test, imm)), yes, no }
        }
        Insn::GuardOne { ty: Type::Number, val, on_match, on_other } => Op::JumpNumber { src: val, yes: to(on_match), no: to(on_other) },
        Insn::GuardOne { ty: Type::Value, on_match, .. } => Op::Jump { to: to(on_match) },
        Insn::GuardOne { ty: Type::Boolean, val, on_match, on_other } => Op::JumpIs { src: val, one: bits::FALSE, other: bits::TRUE, yes: to(on_match), no: to(on_other) },
        insn @ (Insn::AddLoop { step, reg, limit, body } | Insn::IncLoop { step, reg, limit, body }) => {
            let sum = if matches!(insn, Insn::IncLoop { .. }) { Arith::Step } else { Arith::Add };
            let latch = Op::JumpOrder { orders: LESS, a: Slot(reg), b: Slot(limit), yes: to(body), no: from + 2 };
            return Some(vec![
                Step { from, leave: from, op: arith(sum, reg, reg, Int(step.into())) },
                // The step is made: the `Jump` after this goes to the test.
                Step { from, leave: on, op: latch },
            ]);
        }
        insn if names.whole => functions::op(program, insn, pc, start, names)?,
        // What scanners do with strings.
        Insn::UnitAt { point, dst, text, at } => Op::UnitAt { point, dst, text, at },
        Insn::ShortStr { units, dst } => Op::Const { dst, bits: Val::short(crate::value::Short::from_padded(units)).raw_bits() },
        Insn::Str { dst, value } => Op::Const { dst, bits: program.string_constant(value)?.raw_bits() },
        // A global of the language, as `Math` is.
        Insn::GetFree { dst, args } => {
            let (_, _, site) = names.site(*program.operands.get(args as usize)?)?;
            Op::Free { dst, site }
        }
        // A method that by its name may be a built-in that code does itself; it is called
        // outright, or read before its arguments and called on what has it. `args`: the site, or
        // the callee and what it is called on; how many arguments; and their slots.
        Insn::CallMethod { dst, args } => {
            let words = program.operands.get(args as usize..)?;
            let (object, atom, site) = names.site(*words.first()?)?;
            // A unit of a string, which the runtime says with no call being made.
            if matches!(atom, CHAR_CODE_AT | CODE_POINT_AT) && words.get(1) == Some(&1) {
                let op = Op::UnitAt { point: atom == CODE_POINT_AT, dst, text: object, at: u16::try_from(*words.get(2)?).ok()? };
                return Some(vec![Step { from, leave: from, op }]);
            }
            let like = Like::named(atom)?;
            if like.common_name() && !is_math(program, names, pc, object) {
                return None;
            }
            math(like, dst, Callee::Method { object, site, like: Some(like) }, words.get(1..)?)?
        }
        Insn::CallThis { dst, args } => {
            let words = program.operands.get(args as usize..)?;
            let callee = u16::try_from(*words.first()?).ok()?;
            let like = named_before(program, names.sites, pc, callee).filter(|like| !like.common_name())?;
            let called = match like.of_view() {
                true => Callee::On { callee, this: u16::try_from(*words.get(1)?).ok()?, like: Some(like) },
                false => Callee::Slot(callee),
            };
            math(like, dst, called, words.get(2..)?)?
        }
        _ => return None,
    };
    Some(vec![Step { from, leave: from, op }])
}

/// Whether `object` is by its name `Math` at `pc`, read into its slot a little before. Only a guess,
/// as [named_before].
fn is_math(program: &Program, names: &Names, pc: usize, object: u16) -> bool {
    (pc.saturating_sub(BACK)..pc).rev().find_map(|before| match program.insn(before)?.plain() {
        Insn::GetFree { dst, args } if dst == object => {
            let site = names.sites.get(*program.operands.get(args as usize)? as usize)?;
            Some(site.atom == MATH_GLOBAL)
        }
        _ => None,
    }) == Some(true)
}

/// As far back as a call's arguments may be made.
const BACK: usize = 48;

/// [Op::Math] of built-in `like`, when `words`, how many arguments and their slots, are what it
/// takes.
fn math(like: Like, dst: u16, callee: Callee, words: &[u32]) -> Option<Op> {
    let (&count, slots) = words.split_first()?;
    // These two take what is no number.
    if matches!(like, Like::Push | Like::IsArray | Like::Pop) || like.of_string() || !like.takes(count) {
        return None;
    }
    let slot = |at: usize| slots.get(at).and_then(|&slot| u16::try_from(slot).ok());
    let a = slot(0)?;
    let (b, c) = match like {
        Like::Get(_) => (a, if count == 2 { Some(slot(1)?) } else { None }),
        Like::Set(_) => (slot(1)?, if count == 3 { Some(slot(2)?) } else { None }),
        _ => (if count == 2 { slot(1)? } else { a }, None),
    };
    Some(Op::Math { like, dst, callee, a, b, c })
}

/// The built-in that by its name `callee` may be, which the call at `pc` reads from there: by the
/// property read into it a little before. Only a guess: code looks at what it calls.
fn named_before(program: &Program, sites: &[Site], pc: usize, callee: u16) -> Option<Like> {
    (pc.saturating_sub(BACK)..pc).rev().find_map(|before| match program.insn(before)?.plain() {
        Insn::GetProp { dst, site } if dst == callee => Some(Like::named(sites.get(site as usize)?.atom)),
        _ => None,
    })?
}

/// Goes to `yes` when `value` passes `test` (see [crate::immediate]).
fn is(value: u16, test: u16, yes: i32, no: i32, whole: bool) -> Option<Op> {
    let equal = if whole { orders::EQUAL | orders::STRICT } else { orders::EQUAL };
    Some(match (crate::immediate::number(test), crate::immediate::values(test)) {
        (Some(int), _) => Op::JumpOrder { orders: equal, a: Operand::Slot(value), b: Operand::Int(int), yes, no },
        (_, Some([one, other])) => Op::JumpIs { src: value, one: one.raw_bits(), other: other.raw_bits(), yes, no },
        _ if whole => Op::JumpTest { src: value, test, yes, no },
        _ => return None,
    })
}

/// What compiled code works on.
#[repr(C)]
pub struct Context {
    /// The frame's slots: [Region::slots] of them at least.
    pub frame: *mut u64,
    /// The steps left, which it takes from.
    pub steps: u64,
    /// The cells of captured variables, the module's first, and how many there are.
    pub cells: *mut u64,
    pub cell_count: u64,
    /// The region's [Region::globals].
    pub globals: *const u32,
    /// The heap's records of arrays and objects, and the values of both (see [layout]). A value
    /// that is one of them has the number of its record, and a record places within the values.
    pub arrays: *mut u8,
    pub objects: *mut u8,
    pub values: *mut u64,
    /// The property sites, and the region's [Region::sites], all of them among these.
    pub sites: *const u8,
    pub site_numbers: *const u32,
    /// Not 0 when a prototype has elements: a new one of an array may then be a setter's.
    pub inherited: u64,
    // Only for whole functions, which leave with their frame in `frame` and its size in `slots`:
    pub slots: u64,
    /// All registers, and where the last frame may end.
    pub regs: *mut u64,
    pub last_top: *mut u64,
    /// The records of the calls under way, how many there are, and how many there can be.
    pub frames: *mut u8,
    pub depth: u64,
    pub deepest: u64,
    /// What the function being called is called on, and itself.
    pub this: *mut u64,
    pub callee: *mut u64,
    /// For [Op::Mode].
    pub mode: *mut u64,
    /// The generators whose code was called for a `for...of`, and is running: how many, and what
    /// each interrupted. Their stacks are still their own (see [Visit]).
    pub visiting: u64,
    pub visits: *mut u8,
    /// The code of the one entered last, as a call of it takes them: itself, its frame, where it
    /// goes on, its constants, and the way in.
    pub entered: [u64; 5],
    /// How many calls there can be at most, and how many there are below this stack's.
    pub most: u64,
    pub below: u64,
    /// The functions called lately.
    pub targets: *const u8,
    /// By [Like]: the built-in that it is, once that was called; no value before.
    pub likes: *const u64,
    /// By instruction.
    pub ways: *const Way,
    /// The cells that closures captured.
    pub captured: *const u32,
    pub chains: *const u8,
    /// The tables all sites share, of reads and of writes (see [layout::SHARED_AT]).
    pub shared: *const u8,
    pub written: *const u8,
    /// Not 0 when the next call is a construction.
    pub constructing: u64,
    /// For the function being called: how many arguments it is given, and in the high half where
    /// its captured cells are.
    pub called_with: u64,
    /// The `try`s under way.
    pub handlers: *mut u8,
    /// What to call instead: a function, on what, and with how many arguments.
    pub again: [u64; 3],
    /// The code that all functions share.
    pub stubs: *const *const u8,
    pub site_count: u64,
    /// Not 0 when what was made last has a collection due.
    pub due: u64,
    /// The constructor that is still to be called for the object made last, or
    /// [bits::UNDEFINED].
    pub constructor: u64,
    pub heap: *mut u8,
    pub vm: *mut u8,
    pub limits: *const u8,
    /// Where the registers were, when they or something else that code reads moved while it ran:
    /// [Context::frame] is among those.
    pub moved: *mut u64,
    pub program: *const u8,
    pub helpers: *const Helpers,
    /// The program's string constants (see [layout::STR]).
    pub strs: *const u8,
    /// Which heap this is, and since when: [Guesses::world].
    pub world: u64,
    /// The address on the thread's stack from which on code calls no code.
    pub lowest: u64,
    /// By view, where its elements are (see [layout::VIEW]); it stays there.
    pub views: *const u8,
    /// Of code of the second compiler that left inside a function put in it: one more than the
    /// instruction it begins at; else 0.
    pub guesser: u64,
    /// The ready objects: how many, as a `u32`, and their numbers, the last to be taken
    /// first. And by object, its state. Both stay where they are.
    pub ready: *mut u32,
    pub states: *mut u8,
    /// By place, what `new` may do with a ready object (see [layout::stored]); it stays there.
    pub stored: *const u8,
}

impl Context {
    const NONE: Self = {
        // SAFETY: numbers, and pointers that may be null.
        unsafe { std::mem::zeroed() }
    };
}

/// Compiled code. It gives what [leaves] or [refuels] made.
///
/// The C calling convention, which code generators and every platform have; the handlers' own
/// is not stable.
pub type Entry = unsafe extern "C" fn(*mut Context) -> u64;

/// Not a place: the code left at an instruction.
const AT: i32 = i32::MIN;

/// What compiled code gives when the interpreter goes on at `to`.
pub fn leaves(to: i32) -> u64 {
    refuels(to, AT)
}

/// What it gives when the jump at `from` to `to` found no step left.
pub fn refuels(to: i32, from: i32) -> u64 {
    u64::from(from as u32) << 32 | u64::from(to as u32)
}

/// How compiled code left, in instructions.
pub(crate) enum Left {
    At(usize),
    NoSteps { from: usize, to: usize },
}

/// A region's code.
pub struct Native {
    entry: Enters,
    /// What keeps it in memory.
    _code: Box<dyn Any + Send>,
}

enum Enters {
    Loop(Entry),
    /// The code that functions share, the first of which is a [Shim], and the function's.
    Function(*const *const u8, *const u8),
}

impl Native {
    /// # Safety
    ///
    /// `entry` is code for the region it is given for, as [Step] and [Op] say what that does. It
    /// touches what [Context] has and nothing else, and stays while `code` does.
    pub unsafe fn new(entry: Entry, code: Box<dyn Any + Send>) -> Self {
        Self { entry: Enters::Loop(entry), _code: code }
    }

    /// # Safety
    ///
    /// `body` is code for a region that is a function, as [Native::new] says, and `stubs` the codes
    /// that it goes to by their numbers, of which the first is a [Shim]. All stay while `code`
    /// does.
    pub unsafe fn of_function(stubs: *const *const u8, body: *const u8, code: Box<dyn Any + Send>) -> Self {
        Self { entry: Enters::Function(stubs, body), _code: code }
    }

    fn function(&self) -> Option<(*const *const u8, *const u8)> {
        match self.entry {
            Enters::Function(stubs, body) => Some((stubs, body)),
            Enters::Loop(_) => None,
        }
    }
}

/// Makes regions into code.
pub trait Compiler {
    /// `None` when it cannot: the interpreter goes on with the loop, and does not ask again.
    fn compile(&mut self, region: &Region, seen: &Seen) -> Option<Native>;

    /// The code made ahead of time for a function, if there is any.
    fn ahead(&mut self, region: &Region) -> Option<Native>;

    /// Whether there may be any.
    fn has_ahead(&self) -> bool;

    /// When the code made ahead of time has that of Vela's own library: which functions of the base
    /// it was made for, a bit each by their number. The rest were left out, and do not run.
    fn library(&self) -> Option<&[u8]> {
        None
    }

    /// Asks for the code of a function, which [Compiler::finished] gives some time later; with
    /// `now` the next time.
    fn ask(&mut self, asked: Asked, region: Region, now: bool);

    /// One that was asked for: without code when it cannot be made.
    fn finished(&mut self) -> Option<(Asked, Region, Option<Native>)>;
}

/// When loops are compiled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum When {
    /// Once they are hot.
    #[default]
    Hot,
    /// Within a few times round, and their code leaves as soon again: for tests, which then pass
    /// through every way in and out.
    Always,
    /// Every function before it first runs, and none of their code is given up: for a program that
    /// runs without the dispatch loop ([only]). `strict`: the process ends where it would need it.
    Only { strict: bool },
}

impl When {
    pub(crate) fn is_only(self) -> bool {
        matches!(self, When::Only { .. })
    }
}

/// The compiler of a [Vm], and when it is asked.
pub(crate) struct Tier {
    pub compiler: Box<dyn Compiler>,
    pub when: When,
    /// The steps that were left when a loop was last looked at.
    seen: u64,
    /// The same, when functions were.
    sampled: u64,
    /// The functions made whose program was not running since.
    ready: Vec<(Asked, Region, Option<Native>)>,
    /// With [When::Only], what the dispatch loop was needed for.
    falls: only::Falls,
}

impl Tier {
    pub(crate) fn new(compiler: Box<dyn Compiler>, when: When) -> Self {
        Self { compiler, when, seen: 0, sampled: 0, ready: Vec::new(), falls: only::Falls::default() }
    }
}

/// The steps that make a loop hot: about a millisecond of a small one.
const HOT: u64 = 100_000;
/// The heat of a loop that is not to be compiled, or that was.
const DECLINED: u64 = u64::MAX;
/// How often code is entered before it is asked whether it is worth it, and how many times
/// round the loop it must then have gone at each entry.
const TRIAL: u32 = 64;
const WORTH: u64 = 8;
/// The most loops of a program with code.
const LOOPS: usize = 1 << 14;

/// A loop with code.
struct Installed {
    entry: Entry,
    _native: Native,
    /// The instruction that `Insn::Loop` stands for.
    original: Insn,
    slots: usize,
    globals: Box<[u32]>,
    sites: Box<[u32]>,
    entered: Cell<u32>,
    rounds: Cell<u64>,
    /// Never given up, whatever it is worth.
    stays: bool,
    /// [Seen::again].
    again: bool,
}

/// How hot a loop is.
#[derive(Default)]
struct Heat {
    steps: u64,
    /// Whether it had code that was given up.
    again: bool,
}

/// The loops of a program that have code, and how hot others are.
#[derive(Default)]
pub(crate) struct Natives {
    installed: OnceCell<Option<Table<Installed>>>,
    heat: RefCell<FastMap<u32, Heat>>,
    functions: functions::Functions,
}

impl Natives {
    /// Runs the code of loop `at`, which starts at `pc`; `None` when it cannot.
    #[inline]
    pub(crate) fn enter(&self, program: &Program, at: u32, pc: usize, frame: &mut [Val], heap: &mut Heap, sites: &[Site], steps: &mut u64) -> Option<Left> {
        let code = &program.code;
        let installed = self.installed.get()?.as_ref()?.get(at as usize)?;
        if frame.len() < installed.slots || installed.sites.iter().any(|&site| site as usize >= sites.len()) {
            return None;
        }
        let cells = heap.cells.all_mut();
        let mut context = Context {
            frame: frame.as_mut_ptr().cast(),
            steps: *steps,
            cells: cells.as_mut_ptr().cast(),
            cell_count: cells.len() as u64,
            globals: installed.globals.as_ptr(),
            arrays: heap.arrays.start_mut().cast(),
            objects: heap.objects.start_mut().cast(),
            values: heap.slots.data.as_mut_ptr().cast(),
            sites: sites.as_ptr().cast(),
            site_numbers: installed.sites.as_ptr(),
            inherited: heap.proto_indices.into(),
            views: heap.buffers.elements_start().cast(),
            // For what a loop asks of the runtime, which only looks.
            heap: (&raw mut *heap).cast(),
            program: (&raw const *program).cast(),
            helpers: &functions::HELPERS,
            // A constant's length is there.
            strs: program.pool().strs.as_ptr().cast(),
            ..Context::NONE
        };
        // SAFETY: `Native::new`'s contract. The frame has the slots, a `Val` is a `u64`, and the
        // frame, the heap and the sites are borrowed for the call. Records of the heap are where
        // its values say, and their values where the records say, as the heap makes and frees
        // both, and `Buffers::elements` where the bytes of the views are. Every value the code
        // writes is a `Val`: one it read, a number, or a constant of the region. The helpers it
        // asks only look at the heap.
        let left = unsafe { (installed.entry)(&mut context) };
        installed.rounds.set(installed.rounds.get() + (*steps - context.steps));
        *steps = context.steps;
        installed.entered.set(installed.entered.get() + 1);
        if installed.entered.get() == TRIAL {
            if installed.rounds.get() < u64::from(TRIAL) * WORTH && !installed.stays {
                code[pc].set(installed.original);
                // Once more, knowing that; then no more.
                let steps = if installed.again { DECLINED } else { 0 };
                self.heat.borrow_mut().insert(pc as u32, Heat { steps, again: true });
            }
            installed.entered.set(0);
            installed.rounds.set(0);
        }
        let (to, from) = (left as u32 as i32, (left >> 32) as u32 as i32);
        let to = pc.wrapping_add_signed(to as isize);
        Some(match from {
            AT => Left::At(to),
            from => Left::NoSteps { from: pc.wrapping_add_signed(from as isize), to },
        })
    }

    fn original(&self, at: u32) -> Option<Insn> {
        if at & ENTRY != 0 {
            return self.functions.original(at & !ENTRY);
        }
        Some(self.installed.get()?.as_ref()?.get(at as usize)?.original)
    }

    /// Adds `more` to the heat of the loop at `pc`: when it is to be compiled now, whether that
    /// is again.
    fn heats(&self, pc: usize, more: u64, enough: u64) -> Option<bool> {
        let mut heat = self.heat.borrow_mut();
        let heat = heat.entry(pc as u32).or_default();
        if heat.steps == DECLINED {
            return None;
        }
        heat.steps = heat.steps.saturating_add(more).min(DECLINED - 1);
        if heat.steps < enough {
            return None;
        }
        // Asked once, unless the code is given up.
        heat.steps = DECLINED;
        Some(heat.again)
    }
}

impl Program {
    /// The instruction at `pc`, also where a loop's code took its place.
    #[inline]
    pub(crate) fn insn(&self, pc: usize) -> Option<Insn> {
        self.real(self.code.get(pc)?.get())
    }

    /// [Program::insn] of a `pc` that is in the code.
    pub(crate) fn known(&self, pc: usize) -> Insn {
        self.insn(pc).expect("a loop's number is one it was given")
    }

    /// The instruction `insn` stands for.
    #[inline(always)]
    pub(crate) fn real(&self, insn: Insn) -> Option<Insn> {
        match insn {
            Insn::Loop { at } => self.natives.original(at),
            insn => Some(insn),
        }
    }

    /// How many of its loops have been given machine code.
    pub fn native_loops(&self) -> usize {
        self.natives.installed.get().and_then(Option::as_ref).map_or(0, |installed| installed.len())
    }

    /// The loops of the program's code that can be compiled, for doing so ahead of time. What of
    /// it was not read or lowered yet is not looked at.
    pub fn regions(&self) -> Vec<Region> {
        self.regions_in(&self.sites, 0..self.filled.get(), 0)
    }

    /// Those of the instructions `code` and the functions from number `first` on.
    fn regions_in(&self, sites: &[Site], code: std::ops::Range<usize>, first: usize) -> Vec<Region> {
        let mut starts = BTreeSet::new();
        for pc in code {
            // The `Jump` a latch falls back on: the loop goes round by the latch.
            if pc > 0 && matches!(self.insn(pc - 1), Some(Insn::AddLoop { .. } | Insn::IncLoop { .. })) {
                continue;
            }
            let Some(steps) = steps(self, pc, pc, &mut Names::new(sites)) else { continue };
            starts.extend(steps.iter().flat_map(|step| step.op.targets()).filter(|&to| to <= 0).map(|to| pc.wrapping_add_signed(to as isize)));
        }
        starts.into_iter().filter_map(|start| Region::of(self, sites, start)).chain(self.function_regions(sites, first)).collect()
    }
}

/// The value that `slot` has when step `at` reads it, as far as can be told with `frame` as it is
/// now: where the step before that writes it reads it from.
fn value_before(heap: &Heap, sites: &[Site], region: &Region, frame: &[Val], at: usize, slot: u16) -> Option<Val> {
    let value = |slot: u16| frame.get(usize::from(slot)).copied();
    let Some(before) = region.steps[..at].iter().rposition(|step| step.op.dst() == Some(slot)) else { return value(slot) };
    let from = |slot| value_before(heap, sites, region, frame, before, slot);
    match region.steps[before].op {
        Op::Move { src, .. } | Op::Read { src, .. } | Op::Write { src, .. } => from(src),
        Op::Load { from: variable, .. } => {
            let cell = match variable {
                Variable::Global(at) => *region.globals.get(at as usize)?,
                Variable::Captured(slot) => from(slot)?.as_cell()?,
            };
            heap.cells.get(cell).copied()
        }
        Op::Property { object, site, .. } => {
            let site = sites.get(*region.sites.get(site as usize)? as usize)?;
            heap.own_cached(from(object)?, site.ic)
        }
        _ => value(slot),
    }
}

/// The kind of the typed array that step `at` is about, when code can be made for it.
fn typed(heap: &Heap, sites: &[Site], region: &Region, frame: &[Val], at: usize) -> Option<ElementKind> {
    let (Op::Element { array, .. } | Op::SetElement { array, .. } | Op::Within { array, .. } | Op::ArrayLength { array, .. }) = region.steps.get(at)?.op else {
        return None;
    };
    let (_, kind) = heap.typed_array(value_before(heap, sites, region, frame, at, array)?)?;
    (!kind.is_bigint() && kind != ElementKind::Float16).then_some(kind)
}

/// What `op` would read from the heap with `frame` as it is now.
fn found(heap: &Heap, sites: &[Site], region: &Region, frame: &[Val], op: Op) -> Option<Kind> {
    let slot = |slot: u16| frame.get(usize::from(slot)).copied();
    let kind = |value: Val| Kind::of(value.raw_bits());
    match op {
        Op::Load { from, .. } => {
            let cell = match from {
                Variable::Global(at) => *region.globals.get(at as usize)?,
                Variable::Captured(at) => slot(at)?.as_cell()?,
            };
            heap.cells.get(cell).copied().map(kind)
        }
        // A few of them: an array that has numbers of both forms has floats.
        Op::Element { array, .. } => {
            let array = slot(array)?;
            (0..8).filter_map(|at| heap.array_element(array, Val::int(at))).map(kind).reduce(Kind::or)
        }
        Op::Property { object, site, .. } => {
            let site = sites.get(*region.sites.get(site as usize)? as usize)?;
            heap.own_cached(slot(object)?, site.ic).map(kind)
        }
        _ => None,
    }
}

impl Vm {
    /// Has `compiler` make code of loops, or with `None` leaves all to the interpreter. Loops
    /// that have code already keep it.
    pub fn set_compiler(&mut self, compiler: Option<Box<dyn Compiler>>, when: When) {
        if when.is_only() {
            enter_everywhere(true);
        }
        self.tier = compiler.map(|compiler| Tier::new(compiler, when));
    }

    /// A backward jump to `pc` has just taken more steps, of which `steps` are left: the loop
    /// there may be hot. `frame`: where the frame is in the registers.
    #[cold]
    #[inline(never)]
    pub(crate) fn warm(&mut self, program: &Program, pc: usize, frame: std::ops::Range<usize>, steps: u64) {
        // With [When::Only] loops are part of their functions' code.
        let Some(tier) = self.tier.as_mut().filter(|tier| !tier.when.is_only()) else { return };
        // All that was spent since, by whatever ran: a loop is met here as often as it is run.
        let left = self.heap.steps.saturating_add(steps);
        let spent = tier.seen.saturating_sub(left);
        tier.seen = left;
        let always = tier.when == When::Always;
        // A loop's own code would stand in the way of the second compiler's.
        if matches!(program.code.get(pc).map(Cell::get), Some(Insn::Loop { at }) if at & ENTRY == 0) || program.natives.functions.comes_in(program, pc) {
            return;
        }
        let Some(again) = program.natives.heats(pc, spent, if always { 0 } else { HOT }) else { return };
        let Some(installed) = program.natives.installed.get_or_init(|| Table::with_room(LOOPS)) else { return };
        let (Some(region), Some(original)) = (Region::of(program, &self.sites, pc), program.insn(pc)) else { return };
        let slots = region.slots as usize;
        let Some(values) = self.regs.get(frame).and_then(|frame| frame.get(..slots)) else { return };
        if installed.room() == 0 {
            return;
        }
        let found = region.steps.iter().map(|step| found(&self.heap, &self.sites, &region, values, step.op)).collect();
        let typed = (0..region.steps.len()).map(|at| typed(&self.heap, &self.sites, &region, values, at)).collect();
        let seen = Seen { slots: values.iter().map(|value| Kind::of(value.raw_bits())).collect(), found, typed, again };
        let Some(native) = tier.compiler.compile(&region, &seen) else { return };
        let Enters::Loop(entry) = native.entry else { return };
        let at = installed.len() as u32;
        let (globals, sites) = (region.globals.into(), region.sites.into());
        installed.push_all(vec![Installed { entry, _native: native, original, slots, globals, sites, entered: Cell::new(0), rounds: Cell::new(0), stays: always, again }]);
        program.code[pc].set(Insn::Loop { at });
    }
}
