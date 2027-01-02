//! Whole functions as machine code, and the calls between them.
//!
//! Which functions the time goes into is seen where a run takes new steps: the function there and
//! those that called it are counted, so a call counts nothing. One seen a few times is compiled,
//! beside the program.
//!
//! The code keeps every value in the interpreter's frame, and a call makes the same record the
//! interpreter's does ([crate::Frame]) before it jumps to the function's code. So the stack is at
//! all times what the interpreter would have, for traces, errors and collections, and there is
//! nothing of it on the machine's. A function without code, or an instruction there is no code
//! for, is the interpreter's: the code leaves there, and has an entry after it, where the
//! interpreter finds an `Insn::Loop` again.

use super::only::{Did, Place};
use super::steps::{collect, refuel};
use super::*;
use crate::heap::direct::{Direct, Entry};
use crate::heap::plans::{Does, Key, NO_SOURCES};
use crate::heap::targets::Target as Known;
use crate::load::FuncInfo;
use std::ops::Range;
use crate::switch;
use crate::task::TaskState;
use crate::value::V;
use crate::{Host, Limits, RunError};
use vela_ir::AsyncOp;

#[path = "examples.rs"]
mod examples;
pub use examples::{Of, Straight, Found, Guess, Guesses, Hint, Inline, moved};

/// How many registers there are above every frame that code runs in: room for a call's arguments,
/// so that they are put there before anything is asked.
pub const ABOVE: usize = 32;
/// In the number of an `Insn::Loop`: it is the entry of a function's code.
pub(crate) const ENTRY: u32 = 1 << 31;
/// How many calls a generator has room for at least, once its code was called.
pub(super) const CALLS_OF_ONE: usize = 8;
/// How many registers a stack has above a frame that code left often at a call.
pub(super) const ROOM: usize = ABOVE + 256;
/// The same, with [ENTRY]: at a function's first instruction, for when it first runs.
pub(crate) const FIRST: u32 = 1 << 30;
/// How often a function is seen where time goes before it is compiled.
const WARM: u32 = 2;
/// The steps between two looks at where the time goes, at least.
const SPENT: u64 = 4096;
/// How many of the calls that led there are looked at.
const CALLERS: usize = 4;
/// How often code leaves at an instruction before it is made again without that, if it does so
/// at least once in this many steps.
const REFUSED: u32 = 64;
const OFTEN: u64 = 8;
/// How often code leaves at a call before what that calls is compiled as well.
const CALLED: u32 = 16;
/// How often code is made again.
const REMADE: u32 = 6;
/// Of how many entries it is known what they were good for lately, after how often that is looked at, and how
/// many steps are worth one.
const LOOKED_AT: usize = 1 << 12;
const TRIED: u32 = 8;
const EARNS: u64 = 8;
/// How many steps an entry rests that was not, and how often that is twice as long: to some 50 ms, which the few
/// times that it is tried are nothing beside.
const RESTS: u64 = 1 << 18;
const LONGEST: u32 = 4;
/// The most entries of a program.
const ENTRIES: usize = 1 << 20;

/// The code to go on with at an instruction: its address, and in the top 16 bits which of the
/// ways into it. 0 when there is none.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Way {
    pub code: u64,
    /// The function's constants: the slots of its frame, then where its property sites are among
    /// the program's, in bytes, then the cells of its module variables, then its [Region::values].
    pub constants: *const u64,
}

/// The ways into a function's code: by a call, whose frame has the arguments only; at the start,
/// with the frame as the interpreter made it; and then at each of its [Region::entries].
pub mod ways {
    pub const CALL: u64 = 0;
    pub const START: u64 = 1;
    pub const ENTRIES: u64 = 2;
    pub const SHIFT: i64 = 48;
}

/// Calls the code of a function, which has a calling convention of its own: with the frame, the
/// instruction it goes on at, the constants, the way in, the function, what it is called on (both
/// for [ways::CALL] alone) and the code.
pub type Shim = unsafe extern "C" fn(*mut Context, *mut u64, u64, *const u64, u64, u64, u64, *const u8) -> Gave;

/// What a function's code gives: how it left, with the instruction to go on at in the low half;
/// or 0 and the value it returned.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Gave {
    pub how: u64,
    pub value: u64,
}

/// How a function's code left, in the high half beside the instruction to go on at: it could not
/// do that one; it never does; or, from [left::NO_STEPS] on, which jump to it found no step left.
pub mod left {
    /// It did not.
    pub const RETURNED: u64 = 0;
    pub const REFUSED: u64 = 1;
    pub const PLANNED: u64 = 2;
    /// It did the one before, and a collection is due.
    pub const DUE: u64 = 3;
    /// It did part of it, which failed: `Heap::failed`.
    pub const FAILED: u64 = 4;
    /// It is an [Op::Cross].
    pub const CROSSES: u64 = 5;
    /// A guess of the second compiler did not hold before it.
    pub const GUESSED: u64 = 6;
    pub const NO_STEPS: u64 = 7;
    /// All of it, for who called it by [Helpers::step_into]: it yields the value.
    pub const YIELDED: u64 = 1;
}

/// What the code calls. None of these runs JavaScript or collects, but [Helpers::host] and
/// [Helpers::collect].
pub type Helper = extern "C" fn(*mut Context, u64, u64, u64) -> u64;

#[repr(C)]
pub struct Helpers {
    /// The functions of [MATH], numbers in and a number out: they take no context and look at
    /// nothing. The second is for those of two.
    pub math: [extern "C" fn(f64, f64) -> f64; MATH.len()],
    // The first three are what loops ask: they only look, and allocate nothing.
    /// The value that the cache of a name's site (the second says where it is) finds;
    /// [bits::HOLE] when it finds none.
    pub global: Helper,
    /// The length of a typed array whose `length` is the built-in's; [bits::HOLE] for others.
    pub typed_length: Helper,
    /// Which [Like] a function is; [bits::HOLE] when none.
    pub like_of: Helper,
    /// Whether the method of a view that the [Like] of the third is named for is the built-in:
    /// 1, or [bits::HOLE].
    pub view_method: Helper,
    /// The string of the one unit of a string at an index (the second, no value), where that
    /// is a byte's; [bits::HOLE] for all else.
    pub char_of: Helper,
    /// The unit of a string at an index, or with the third the code point; [bits::HOLE] when
    /// the interpreter has to look.
    pub unit_at: Helper,
    /// A string's length, likewise.
    pub length: Helper,
    /// Whether two values are `===`.
    pub same: Helper,
    /// Whether they are `==`; [bits::HOLE] when one is an object to convert.
    pub alike: Helper,
    /// The value of the name a site is for; [bits::HOLE] when that takes more than a look.
    pub free: Helper,
    pub truthy: Helper,
    /// Whether a value passes a test (see [crate::immediate]).
    pub is: Helper,
    /// The property a site is for, of any value; [bits::HOLE] when it takes more than a look.
    pub property: Helper,
    /// The same of a method that is called: where the prelude calls one of an array or a string it
    /// means the built-in, whatever has its name (`Vm::calls_by_name`), and looks up none.
    pub method: Helper,
    /// Writes the third there; 0 when it did not.
    pub set_property: Helper,
    /// Has a function among those called lately: [helpers::FOUND], or [bits::UNINIT] when it
    /// cannot be.
    pub look_up: Helper,
    /// The same; and when it is one of the runtime's, calls it on the second, with the arguments at
    /// the third, whose number is in the top 16 bits: [bits::HOLE] when that failed. For
    /// `f.call(...)` it is [helpers::AGAIN]: what to call instead is in [Context::again], with the
    /// arguments moved to where that has them.
    pub call_other: Helper,
    /// The getter that a site finds for a value; [bits::HOLE] when it finds none.
    pub getter: Helper,
    /// `super(...)` of a class on an object, with the arguments likewise: the function to call, or
    /// [bits::UNDEFINED] when it only stores and is done; [bits::HOLE] when the interpreter has to.
    pub construct_super: Helper,
    /// Makes what the first says ([Make::words], the second in the high half) of the values at
    /// the second, as many as the third; [bits::HOLE] when there is no room.
    pub make: Helper,
    /// The operator the third says ([helpers::BITWISE]) of the first two, which are not both
    /// numbers: `+` of primitives, and the rest of two BigInts; [bits::HOLE] for all else.
    pub operate: Helper,
    /// Whether two BigInts are in one of the orders of the third: 1 or 0, [bits::HOLE] for
    /// other values.
    pub compare: Helper,
    /// `a % b` of numbers; [bits::HOLE] for others.
    pub rest: Helper,
    /// The element of the first at the second, of any value; [bits::HOLE] when JavaScript runs.
    pub element: Helper,
    /// Writes the third there; 0 when it did not.
    pub set_element: Helper,
    /// The object of `new` for the prototype and the class, with the arguments as `built_in`
    /// gets them; [bits::HOLE] when the interpreter has to. [Context::constructor] says whether
    /// the constructor is still to be called.
    pub construct: Helper,
    /// What `new` gives, for what the constructor returned and the object.
    pub constructed: Helper,
    /// `super.key` of a method whose home object is the first; [bits::HOLE] when that takes more
    /// than a look.
    pub super_property: Helper,
    /// By [Ask]: the answer for up to three values, or [bits::HOLE].
    pub asks: [Helper; Ask::COUNT],
    /// Defines the third as the property a site is for; 0 when it did not.
    pub define_property: Helper,
    /// How far the case for a value is, by the program's table at the second.
    pub find_case: Helper,
    /// Begins a `try`: the instruction that catches, with the slot in the bits from 32 on and
    /// whether it throws on in the 48th; the frame; and its slots.
    pub try_enter: Helper,
    /// Ends as many as the first says.
    pub try_exit: Helper,
    /// Whether the first is surely an array to go through by index, or with the second a
    /// string; [bits::HOLE] when that takes more than a look.
    pub plain_array: Helper,
    /// Spreads the last argument of a call.
    pub spread: Helper,
    /// The next of the first, an iterator whose `next` is the second, for the slot at the third:
    /// [helpers::ITEM] when it is there, [helpers::OVER] after the last, and [helpers::STEPS] when the
    /// code at [Context::entered] gives it: 0 when it takes more.
    pub step_into: Helper,
    /// Of that code, which is done; and when it yields, with the instruction it goes on at and the
    /// slot for what it is sent.
    pub step_over: Helper,
    pub step_back: Helper,
    /// `array.push(value)` where there is room: the length, or no value.
    pub push: Helper,
    /// `array.pop()`: the element, or no value for what takes more.
    pub pop: Helper,
    /// It left otherwise: the instruction that called it, the frame and its slots.
    pub step_left: Helper,
    /// For [Op::Runtime]: the place of the operands, the instruction with the slot for the result in
    /// the high half, and the frame. It is done and in its slot for 0, and for [helpers::DUE], where
    /// the code is to leave; [helpers::FAILED]: `Heap::failed`; or nothing is done, and it is the
    /// interpreter's.
    pub native: Helper,
    pub host: Helper,
    pub copy_properties: Helper,
    /// A call that [Helpers::call_other] answered [helpers::BODY]: the instruction after it, the
    /// frame, and the slot for the result in the high half. As [Helpers::native] answers.
    pub body: Helper,
    /// More steps where there are none, and the first says how many of them are still to be spent
    /// for what asks: 0 when the code has to leave for them.
    pub refuel: Helper,
    /// Collects before the instruction that the first says, of the frame at the second: 0 when that
    /// is done, or the code has to leave.
    pub collect: Helper,
}

pub mod helpers {
    /// No value of a program's has these bits: a cell is not one.
    pub const FOUND: u64 = super::super::bits::CELL_TOP << super::super::bits::CELL_SHIFT;
    pub const AGAIN: u64 = FOUND + 1;
    /// The code it called left, and [Context::entered] has how.
    pub const LEFT: u64 = FOUND + 2;
    /// What to call is a function with a native body, which [Helpers::body] calls.
    pub const BODY: u64 = FOUND + 3;
    pub const DUE: u64 = 1;
    pub const FAILED: u64 = 2;
    pub const REFUSED: u64 = 3;
    pub const ITEM: u64 = 1;
    pub const OVER: u64 = 2;
    pub const STEPS: u64 = 3;
    /// What [Helpers::operate] is to do: a [crate::tier::Arith] by its number, or this and a
    /// [crate::tier::Bitwise]'s.
    pub const BITWISE: u64 = 8;
}

pub(super) static HELPERS: Helpers = Helpers { math: math_functions(), global, typed_length, like_of, view_method, char_of, unit_at, length, same, alike, free, truthy, is, property, method, set_property, look_up, call_other, push, pop, getter, construct_super, make, operate, compare, rest, element, set_element, construct, constructed, super_property, asks: ASKS, define_property, find_case, try_enter, try_exit, plain_array, spread, step_into, step_over, step_back, step_left, native, host, copy_properties, body, refuel, collect };

/// In the order of [Ask].
const ASKS: [Helper; Ask::COUNT] =
    [type_of, instance_of, has, private_get, for_in_still, walk_next, walk_item, iterator_method, array_push, array_extend, async_start, async_await, async_resolve, last_result, new_generator, join, step_result, private_set, private_add];

/// The function at `AT` of [MATH], as the interpreter computes it: the bits are the same.
extern "C" fn math<const AT: usize>(x: f64, y: f64) -> f64 {
    match MATH[AT].0 {
        crate::native::id::HYPOT => crate::native::math_of_numbers(crate::native::id::HYPOT, &[Val::num(x), Val::num(y)]).unwrap_or(f64::NAN),
        id => crate::native::math(id, x, y),
    }
}

const fn math_functions() -> [extern "C" fn(f64, f64) -> f64; MATH.len()] {
    [math::<0>, math::<1>, math::<2>, math::<3>, math::<4>, math::<5>, math::<6>, math::<7>, math::<8>, math::<9>, math::<10>, math::<11>, math::<12>, math::<13>, math::<14>, math::<15>, math::<16>, math::<17>, math::<18>, math::<19>, math::<20>, math::<21>]
}

/// # Safety
///
/// `context` is one [Vm::run_native] made, for as long as that runs.
unsafe fn heap<'a>(context: *mut Context) -> &'a mut Heap {
    // SAFETY: the `Vm`'s heap, which nothing else has while compiled code runs.
    unsafe { &mut *(*context).heap.cast::<Heap>() }
}

/// # Safety
///
/// As [heap].
unsafe fn program<'a>(context: *mut Context) -> &'a Program {
    // SAFETY: the running program.
    unsafe { &*(*context).program.cast::<Program>() }
}

extern "C" fn global(context: *mut Context, site: u64, _: u64, _: u64) -> u64 {
    // SAFETY: as in `property`.
    let (heap, site) = unsafe { (heap(context), &*(site as *const Site)) };
    heap.free_cached(Val::UNDEFINED, site.ic).map_or(bits::HOLE, Val::raw_bits)
}

extern "C" fn typed_length(context: *mut Context, value: u64, _: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let heap = unsafe { heap(context) };
    heap.plain_typed_length(Val::from_raw(value)).map_or(bits::HOLE, u64::from)
}

extern "C" fn like_of(context: *mut Context, callee: u64, _: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let heap = unsafe { heap(context) };
    let func = match Val::from_raw(callee).unpack() {
        V::Fn(func) => Some(func),
        V::Closure(index) => heap.closure(index).map(|rec| rec.func),
        _ => None,
    };
    let like = func.and_then(|func| heap.direct(func)).and_then(|entry| crate::heap::targets::like_of(entry.direct));
    like.map_or(bits::HOLE, |like| like.code() as u64)
}

extern "C" fn view_method(context: *mut Context, view: u64, like: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let heap = unsafe { heap(context) };
    if heap.has_plain_method(Val::from_raw(view), like as usize) { 1 } else { bits::HOLE }
}

extern "C" fn char_of(context: *mut Context, text: u64, at: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let (heap, program) = unsafe { (heap(context), program(context)) };
    let V::Str(text) = Val::from_raw(text).unpack() else { return bits::HOLE };
    // One of a byte is its own bits, so this makes nothing.
    let unit = crate::value::units(program.pool(), heap, text).get(at as usize);
    unit.and_then(|unit| crate::value::Short::narrowed(&[unit])).map_or(bits::HOLE, |text| Val::short(text).raw_bits())
}

extern "C" fn unit_at(context: *mut Context, text: u64, at: u64, point: u64) -> u64 {
    // SAFETY: compiled code passes on its context.
    let heap = unsafe { heap(context) };
    let Some(at) = Val::from_raw(at).as_int() else { return bits::HOLE };
    let (text, point) = (Val::from_raw(text), point != 0);
    if let Some(unit) = heap.unit_at_quick(text, at, point) {
        return Val::int(unit.into()).raw_bits();
    }
    // A string that is not of the heap's, or the first time the method is looked for.
    // SAFETY: as above.
    let pool = unsafe { program(context) }.pool();
    heap.unit_at(pool, text, Val::int(at), point).map_or(bits::HOLE, |unit| Val::num_compact(unit).raw_bits())
}

extern "C" fn length(context: *mut Context, text: u64, _: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let (heap, program) = unsafe { (heap(context), program(context)) };
    let text = Val::from_raw(text);
    let len = heap.array_length(text, crate::value::LENGTH).or_else(|| heap.string_length(text, crate::value::LENGTH)).and_then(Val::as_num);
    let len = len.or_else(|| match text.unpack() {
        V::Str(crate::value::S::Const(id)) => Some(program.pool().get(id).len() as f64),
        _ => None,
    });
    // A typed array, which also the `for...of` over one asks: at its end, or with nothing in it, it
    // may be detached, and that one throws.
    let len = len.or_else(|| heap.plain_typed_length(text).filter(|&len| len > 0).map(f64::from));
    len.map_or(bits::HOLE, |len| Val::num_compact(len).raw_bits())
}

extern "C" fn same(context: *mut Context, a: u64, b: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let (heap, program) = unsafe { (heap(context), program(context)) };
    crate::value::strict_eq(program.pool(), heap, Val::from_raw(a), Val::from_raw(b)).into()
}

extern "C" fn alike(context: *mut Context, a: u64, b: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let (heap, program) = unsafe { (heap(context), program(context)) };
    let (a, b) = (Val::from_raw(a), Val::from_raw(b));
    if a.converts() != b.converts() && !a.is_nullish() && !b.is_nullish() {
        return bits::HOLE;
    }
    crate::value::loose_eq(program.pool(), heap, a, b).map_or(bits::HOLE, u64::from)
}

extern "C" fn free(context: *mut Context, site: u64, _: u64, _: u64) -> u64 {
    // SAFETY: as in `property`.
    let (heap, program, site) = unsafe { (heap(context), program(context), &mut *(site as *mut Site)) };
    // Compiled code runs in the main realm.
    let realm = Val::UNDEFINED;
    if let Some(value) = heap.free_cached(realm, site.ic) {
        return value.raw_bits();
    }
    let found = heap.free_ic(program.pool(), realm, site.atom).and_then(|(_, ic)| {
        let value = heap.free_cached(realm, ic)?;
        site.ic = ic;
        Some(value)
    });
    // SAFETY: as in `property`.
    unsafe { made(context, heap) };
    found.map_or(bits::HOLE, Val::raw_bits)
}

extern "C" fn truthy(_: *mut Context, value: u64, _: u64, _: u64) -> u64 {
    Val::from_raw(value).truthy().into()
}

extern "C" fn is(context: *mut Context, value: u64, test: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    crate::immediate::is(unsafe { heap(context) }, test as u16, Val::from_raw(value)).into()
}

extern "C" fn property(context: *mut Context, target: u64, site: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`, and the site is one of the region's, by its address.
    let (heap, site) = unsafe { (heap(context), &mut *(site as *mut Site)) };
    let target = Val::from_raw(target);
    if let Some(value) = heap.value_cached(target, site.ic) {
        return value.raw_bits();
    }
    // Another structure than last time, one that some site met.
    if let Some((value, ic)) = heap.get_shared(target, site.atom) {
        site.ic = ic;
        return value.raw_bits();
    }
    if heap.proxy_id(target).is_some() {
        return bits::HOLE;
    }
    // A getter of the runtime's, as `size` is.
    let getter = heap.getter_cached(target, site.ic).and_then(|getter| match getter.unpack() {
        V::Fn(func) => Some(func),
        V::Closure(index) => heap.closure(index).map(|rec| rec.func),
        _ => None,
    });
    // SAFETY: as in `unit_at`.
    let pool = unsafe { program(context) }.pool();
    if let Some(leaf) = getter.and_then(|func| heap.direct(func)?.leaf) {
        let value = leaf(heap, pool, target, &[]);
        heap.failed = None;
        // SAFETY: the context is the running code's own.
        unsafe { made(context, heap) };
        return if value == Val::UNINIT { bits::HOLE } else { value.raw_bits() };
    }
    let value = if target.is_array() {
        // One with properties of its own has no cache.
        let value = heap.get(pool, target, site.atom).ok();
        // A getter's call: the interpreter finds it again.
        heap.pending = None;
        value
    } else if let Some(ic) = heap.site_ic(pool, target, site.atom) {
        site.ic = ic;
        heap.value_cached(target, ic)
    } else {
        None
    };
    // SAFETY: as above.
    unsafe { made(context, heap) };
    value.map_or(bits::HOLE, Val::raw_bits)
}

extern "C" fn method(context: *mut Context, target: u64, site: u64, _: u64) -> u64 {
    // SAFETY: as in `property`.
    let (heap, site) = unsafe { (heap(context), &mut *(site as *mut Site)) };
    let target = Val::from_raw(target);
    if let Some(value) = heap.value_cached(target, site.ic) {
        return value.raw_bits();
    }
    if let Some((value, ic)) = heap.get_shared(target, site.atom) {
        site.ic = ic;
        return value.raw_bits();
    }
    if heap.proxy_id(target).is_some() {
        return bits::HOLE;
    }
    // SAFETY: as in `unit_at`.
    let pool = unsafe { program(context) }.pool();
    if target.is_function()
        && let Some(ic) = heap.site_ic(pool, target, site.atom)
    {
        site.ic = ic;
    }
    // SAFETY: the context is the running code's own.
    unsafe { made(context, heap) };
    if let Some(value) = heap.value_cached(target, site.ic) {
        return value.raw_bits();
    }
    // A getter that only returns a captured variable, as compilers make for what a module exports.
    let getter = heap.getter_cached(target, site.ic);
    let value = getter.filter(|getter| look_up(context, getter.raw_bits(), 0, 0) == helpers::FOUND).and_then(|getter| heap.returned(heap.targets.find(getter)?));
    value.map_or(bits::HOLE, Val::raw_bits)
}

extern "C" fn set_property(context: *mut Context, target: u64, site: u64, value: u64) -> u64 {
    // SAFETY: as in `property`.
    let (heap, site) = unsafe { (heap(context), &mut *(site as *mut Site)) };
    let (target, value) = (Val::from_raw(target), Val::from_raw(value));
    if heap.set_cached(target, site.ic, value).is_some() {
        return 1;
    }
    let set = if target.is_array() || target.is_function() && heap.proxy_id(target).is_none() {
        // SAFETY: as in `unit_at`.
        let set = heap.set(unsafe { program(context) }.pool(), target, site.atom, value);
        // As in `property`.
        heap.pending = None;
        set.is_ok().then_some(site.ic)
    } else {
        heap.set_shared(target, site.atom, value)
    };
    // SAFETY: the context is the running code's own.
    unsafe { made(context, heap) };
    let Some(ic) = set else { return 0 };
    site.ic = ic;
    1
}

extern "C" fn operate(context: *mut Context, a: u64, b: u64, what: u64) -> u64 {
    use crate::heap::bigint::Arith as Op;
    // A text with a number or another text after it, which is most of what comes here.
    if what == 0 && matches!(Val::from_raw(a).unpack(), V::Str(_)) && matches!(Val::from_raw(b).unpack(), V::Str(_) | V::Num(_)) {
        // SAFETY: as in `unit_at`.
        let (heap, program) = unsafe { (heap(context), program(context)) };
        let value = heap.concat(program.pool(), Val::from_raw(a), Val::from_raw(b));
        // SAFETY: as in `property`.
        unsafe { made(context, heap) };
        return value.map_or(bits::HOLE, Val::raw_bits);
    }
    const BITS: [Op; 6] = [Op::BitAnd, Op::BitOr, Op::BitXor, Op::Shl, Op::Shr, Op::UShr];
    const OPS: [Op; 7] = [Op::Add, Op::Sub, Op::Mul, Op::Div, Op::Rem, Op::Inc, Op::Pow];
    let op = match what.checked_sub(helpers::BITWISE) {
        Some(at) => BITS[at as usize],
        None => OPS[what as usize],
    };
    // SAFETY: as in `unit_at`.
    let (heap, program) = unsafe { (heap(context), program(context)) };
    let (a, b) = (Val::from_raw(a), Val::from_raw(b));
    let big = |value: Val| matches!(value.unpack(), V::BigInt(_));
    let takes = match op {
        Op::Add => !a.converts() && !b.converts(),
        // `++`, whose second is the number 1.
        Op::Inc => big(a),
        _ => big(a) && big(b),
    };
    if !takes {
        return bits::HOLE;
    }
    // What it refuses changes nothing: the interpreter does it again and throws.
    let value = heap.operate(program.pool(), op, a, b);
    // SAFETY: as in `property`.
    unsafe { made(context, heap) };
    value.map_or(bits::HOLE, Val::raw_bits)
}

extern "C" fn compare(context: *mut Context, a: u64, b: u64, orders: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let (heap, program) = unsafe { (heap(context), program(context)) };
    let (a, b) = (Val::from_raw(a), Val::from_raw(b));
    if !matches!((a.unpack(), b.unpack()), (V::BigInt(_), V::BigInt(_))) {
        return bits::HOLE;
    }
    let order = heap.compare_numeric(program.pool(), crate::heap::bigint::Operand::Value(a), crate::heap::bigint::Operand::Value(b));
    let Ok(Some(order)) = order else { return bits::HOLE };
    let order = u64::from(match order {
        std::cmp::Ordering::Less => crate::tier::orders::LESS,
        std::cmp::Ordering::Equal => crate::tier::orders::EQUAL,
        std::cmp::Ordering::Greater => crate::tier::orders::GREATER,
    });
    u64::from(orders & order != 0)
}

extern "C" fn rest(_: *mut Context, a: u64, b: u64, _: u64) -> u64 {
    let numbers = Val::from_raw(a).as_num().zip(Val::from_raw(b).as_num());
    numbers.map_or(bits::HOLE, |(a, b)| Val::num_compact(crate::value::js_rem(a, b)).raw_bits())
}

extern "C" fn element(context: *mut Context, target: u64, key: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let (heap, program) = unsafe { (heap(context), program(context)) };
    let (target, key) = (Val::from_raw(target), Val::from_raw(key));
    let pool = program.pool();
    if let Some(value) = heap.element(target, key).or_else(|| heap.char_fast(pool, target, key)) {
        return value.raw_bits();
    }
    if key.converts() || target.is_nullish() || heap.proxy_id(target).is_some() {
        return bits::HOLE;
    }
    let value = heap.get_index(pool, target, key);
    // A getter's call: the interpreter finds it again.
    if value.is_err() {
        heap.pending = None;
    }
    // SAFETY: as in `property`.
    unsafe { made(context, heap) };
    value.map_or(bits::HOLE, Val::raw_bits)
}

extern "C" fn set_element(context: *mut Context, target: u64, key: u64, value: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let (heap, program) = unsafe { (heap(context), program(context)) };
    let (target, key, value) = (Val::from_raw(target), Val::from_raw(key), Val::from_raw(value));
    let mut set = heap.set_element_fast(target, key, value).is_some();
    if !set && !key.converts() && !target.is_nullish() && heap.proxy_id(target).is_none() {
        set = heap.set_index(program.pool(), target, key, value).is_ok();
        // As in `property`.
        heap.pending = None;
    }
    // SAFETY: as in `property`.
    unsafe { made(context, heap) };
    set.into()
}

/// The arguments at the address in the low 48 bits, as many as the rest says.
///
/// # Safety
///
/// The code put them there, above its frame.
unsafe fn arguments<'a>(args: u64) -> &'a mut [Val] {
    // SAFETY: the caller's.
    unsafe { std::slice::from_raw_parts_mut((args & ((1 << 48) - 1)) as *mut Val, (args >> 48) as usize) }
}

extern "C" fn construct(context: *mut Context, proto: u64, class: u64, args: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let (heap, program) = unsafe { (heap(context), program(context)) };
    let (proto, class) = (Val::from_raw(proto), Val::from_raw(class));
    // SAFETY: the code's own arguments.
    let args = unsafe { arguments(args) };
    let mut new = || {
        if let Some(planned) = heap.new_planned(class, proto, args) {
            return Some(planned);
        }
        let ctor = heap.ctor(program.pool(), class).filter(|ctor| ctor.plain && heap.direct(ctor.func).is_none())?;
        let info = program.funcs.get(program.is_local_func(ctor.func)? as usize)?.get();
        if info.rest || info.forwarding || info.entry == FuncInfo::LATER {
            return None;
        }
        let root = heap.instance_root(proto).or_else(|| heap.instance_root(heap.instance_proto(proto)))?;
        let object = heap.try_new_object_with(root, heap.shapes.widest(root), ctor.func)?;
        // SAFETY: the sites of the running program, which stay as they are for it.
        let sites = unsafe { std::slice::from_raw_parts((*context).sites.cast::<Site>(), (*context).site_count as usize) };
        let done = crate::load::stores(program, heap, sites, info.entry, object, |at| Some(args.get(at).copied().unwrap_or(Val::UNDEFINED)));
        let does = match done {
            Some(()) => crate::load::plan_of(program, sites, info.entry, ctor.func, root),
            // One that only stores fails here until its sites have seen it: asked again.
            None if !crate::load::only_stores(program, info.entry) => Some((Does::Enter { function: ctor.function, func: ctor.func }, NO_SOURCES)),
            None => None,
        };
        if let Some((does, sources)) = does {
            heap.plan(Key::New { class, proto }, root, does, &sources);
        }
        if done.is_none() {
            heap.constructing = Some((object, class));
        }
        Some((object, if done.is_some() { Val::UNDEFINED } else { ctor.function }))
    };
    let new = new();
    // SAFETY: as in `property`.
    unsafe {
        made(context, heap);
        (*context).constructor = new.map_or(Val::UNDEFINED, |(_, ctor)| ctor).raw_bits();
    }
    new.map_or(bits::HOLE, |(object, _)| object.raw_bits())
}

extern "C" fn getter(context: *mut Context, target: u64, site: u64, _: u64) -> u64 {
    // SAFETY: as in `property`.
    let (heap, site) = unsafe { (heap(context), &mut *(site as *mut Site)) };
    let target = Val::from_raw(target);
    let mut getter = heap.getter_cached(target, site.ic);
    if getter.is_none() && heap.value_cached(target, site.ic).is_none() && heap.proxy_id(target).is_none() {
        // Another structure than last time.
        // SAFETY: as in `unit_at`.
        let pool = unsafe { program(context) }.pool();
        if let Some(ic) = heap.site_ic(pool, target, site.atom) {
            site.ic = ic;
            getter = heap.getter_cached(target, ic);
        }
        // SAFETY: the context is the running code's own.
        unsafe { made(context, heap) };
    }
    let Some(getter) = getter.filter(|getter| getter.is_function()) else { return bits::HOLE };
    // One with properties of its own may be the host's.
    match getter.unpack() {
        V::Closure(index) if heap.closure(index).is_none_or(|rec| rec.props != crate::heap::NO_OBJECT) => bits::HOLE,
        _ => getter.raw_bits(),
    }
}

extern "C" fn construct_super(context: *mut Context, class: u64, this: u64, args: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let (heap, program) = unsafe { (heap(context), program(context)) };
    let (class, this) = (Val::from_raw(class), Val::from_raw(this));
    let mut call = || {
        // The object that `new` made is `this`: nothing else is to be armed.
        heap.constructing.filter(|&(object, _)| object == this && !heap.construct_call)?;
        // SAFETY: as in `construct`.
        let args = unsafe { arguments(args) };
        if heap.super_planned(class, this, args).is_some() {
            return Some(Val::UNDEFINED);
        }
        let shape = heap.shape_of(this)?;
        let ctor = heap.ctor(program.pool(), class).filter(|ctor| class.as_object().is_some() && ctor.plain && heap.direct(ctor.func).is_none())?;
        let info = program.funcs.get(program.is_local_func(ctor.func)? as usize)?.get();
        if info.rest || info.forwarding || info.entry == FuncInfo::LATER {
            return None;
        }
        // SAFETY: as in `construct`.
        let sites = unsafe { std::slice::from_raw_parts((*context).sites.cast::<Site>(), (*context).site_count as usize) };
        let done = crate::load::stores(program, heap, sites, info.entry, this, |at| Some(args.get(at).copied().unwrap_or(Val::UNDEFINED)));
        if done.is_some()
            && let Some((does, sources)) = crate::load::plan_of(program, sites, info.entry, ctor.func, shape)
        {
            heap.plan(Key::Super { class, shape }, shape, does, &sources);
        }
        Some(if done.is_some() { Val::UNDEFINED } else { ctor.function })
    };
    let call = call();
    // SAFETY: as in `property`.
    unsafe { made(context, heap) };
    call.map_or(bits::HOLE, Val::raw_bits)
}

extern "C" fn constructed(context: *mut Context, value: u64, object: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let heap = unsafe { heap(context) };
    heap.constructing = None;
    heap.construct_call = false;
    if Val::from_raw(value).converts() { value } else { object }
}

extern "C" fn super_property(context: *mut Context, home: u64, key: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let heap = unsafe { heap(context) };
    heap.quick_super_get(Val::from_raw(home), Val::from_raw(key)).map_or(bits::HOLE, Val::raw_bits)
}

extern "C" fn type_of(context: *mut Context, value: u64, _: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let name = crate::immediate::type_of(unsafe { heap(context) }, Val::from_raw(value)) as u32;
    Val::str(crate::value::TYPE_NAME_IDS + name).raw_bits()
}

extern "C" fn instance_of(context: *mut Context, value: u64, class: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let (heap, program) = unsafe { (heap(context), program(context)) };
    let found = heap.instance_of(program.pool(), Val::from_raw(value), Val::from_raw(class));
    // A call of `Symbol.hasInstance`: the interpreter finds it again.
    if found.is_err() {
        heap.pending = None;
    }
    // SAFETY: as in `property`.
    unsafe { made(context, heap) };
    found.map_or(bits::HOLE, |found| Val::bool(found).raw_bits())
}

extern "C" fn has(context: *mut Context, key: u64, target: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let heap = unsafe { heap(context) };
    let (key, target) = (Val::from_raw(key), Val::from_raw(target));
    heap.has_index(target, key).or_else(|| heap.quick_has(target, key)).map_or(bits::HOLE, |found| Val::bool(found).raw_bits())
}

extern "C" fn private_get(context: *mut Context, target: u64, key: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    unsafe { heap(context) }.symbol_cached(Val::from_raw(target), Val::from_raw(key)).map_or(bits::HOLE, Val::raw_bits)
}

extern "C" fn for_in_still(context: *mut Context, target: u64, name: u64, deletions: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let (heap, program) = unsafe { (heap(context), program(context)) };
    let (target, name, deletions) = (Val::from_raw(target), Val::from_raw(name), Val::from_raw(deletions));
    if heap.for_in_still_fast(target, deletions) {
        return bits::TRUE;
    }
    let Some(deletions) = deletions.as_num() else { return bits::HOLE };
    let still = heap.for_in_still(program.pool(), target, name, deletions);
    // A trap's call: the interpreter finds it again.
    if still.is_err() {
        heap.pending = None;
    }
    // SAFETY: as in `property`.
    unsafe { made(context, heap) };
    still.map_or(bits::HOLE, |still| Val::bool(still).raw_bits())
}

extern "C" fn walk_next(context: *mut Context, store: u64, at: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    unsafe { heap(context) }.walk_next(Val::from_raw(store), Val::from_raw(at)).map_or(bits::HOLE, Val::raw_bits)
}

extern "C" fn walk_item(context: *mut Context, store: u64, next: u64, pair: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let heap = unsafe { heap(context) };
    let item = heap.walked_item(Val::from_raw(store), Val::from_raw(next), Val::from_raw(pair));
    // SAFETY: as in `property`.
    unsafe { made(context, heap) };
    item.ok().flatten().map_or(bits::HOLE, Val::raw_bits)
}

extern "C" fn iterator_method(context: *mut Context, value: u64, _: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let heap = unsafe { heap(context) };
    let method = heap.iterator_method(Val::from_raw(value));
    // SAFETY: as in `property`.
    unsafe { made(context, heap) };
    method.raw_bits()
}

extern "C" fn array_push(context: *mut Context, array: u64, value: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let heap = unsafe { heap(context) };
    let (target, value) = (Val::from_raw(array), Val::from_raw(value));
    let pushed = heap.push_fast(target, value).is_some() || heap.append_elements(target, &[value]).is_ok();
    // SAFETY: as in `property`.
    unsafe { made(context, heap) };
    if pushed { array } else { bits::HOLE }
}

/// The step of an async function, where that runs nothing and no hook is told.
fn async_step(context: *mut Context, step: AsyncOp, promise: u64, value: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let heap = unsafe { heap(context) };
    // What failed did nothing, and fails again.
    let done = heap.async_step(step, [Val::from_raw(promise), Val::from_raw(value)]).ok().flatten();
    // SAFETY: as in `property`.
    unsafe { made(context, heap) };
    done.map_or(bits::HOLE, Val::raw_bits)
}

extern "C" fn async_start(context: *mut Context, _: u64, _: u64, _: u64) -> u64 {
    async_step(context, AsyncOp::Start, bits::UNDEFINED, bits::UNDEFINED)
}

extern "C" fn async_await(context: *mut Context, promise: u64, value: u64, _: u64) -> u64 {
    async_step(context, AsyncOp::Await, promise, value)
}

extern "C" fn async_resolve(context: *mut Context, promise: u64, value: u64, _: u64) -> u64 {
    async_step(context, AsyncOp::Resolve, promise, value)
}

extern "C" fn last_result(context: *mut Context, value: u64, _: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let (heap, program) = unsafe { (heap(context), program(context)) };
    // SAFETY: the context is the running code's own.
    let depth = unsafe { (*context).depth };
    // SAFETY: the visits are the `Vm`'s.
    let looped = match unsafe { visits(context) }.last() {
        Some(visit) => visit.looped,
        None => heap.tasks.running.last().is_some_and(|&index| heap.tasks.items[index as usize].step.is_some()),
    };
    // A loop takes none.
    if depth == 0 && looped {
        return bits::UNDEFINED;
    }
    let made_it = heap.new_iterator_result(program.pool(), Val::from_raw(value), true);
    // SAFETY: as in `property`.
    unsafe { made(context, heap) };
    made_it.map_or(bits::HOLE, Val::raw_bits)
}

extern "C" fn new_generator(context: *mut Context, callee: u64, _: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let heap = unsafe { heap(context) };
    let new = heap.try_new_generator(Val::from_raw(callee));
    // SAFETY: as in `property`.
    unsafe { made(context, heap) };
    new.map_or(bits::HOLE, Val::raw_bits)
}

extern "C" fn join(context: *mut Context, a: u64, b: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let (heap, program) = unsafe { (heap(context), program(context)) };
    let text = heap.concat(program.pool(), Val::from_raw(a), Val::from_raw(b));
    // SAFETY: as in `property`.
    unsafe { made(context, heap) };
    text.map_or(bits::HOLE, Val::raw_bits)
}

/// The `Vm`, for what needs more of it than the heap, as the interpreter would have it at the
/// instruction `at`. `None` while generators run on stacks it does not have.
///
/// # Safety
///
/// As [heap].
pub(super) unsafe fn vm<'a>(context: *mut Context, at: u64) -> Option<&'a mut Vm> {
    // SAFETY: the context is the running code's own, and nothing else has the `Vm` while it runs.
    let (context, vm) = unsafe { (&*context, &mut *(*context).vm.cast::<Vm>()) };
    if context.visiting != 0 {
        return None;
    }
    // SAFETY: the code wrote those records it added, each a whole `crate::Frame`.
    unsafe { vm.frames.set_len(context.depth as usize) };
    vm.fault_pc = at as u32 as usize;
    Some(vm)
}

/// The answer of an [Op::Runtime], for what it gave.
fn did(context: *mut Context, gave: Result<Val, RunError>, at: u64, frame: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let heap = unsafe { heap(context) };
    // SAFETY: as in `property`.
    unsafe { made(context, heap) };
    match gave {
        Ok(value) => {
            // SAFETY: a slot of the code's own frame.
            unsafe { *(frame as *mut Val).add((at >> 32) as usize) = value };
            // SAFETY: the context is the running code's own.
            u64::from(unsafe { (*context).due } != 0) * helpers::DUE
        }
        Err(RunError::Fault(crate::Fault::StillWaits)) => helpers::REFUSED,
        Err(error) => {
            heap.failed = Some(error);
            helpers::FAILED
        }
    }
}

extern "C" fn native(context: *mut Context, args: u64, at: u64, frame: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let program = unsafe { program(context) };
    // SAFETY: as in `vm`; what is not of the stack asks for none of what that has in order.
    let vm = match unsafe { vm(context, at) } {
        Some(vm) => vm,
        None if crate::native::of_stack(program.operands[args as usize]) => return helpers::REFUSED,
        None => unsafe { &mut *(*context).vm.cast::<Vm>() },
    };
    // SAFETY: a slot of the code's own frame.
    let gave = vm.native_step(program, args as u32, |_, slot| unsafe { *(frame as *const Val).add(slot as usize) });
    let did = did(context, gave, at, frame);
    // Another realm is the interpreter's.
    if did == 0 && vm.realms { helpers::DUE } else { did }
}

extern "C" fn copy_properties(context: *mut Context, args: u64, at: u64, frame: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let (heap, program) = unsafe { (heap(context), program(context)) };
    // `[target, src, count, atoms...]`
    let ops = &program.operands[args as usize..];
    // SAFETY: slots of the code's own frame.
    let [target, from] = [ops[0], ops[1]].map(|slot| unsafe { *(frame as *const Val).add(slot as usize) });
    let gave = heap.copy_props(program.pool(), target, from, &ops[3..][..ops[2] as usize]).map(|_| target);
    did(context, gave, at, frame)
}

extern "C" fn host(context: *mut Context, args: u64, at: u64, frame: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let program = unsafe { program(context) };
    // SAFETY: as in `vm`; the limits are those of `run_native`, and the context the code's own.
    let (Some(vm), limits, context) = (unsafe { vm(context, at) }, unsafe { *(*context).limits.cast::<Limits>() }, unsafe { &mut *context }) else {
        return helpers::REFUSED;
    };
    let (Some(Some(id)), Some(running)) = (vm.links.get(program.operands[args as usize] as usize).copied(), vm.active_host) else {
        return helpers::REFUSED;
    };
    let base = (frame - context.regs as u64) as usize / size_of::<Val>();
    // SAFETY: the code was entered with the constants of its frame, whose slots come first.
    let top = base + frame_of(program, at);
    let argc = vm.pass_args(program, args as u32 + 1, base, top);
    // SAFETY: the host outlives the run it is the host of.
    let gave = vm.host_call(program, &unsafe { &*running }, id, top, argc, limits);
    after_javascript(context, vm, gave, at, base, top)
}

/// A call of a function with a native body, which [call_new] said is next: [Context::again] has whom,
/// and the arguments are above the frame. As `host`, with the instruction after the call for the
/// instruction; the third has the frame's slots, and the slot for the result in the high half.
extern "C" fn body(context: *mut Context, back: u64, frame: u64, into: u64) -> u64 {
    let at = into >> 32 << 32 | (back - 1);
    // SAFETY: as in `unit_at`.
    let program = unsafe { program(context) };
    // SAFETY: as in `vm`; the limits are those of `run_native`, and the context the code's own.
    let (Some(vm), limits, context) = (unsafe { vm(context, at) }, unsafe { *(*context).limits.cast::<Limits>() }, unsafe { &mut *context }) else {
        return helpers::REFUSED;
    };
    let [callee, this, argc] = context.again;
    let (callee, this) = (Val::from_raw(callee), Val::from_raw(this));
    let (Some((_, Some(rec))), Some(running)) = (vm.function(callee), vm.active_host) else {
        return helpers::REFUSED;
    };
    let base = (frame - context.regs as u64) as usize / size_of::<Val>();
    let (top, argc) = (base + into as u32 as usize, argc as usize);
    vm.hand_over(this, argc, top);
    // SAFETY: the host outlives the run it is the host of.
    let gave = vm.finish_body(program, unsafe { &*running }, limits, callee, rec, this, argc, top);
    // Only `new` gives none.
    let gave = gave.map(|value| value.unwrap_or(Val::UNDEFINED));
    // The call's.
    context.steps = context.steps.saturating_sub(1);
    after_javascript(context, vm, gave, at, base, top)
}

/// What an [Op::Runtime] or a call gave, once JavaScript may have run: more registers, records, files,
/// and another heap's worth of values.
fn after_javascript(context: &mut Context, vm: &mut Vm, gave: Result<Val, RunError>, at: u64, base: usize, top: usize) -> u64 {
    let (regs, sites) = (vm.regs.as_mut_ptr().cast::<u64>(), vm.sites.as_mut_ptr().cast::<u8>().cast_const());
    let nests = context.deepest - context.depth;
    let stays = regs == context.regs && sites == context.sites && context.inherited == u64::from(vm.heap.proto_indices) && !vm.realms;
    // Code leaves for any of them: a collection, which the same answer is for, it may stay for.
    if !stays && context.moved.is_null() {
        context.moved = context.regs;
    }
    context.regs = regs;
    vm.reserve(top + ABOVE);
    context.last_top = regs.wrapping_add(vm.regs.len() - ABOVE);
    context.frames = vm.frames.as_mut_ptr().cast();
    context.deepest = (vm.frames.capacity() as u64).min(context.depth + nests);
    (context.sites, context.site_count) = (sites, vm.sites.len() as u64);
    context.inherited = vm.heap.proto_indices.into();
    // SAFETY: the frame is where it was among the registers.
    let did = did(context, gave, at, unsafe { regs.add(base) } as u64);
    if did == 0 && !stays { helpers::DUE } else { did }
}

/// How many slots the frame of the function around instruction `at` has.
pub(super) fn frame_of(program: &Program, at: u64) -> usize {
    program.frame_at(at as u32 as usize).expect("it is of a function with code") as usize
}

extern "C" fn step_result(_: *mut Context, result: u64, _: u64, _: u64) -> u64 {
    if Val::from_raw(result).converts() { bits::UNDEFINED } else { bits::HOLE }
}

/// A generator whose code was called for a step of a `for...of` or for `next()`, and has neither
/// yielded nor returned. Its stack did not take the place of the `Vm`'s, which is most of what resuming costs:
/// the context has the generator's, and this what it had before. When the code leaves instead,
/// [Vm::settle] does what was left out.
pub(crate) struct Visit {
    task: u32,
    regs: *mut u64,
    last_top: *mut u64,
    frames: *mut u8,
    depth: u64,
    deepest: u64,
    handlers: *mut u8,
    below: u64,
    /// For a `for...of`, which takes the value itself.
    looped: bool,
    /// The `StepNext`, or where the call of `next` goes on and the slot for what that gives; and the
    /// frame: known once the code left.
    from: u32,
    dst: u32,
    frame: Range<u32>,
}

/// How many generators are visited one from another at most, each on the machine's stack.
const VISITS: usize = 32;

/// # Safety
///
/// As [heap].
unsafe fn visits<'a>(context: *mut Context) -> &'a mut Vec<Visit> {
    // SAFETY: the `Vm`'s, which nothing else has while compiled code runs.
    unsafe { &mut *(*context).visits.cast::<Vec<Visit>>() }
}

extern "C" fn step_into(context: *mut Context, iterator: u64, next: u64, place: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let (heap, program) = unsafe { (heap(context), program(context)) };
    let (iterator, next) = (Val::from_raw(iterator), Val::from_raw(next));
    if !heap.is_generator_next(next) {
        if !heap.is_builtin_next(next) {
            return 0;
        }
        let step = heap.step_builtin(program.pool(), iterator, next);
        // SAFETY: as in `property`.
        unsafe { made(context, heap) };
        return match step {
            Ok(Ok(Some(item))) => {
                // SAFETY: a slot of the code's own frame.
                unsafe { *(place as *mut Val) = item };
                helpers::ITEM
            }
            Ok(Ok(None)) => helpers::OVER,
            // What failed did nothing, and fails again.
            Ok(Err(())) | Err(_) => 0,
        };
    }
    visit(context, iterator, Val::UNDEFINED, true)
}

/// Goes to the stack of generator `iterator`, sending it `sent`: [helpers::STEPS], with its code in
/// [Context::entered]; 0 when that is the interpreter's to do.
fn visit(context: *mut Context, iterator: Val, sent: Val, looped: bool) -> u64 {
    // SAFETY: as in `unit_at`.
    let (heap, program) = unsafe { (heap(context), program(context)) };
    let index = heap.task_of(iterator);
    if heap.is_promise(iterator) || heap.is_async_generator_task(index) {
        return 0;
    }
    // SAFETY: the context is the running code's own, and the visits are the `Vm`'s.
    let (context, visits) = unsafe { (&mut *context, visits(context)) };
    let Some(task) = heap.tasks.items.get_mut(index as usize) else { return 0 };
    let way = program.natives.functions.way(task.pc as usize);
    if !matches!(task.state, TaskState::Start | TaskState::Suspended)
        || task.program_base != program.func_base
        || task.realm != Val::UNDEFINED
        || task.data.is_array()
        || way.code == 0
        // SAFETY: the constants of code that is there start with the slots of its frame.
        || unsafe { *way.constants } != u64::from(task.top)
        || visits.len() == VISITS
        || vela_sys::stack::here() as u64 <= context.lowest
        || context.steps == 0
        || context.depth >= context.deepest
        || context.depth + context.below >= context.most
    {
        return 0;
    }
    context.steps -= 1;
    let room = task.top as usize + ABOVE;
    if task.regs.len() < room {
        task.regs.resize(room * 2, Val::UNDEFINED);
    }
    if task.frames.capacity() < CALLS_OF_ONE {
        task.frames.reserve(CALLS_OF_ONE);
    }
    visits.push(Visit {
        task: index,
        regs: context.regs,
        last_top: context.last_top,
        frames: context.frames,
        depth: context.depth,
        deepest: context.deepest,
        handlers: context.handlers,
        below: context.below,
        looped,
        dst: 0,
        from: 0,
        frame: 0..0,
    });
    let regs: *mut u64 = task.regs.as_mut_ptr().cast();
    context.visiting += 1;
    // No more than could still be called from the stack before.
    let nests = context.deepest - context.depth - 1;
    context.below += context.depth + 1;
    context.regs = regs;
    context.last_top = regs.wrapping_add(task.regs.len() - ABOVE);
    context.frames = task.frames.as_mut_ptr().cast();
    context.depth = task.frames.len() as u64;
    context.deepest = (task.frames.capacity() as u64).min(context.depth + nests);
    context.handlers = (&raw mut task.handlers).cast();
    task.regs[task.dst as usize] = sent;
    task.state = TaskState::Running;
    // SAFETY: the `Vm`'s.
    unsafe { *context.mode = Val::num(0.0).raw_bits() };
    context.entered = [way.code & ((1 << ways::SHIFT) - 1), regs as u64, task.pc.into(), way.constants as u64, (way.code >> ways::SHIFT).max(ways::START)];
    heap.tasks.running.push(index);
    helpers::STEPS
}

/// Back on the stack that the last of [visits] interrupted: its task.
fn end_visit(context: *mut Context) -> u32 {
    // SAFETY: as in `step_into`.
    let (heap, context, visits) = unsafe { (heap(context), &mut *context, visits(context)) };
    let visit = visits.pop().expect("the code is that of one");
    context.visiting -= 1;
    (context.regs, context.last_top, context.frames) = (visit.regs, visit.last_top, visit.frames);
    (context.depth, context.deepest, context.handlers, context.below) = (visit.depth, visit.deepest, visit.handlers, visit.below);
    heap.tasks.running.pop();
    visit.task
}

extern "C" fn step_over(context: *mut Context, _: u64, _: u64, _: u64) -> u64 {
    let task = end_visit(context);
    // SAFETY: as in `unit_at`.
    unsafe { heap(context) }.tasks.finish(task);
    0
}

extern "C" fn step_back(context: *mut Context, at: u64, dst: u64, _: u64) -> u64 {
    let task = end_visit(context);
    // SAFETY: as in `unit_at`.
    let task = &mut unsafe { heap(context) }.tasks.items[task as usize];
    (task.pc, task.dst) = (at as u32, dst as u16);
    task.state = TaskState::Suspended;
    0
}

extern "C" fn step_left(context: *mut Context, from: u64, frame: u64, slots: u64) -> u64 {
    // SAFETY: as in `step_into`.
    let (context, visits) = unsafe { (&mut *context, visits(context)) };
    // The innermost is the first to be left.
    context.visiting -= 1;
    let visit = &mut visits[context.visiting as usize];
    let base = (frame - visit.regs as u64) as u32 / size_of::<Val>() as u32;
    (visit.from, visit.dst, visit.frame) = (from as u32, (slots >> 32) as u32, base..base + slots as u32);
    0
}

/// `next(sent)` of a generator with code to go on with: what it gives, or [helpers::LEFT].
fn generator_next(context: *mut Context, iterator: Val, sent: Val) -> Option<u64> {
    if visit(context, iterator, sent, false) != helpers::STEPS {
        return None;
    }
    // SAFETY: the context is the running code's own; its stubs are there, as in `run_native`; and
    // `visit` gives what the code takes.
    let gave = unsafe {
        let [code, frame, at, constants, way] = (*context).entered;
        let shim = std::mem::transmute::<*const u8, Shim>(*(*context).stubs);
        shim(context, frame as *mut u64, at, constants as *const u64, way, bits::UNDEFINED, bits::UNDEFINED, code as *const u8)
    };
    Some(match gave.how {
        left::RETURNED => {
            step_over(context, 0, 0, 0);
            gave.value
        }
        left::YIELDED => {
            // SAFETY: as in `unit_at`.
            let (heap, program) = unsafe { (heap(context), program(context)) };
            let made_it = heap.new_iterator_result(program.pool(), Val::from_raw(gave.value), false);
            // SAFETY: as in `property`.
            unsafe { made(context, heap) };
            made_it.map_or_else(
                |error| {
                    heap.failed = Some(error);
                    bits::HOLE
                },
                Val::raw_bits,
            )
        }
        how => {
            // SAFETY: as above.
            unsafe { (*context).entered[0] = how };
            helpers::LEFT
        }
    })
}

extern "C" fn array_extend(context: *mut Context, array: u64, from: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let heap = unsafe { heap(context) };
    let (target, from) = (Val::from_raw(array), Val::from_raw(from));
    if !from.is_array() || heap.apply_array(from).is_none_or(|(_, holey)| holey) {
        return bits::HOLE;
    }
    let added = heap.append_array(target, from).is_ok();
    // SAFETY: as in `property`.
    unsafe { made(context, heap) };
    if added { array } else { bits::HOLE }
}

/// Puts the elements of an array, the last of the `count` arguments at `args`, in its place: how
/// many arguments that makes, or [bits::HOLE] when it is no plain array or there is no room.
extern "C" fn spread(context: *mut Context, args: u64, count: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let heap = unsafe { heap(context) };
    // SAFETY: there is room for as many above every frame.
    let args = unsafe { std::slice::from_raw_parts_mut(args as *mut Val, ABOVE) };
    let lead = count as usize - 1;
    let Some((array, false)) = heap.apply_array(args[lead]) else { return bits::HOLE };
    let given = heap.elements(array);
    let Some(places) = args[lead..].get_mut(..given.len()) else { return bits::HOLE };
    places.copy_from_slice(given);
    (lead + given.len()) as u64
}

fn put_private(context: *mut Context, target: u64, key: u64, value: u64, adds: bool) -> u64 {
    // SAFETY: as in `unit_at`.
    let heap = unsafe { heap(context) };
    let put = heap.private_put_cached(Val::from_raw(target), Val::from_raw(key), Val::from_raw(value), adds);
    // SAFETY: as in `property`.
    unsafe { made(context, heap) };
    put.map_or(bits::HOLE, |_| bits::UNDEFINED)
}

extern "C" fn private_set(context: *mut Context, target: u64, key: u64, value: u64) -> u64 {
    put_private(context, target, key, value, false)
}

extern "C" fn private_add(context: *mut Context, target: u64, key: u64, value: u64) -> u64 {
    put_private(context, target, key, value, true)
}

extern "C" fn define_property(context: *mut Context, target: u64, site: u64, value: u64) -> u64 {
    // SAFETY: as in `property`.
    let (heap, program, site) = unsafe { (heap(context), program(context), &mut *(site as *mut Site)) };
    let (target, value) = (Val::from_raw(target), Val::from_raw(value));
    let mut done = heap.set_cached(target, site.ic, value).or_else(|| heap.set_growing(target, site.ic, value)).is_some();
    if !done {
        let defined = heap.define_data(program.pool(), target, site.atom, value);
        if let Ok(Some(ic)) = defined {
            site.ic = ic;
        }
        done = defined.is_ok();
        // As in `instance_of`.
        heap.pending = None;
    }
    // SAFETY: as in `property`.
    unsafe { made(context, heap) };
    done.into()
}

extern "C" fn find_case(context: *mut Context, value: u64, table: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let (heap, program) = unsafe { (heap(context), program(context)) };
    u64::from(switch::find(program, heap, table as u32, Val::from_raw(value)) as u32)
}

extern "C" fn try_enter(context: *mut Context, at: u64, frame: u64, slots: u64) -> u64 {
    // SAFETY: the context is the running code's own, and the handlers are the `Vm`'s.
    let (context, handlers) = unsafe { (&*context, &mut *(*context).handlers.cast::<Vec<crate::Catch>>()) };
    let base = (frame - context.regs as u64) as u32 / size_of::<Val>() as u32;
    handlers.push(crate::Catch {
        frames: context.depth as u32,
        base,
        top: base + slots as u32,
        pc: at as u32,
        slot: (at >> 32) as u16,
        passes: at >> 48 != 0,
    });
    0
}

extern "C" fn try_exit(context: *mut Context, count: u64, _: u64, _: u64) -> u64 {
    // SAFETY: as in `try_enter`.
    let handlers = unsafe { &mut *(*context).handlers.cast::<Vec<crate::Catch>>() };
    handlers.truncate(handlers.len().saturating_sub(count as usize));
    0
}

extern "C" fn plain_array(context: *mut Context, value: u64, strings: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let heap = unsafe { heap(context) };
    let value = Val::from_raw(value);
    if heap.surely_spreads_plainly(value) {
        return bits::TRUE;
    }
    if strings != 0 && heap.typed_array(value).is_some() {
        // SAFETY: as in `unit_at`.
        let pool = unsafe { program(context) }.pool();
        let plain = heap.typed_reads_by_index(pool, value);
        if plain.is_err() {
            heap.pending = None;
        }
        // SAFETY: as in `property`.
        unsafe { made(context, heap) };
        return plain.map_or(bits::HOLE, |plain| Val::bool(plain).raw_bits());
    }
    // One with more than elements, as long as nothing of how it is iterated was changed.
    if value.is_array() && !heap.reads_past_its_end(value) {
        // SAFETY: as in `unit_at`.
        let pool = unsafe { program(context) }.pool();
        // A `for...of` reads holes as well; a spread that does is the interpreter's.
        let plain = if strings != 0 { heap.iterates_plainly(pool, value) } else { heap.spreads_plainly(pool, value) };
        if plain.is_err() {
            heap.pending = None;
        }
        // SAFETY: as in `property`.
        unsafe { made(context, heap) };
        return if matches!(plain, Ok(true)) { bits::TRUE } else { bits::HOLE };
    }
    match value.is_array() || strings != 0 && matches!(value.unpack(), V::Str(_)) {
        true => bits::HOLE,
        false => bits::FALSE,
    }
}

extern "C" fn look_up(context: *mut Context, callee: u64, _: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let (heap, program) = unsafe { (heap(context), program(context)) };
    let callee = Val::from_raw(callee);
    let known = || {
        let (func, captures) = match callee.unpack() {
            V::Fn(func) => (func, None),
            V::Closure(index) => heap.closure(index).map(|rec| (rec.func, Some(rec)))?,
            _ => return None,
        };
        if heap.direct(func).is_some() || captures.is_some_and(|rec| rec.realm != Val::UNDEFINED) {
            return None;
        }
        let info = program.funcs.get(program.is_local_func(func)? as usize)?.get();
        Known::new(callee, info, captures, &program.code)
    };
    let Some(known) = known() else { return bits::UNINIT };
    heap.targets.remember(known);
    helpers::FOUND
}

/// What may have moved since is where the code finds it, and whether a collection is due.
///
/// # Safety
///
/// As [heap].
pub(super) unsafe fn made(context: *mut Context, heap: &mut Heap) {
    // SAFETY: the context is the running code's own.
    let context = unsafe { &mut *context };
    context.values = heap.slots.data.as_mut_ptr().cast();
    // Before the first array or object there is no room reserved for them, nor a place to tell.
    context.arrays = heap.arrays.start_mut().cast();
    context.objects = heap.objects.start_mut().cast();
    context.captured = heap.captured.data.as_ptr();
    context.chains = heap.chain_counts();
    context.due = heap.due().into();
}

extern "C" fn push(context: *mut Context, array: u64, value: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let heap = unsafe { heap(context) };
    let Some(len) = heap.push_fast(Val::from_raw(array), Val::from_raw(value)) else { return bits::HOLE };
    // SAFETY: as in `property`.
    unsafe { made(context, heap) };
    Val::num_compact(len.into()).raw_bits()
}

extern "C" fn pop(context: *mut Context, array: u64, _: u64, _: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let heap = unsafe { heap(context) };
    heap.pop_fast(Val::from_raw(array)).map_or(bits::HOLE, Val::raw_bits)
}

extern "C" fn call_other(context: *mut Context, callee: u64, this: u64, args: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let heap = unsafe { heap(context) };
    if let Some(leaf) = heap.targets.built_in(Val::from_raw(callee)) {
        // SAFETY: the code's own.
        return call_leaf(context, leaf, Val::from_raw(this), unsafe { arguments(args) });
    }
    if heap.targets.is_own_call(Val::from_raw(callee), Val::from_raw(this))
        // SAFETY: the code's own.
        && let [target, key] = unsafe { arguments(args) }
        && let Some(has) = heap.has_own_plain(*target, *key)
    {
        // SAFETY: the context is the running code's own.
        unsafe { (*context).steps -= 1 };
        return Val::bool(has).raw_bits();
    }
    call_new(context, callee, this, args)
}

/// [call_other], for what was not called lately. Apart, so that the other saves few registers.
#[inline(never)]
fn call_new(context: *mut Context, callee: u64, this: u64, args: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let heap = unsafe { heap(context) };
    if heap.is_generator_next(Val::from_raw(callee)) {
        // SAFETY: the code's own.
        let sent = unsafe { arguments(args) }.first().copied().unwrap_or(Val::UNDEFINED);
        return generator_next(context, Val::from_raw(this), sent).unwrap_or(bits::UNINIT);
    }
    let (name, on, above) = (callee, this, args);
    let (callee, this) = (Val::from_raw(callee), Val::from_raw(this));
    // SAFETY: the code's own.
    let args = unsafe { arguments(args) };
    let func = match callee.unpack() {
        V::Fn(func) => Some(func),
        V::Closure(index) => heap.closure(index).map(|rec| rec.func),
        _ => None,
    };
    let direct = func.and_then(|func| heap.direct(func));
    // One of a program, which is not looked up for the built-ins.
    if direct.is_none() {
        if look_up(context, name, on, above) == helpers::FOUND {
            return helpers::FOUND;
        }
        return gather(context, callee, this, args.len(), args.as_mut_ptr());
    }
    if direct.is_some_and(|entry| entry.direct == Direct::Body) {
        return call_native(context, callee, this, args);
    }
    // There is room for as many.
    let (given, room) = (args.len(), args.as_mut_ptr());
    // SAFETY: above every frame, where the arguments are.
    let room = unsafe { std::slice::from_raw_parts_mut(room, ABOVE.max(given)) };
    if let Some((callee, receiver, count)) = direct.and_then(|entry| redirect(heap, entry.direct, callee, this, given, room)) {
        let args = &mut room[..count];
        if direct.is_some_and(|entry| entry.direct == Direct::Call)
            && heap.targets.built_in(callee).is_some()
            && matches!(callee.unpack(), V::Closure(index) if heap.closure(index).and_then(|rec| heap.direct(rec.func)).is_some_and(|entry| entry.direct == Direct::HasOwnProperty))
        {
            heap.targets.remember_own_call(Val::from_raw(name), this);
        }
        // What does that one is mostly known already.
        if let Some(leaf) = heap.targets.built_in(callee) {
            return call_leaf(context, leaf, receiver, args);
        }
        // SAFETY: the context is the running code's own.
        unsafe { (*context).again = [callee.raw_bits(), receiver.raw_bits(), count as u64] };
        return helpers::AGAIN;
    }
    if let [item] = args
        && heap.is_push(callee)
        && let Some(len) = heap.push_fast(this, *item)
    {
        heap.targets.is_like(Like::Push, callee);
        // SAFETY: as above.
        unsafe {
            made(context, heap);
            (*context).steps -= 1;
        }
        return Val::num(f64::from(len)).raw_bits();
    }
    let Some(Entry { direct, leaf: Some(leaf) }) = direct else { return bits::UNINIT };
    // Not `push`, which has the quicker way above.
    if !heap.is_push(callee) {
        heap.targets.remember_built_in(callee, direct, leaf);
    }
    call_leaf(context, leaf, this, args)
}

/// A call of `callee`, a function with a native body, as [call_other]: what its quick code gives, or
/// [helpers::BODY], with whom to call in [Context::again].
fn call_native(context: *mut Context, callee: Val, this: Val, args: &[Val]) -> u64 {
    // SAFETY: as in `unit_at`.
    let heap = unsafe { heap(context) };
    let V::Closure(index) = callee.unpack() else { return bits::UNINIT };
    let Some(rec) = heap.closure(index).filter(|rec| rec.realm == Val::UNDEFINED && !heap.construct_call) else {
        return bits::UNINIT;
    };
    if let Some(quick) = heap.quick_of(rec) {
        let gave = match quick.call(args) {
            Ok(Some(value)) => Some(value.raw_bits()),
            Ok(None) => None,
            Err(error) => {
                heap.failed = Some(error);
                Some(bits::HOLE)
            }
        };
        if let Some(gave) = gave {
            // SAFETY: the context is the running code's own.
            unsafe { (*context).steps -= 1 };
            return gave;
        }
    }
    // SAFETY: as above.
    unsafe { (*context).again = [callee.raw_bits(), this.raw_bits(), args.len() as u64] };
    helpers::BODY
}

/// As [Vm::redirect], for what needs no more than these: whom a call of `direct` calls, on what, and
/// with how many arguments, in `room`.
fn redirect(heap: &Heap, direct: Direct, callee: Val, this: Val, given: usize, room: &mut [Val]) -> Option<(Val, Val, usize)> {
    let first = if given == 0 { Val::UNDEFINED } else { room[0] };
    let (target, receiver, list) = match direct {
        // The prelude's own way to call a method is on its first argument.
        Direct::Call | Direct::Uncurried => {
            let target = if direct == Direct::Call { this } else { heap.uncurried(callee).filter(|_| given != 0)? };
            if !target.is_function() {
                return None;
            }
            room.copy_within(given.min(1)..given, 0);
            return Some((target, first, given.saturating_sub(1)));
        }
        Direct::Bound => {
            let &[target, receiver, _, _, ref bound @ ..] = heap.elements(heap.bound_parts(callee)?) else { return None };
            if !target.is_function() || bound.len() + given > room.len() {
                return None;
            }
            room.copy_within(..given, bound.len());
            room[..bound.len()].copy_from_slice(bound);
            return Some((target, receiver, bound.len() + given));
        }
        Direct::Apply if given == 2 => (this, first, room[1]),
        Direct::ReflectApply if given == 3 => (first, room[1], room[2]),
        _ => return None,
    };
    let (list, false) = heap.apply_array(list).filter(|_| target.is_function())? else { return None };
    let list = heap.elements(list);
    room.get_mut(..list.len())?.copy_from_slice(list);
    Some((target, receiver, list.len()))
}

/// A call of `callee`, a function of a program, when it collects its last arguments in an array and
/// has code: that is called with the array as the last of its parameters, and found by a name of its
/// own among those called lately. [helpers::AGAIN], or [bits::UNINIT].
fn gather(context: *mut Context, callee: Val, this: Val, given: usize, room: *mut Val) -> u64 {
    // SAFETY: as in `unit_at`.
    let (heap, program) = unsafe { (heap(context), program(context)) };
    let mut call = || {
        let (func, captures, kind) = match callee.unpack() {
            V::Fn(func) => (func, None, 0),
            V::Closure(index) => heap.closure(index).map(|rec| (rec.func, Some(rec), 1 << 32))?,
            _ => return None,
        };
        let info = program.funcs.get(program.is_local_func(func)? as usize)?.get();
        // The array is made where a collection is made when it is due.
        if !info.rest || info.counting || info.forwarding || info.callee || info.entry == FuncInfo::LATER || heap.due() || captures.is_some_and(|rec| rec.realm != Val::UNDEFINED) {
            return None;
        }
        let params = info.params as usize;
        if params > ABOVE || program.natives.functions.way(info.entry as usize).code == 0 {
            return None;
        }
        // A cell, which no callee is.
        let name = Val::from_raw(bits::CELL_TOP << bits::CELL_SHIFT | kind | u64::from(callee.low()));
        let mut info = info;
        info.rest = false;
        let target = Known::new(name, info, captures, &program.code)?;
        // SAFETY: above every frame, where the arguments are.
        let room = unsafe { std::slice::from_raw_parts_mut(room, ABOVE.max(given)) };
        let (fixed, rest) = room.split_at_mut(params - 1);
        let more = given.saturating_sub(fixed.len());
        let (array, start) = heap.try_new_array(more)?;
        heap.slots.data[start..start + more].copy_from_slice(&rest[..more]);
        if let Some(missing) = fixed.get_mut(given..) {
            missing.fill(Val::UNDEFINED);
        }
        rest[0] = array;
        heap.targets.remember(target);
        Some([name.raw_bits(), this.raw_bits(), params as u64])
    };
    let again = call();
    // SAFETY: as in `property`, and the context is the running code's own.
    unsafe {
        made(context, heap);
        let Some(again) = again else { return bits::UNINIT };
        (*context).again = again;
    }
    helpers::AGAIN
}

/// What the built-in that `leaf` does gives, as [call_other].
fn call_leaf(context: *mut Context, leaf: crate::heap::direct::Leaf, this: Val, args: &[Val]) -> u64 {
    // SAFETY: as in `unit_at`.
    let (heap, program) = unsafe { (heap(context), program(context)) };
    let value = leaf(heap, program.pool(), this, args);
    // SAFETY: the context is the running code's own.
    unsafe {
        made(context, heap);
        // The call's.
        (*context).steps -= u64::from(value != Val::UNINIT || heap.failed.is_some());
    }
    if value == Val::UNINIT && heap.failed.is_some() { bits::HOLE } else { value.raw_bits() }
}

extern "C" fn make(context: *mut Context, what: u64, from: u64, count: u64) -> u64 {
    // SAFETY: as in `unit_at`.
    let heap = unsafe { heap(context) };
    // SAFETY: as in `built_in`.
    let values = unsafe { std::slice::from_raw_parts(from as *const Val, count as usize) };
    let new = match what as u32 {
        0 => heap.try_new_object(),
        1 => heap.try_new_array(values.len()).map(|(array, start)| {
            heap.slots.data[start..start + values.len()].copy_from_slice(values);
            array
        }),
        2 => heap.try_new_cell(),
        _ => heap.try_new_closure((what >> 32) as u32, values),
    };
    // SAFETY: as in `built_in`.
    unsafe { made(context, heap) };
    new.map_or(bits::HOLE, Val::raw_bits)
}

/// The arguments in slots `lead`, then those in the array in slot `array`, for an [Op::Call].
fn spread_list(names: &mut Names, lead: &[u32], array: u32) -> Option<(u32, u16)> {
    let first = names.lists.len() as u32;
    if lead.len() >= ABOVE {
        return None;
    }
    for &slot in lead.iter().chain([&array]) {
        names.lists.push(u16::try_from(slot).ok()?);
    }
    Some((first, lead.len() as u16 + 1))
}

/// The step of `insn`, one that only whole functions have code for.
pub(super) fn op(program: &Program, insn: Insn, pc: usize, start: usize, names: &mut Names) -> Option<Op> {
    let operand = |at: u32| program.operands.get(at as usize).copied();
    let slot = |at: u32| u16::try_from(operand(at)?).ok();
    let mut list = |at: u32| {
        let count = operand(at)?;
        let slots = program.operands.get(at as usize + 1..)?.get(..count as usize)?;
        let first = names.lists.len() as u32;
        if slots.len() > ABOVE {
            return None;
        }
        for &slot in slots {
            names.lists.push(u16::try_from(slot).ok()?);
        }
        Some((first, u16::try_from(count).ok()?))
    };
    Some(match insn {
        Insn::This { dst, .. } => Op::This { dst },
        Insn::Callee { dst } => Op::Callee { dst },
        Insn::ResumeMode { dst } => Op::Mode { dst },
        Insn::LastResult { dst, src } => Op::Ask { what: Ask::LastResult, dst, a: src, b: src, c: src },
        Insn::Throw { .. } => Op::Throw,
        Insn::HostCall { dst, args } => Op::Runtime { what: Runtime::Host, dst, args: names.value(args.into()) },
        Insn::CopyProps { dst, args } => Op::Runtime { what: Runtime::CopyProperties, dst, args: names.value(args.into()) },
        Insn::AddStr { dst, a, b } => Op::Ask { what: Ask::Join, dst, a, b, c: b },
        Insn::NewGenerator { dst, callee } => Op::Ask { what: Ask::NewGenerator, dst, a: callee, b: callee, c: callee },
        Insn::StepResult { result } => Op::Ask { what: Ask::StepResult, dst: 0, a: result, b: result, c: result },
        Insn::Yield { dst, src } => Op::Yield { dst, src },
        Insn::StepNext { iterator, next } => {
            let (item, done) = program.steps_over(pc)?;
            let (Insn::GetProp { dst: value, .. } | Insn::GetPropGet { dst: value, .. }) = program.insn(item)? else { return None };
            Op::StepInto { iterator, next, value, item: place(item + 1, start), done: place(done, start) }
        }
        Insn::AsyncStep { dst, args } => {
            let what = match AsyncOp::ALL.get(operand(args)? as usize)?.0 {
                AsyncOp::Start => Ask::AsyncStart,
                AsyncOp::Await => Ask::AsyncAwait,
                AsyncOp::Resolve => Ask::AsyncResolve,
                AsyncOp::Reject => return None,
            };
            // The first of two it has not got is not looked at.
            let given = |at| if at < operand(args + 1)? { slot(args + 2 + at) } else { Some(dst) };
            Op::Ask { what, dst, a: given(0)?, b: given(1)?, c: dst }
        }
        Insn::UnitAt { point, dst, text, at } => Op::UnitAt { point, dst, text, at },
        Insn::ShortStr { units, dst } => Op::Const { dst, bits: Val::short(crate::value::Short::from_padded(units)).raw_bits() },
        Insn::Str { dst, value } => Op::Given { dst, at: names.value(program.string_constant(value)?.raw_bits()) },
        Insn::Fn { dst, func } => Op::Given { dst, at: names.value(Val::function(func).raw_bits()) },
        // The same as a call, to all but its handler: told apart as it is.
        Insn::Native { dst, args } if operand(args)? == crate::native::id::SUPER_GET_NAMED => {
            Op::SuperProperty { dst, home: slot(args + 2)?, key: slot(args + 3)? }
        }
        Insn::Native { dst, args } if matches!(program.insn(pc)?, Insn::Native { .. }) => Op::Runtime { what: Runtime::Native, dst, args: names.value(args.into()) },
        Insn::Native { dst, .. } => {
            let Insn::ArrayIs { args, .. } = program.insn(pc)? else { return None };
            Op::PlainArray { dst, src: slot(args + 2)?, strings: operand(args)? == crate::native::id::READS_BY_INDEX }
        }
        Insn::NewObjectProto { fused: true, dst, proto, callee } => {
            let (Insn::CallThis { dst: result, args }, Insn::ConstructResult { dst: made, .. }) = (program.insn(pc + 1)?, program.insn(pc + 2)?) else { return None };
            let (args, count) = list(args + 2)?;
            Op::New { dst, proto, callee, result, made, args, count }
        }
        Insn::ArmSuper {} => {
            let Insn::CallThis { dst, args } = program.insn(pc + 1)? else { return None };
            let callee = Callee::Super { class: slot(args)?, this: slot(args + 1)? };
            let (args, count) = list(args + 2)?;
            Op::Call { dst, callee, args, count, spread: false }
        }
        Insn::ConstructResult { dst, value, obj } => Op::Constructed { dst, value, object: obj },
        Insn::NewObject { dst } => Op::Make { dst, what: Make::Object, args: 0, count: 0 },
        Insn::NewCell { slot } => Op::Make { dst: slot, what: Make::Cell, args: 0, count: 0 },
        Insn::NewArray { dst, items } => {
            let (args, count) = list(items)?;
            Op::Make { dst, what: Make::Array, args, count }
        }
        Insn::Closure { dst, caps } => {
            let (args, count) = list(caps + 1)?;
            Op::Make { dst, what: Make::Closure(names.value(operand(caps)?.into())), args, count }
        }
        Insn::Return { src } => Op::Return { src },
        Insn::ReturnIs { value } => Op::ReturnIs { bits: value.val().raw_bits() },
        Insn::Call { dst, args } => {
            let callee = Val::function(operand(args)?).raw_bits();
            let (args, count) = list(args + 1)?;
            let callee = Callee::Known(names.value(callee));
            Op::Call { dst, callee, args, count, spread: false }
        }
        Insn::CallValue { dst, args } => {
            let callee = Callee::Slot(slot(args)?);
            let (args, count) = list(args + 1)?;
            Op::Call { dst, callee, args, count, spread: false }
        }
        Insn::CallThis { dst, args } => {
            let callee = slot(args)?;
            let like = super::named_before(program, names.sites, pc, callee);
            let callee = Callee::On { callee, this: slot(args + 1)?, like };
            let (args, count) = list(args + 2)?;
            Op::Call { dst, callee, args, count, spread: false }
        }
        Insn::CallMethod { dst, args } => {
            let (first, count) = list(args + 1)?;
            let (object, atom, site) = names.site(operand(args)?)?;
            Op::Call { dst, callee: Callee::Method { object, site, like: Like::named(atom) }, args: first, count, spread: false }
        }
        Insn::CallSpread { dst, args } => {
            let callee = Callee::On { callee: slot(args)?, this: slot(args + 1)?, like: None };
            let lead = program.operands.get(args as usize + 4..)?.get(..operand(args + 3)? as usize)?;
            let (args, count) = spread_list(names, lead, operand(args + 2)?)?;
            Op::Call { dst, callee, args, count, spread: true }
        }
        Insn::CallMethodSpread { dst, args } => {
            let (object, _, site) = names.site(operand(args)?)?;
            let (args, count) = spread_list(names, &[], operand(args + 1)?)?;
            Op::Call { dst, callee: Callee::Method { object, site, like: None }, args, count, spread: true }
        }
        Insn::ArrayExtend { dst, array, src } => Op::Ask { what: Ask::ArrayExtend, dst, a: array, b: src, c: src },
        Insn::TypeOf { dst, src } => Op::Ask { what: Ask::TypeOf, dst, a: src, b: src, c: src },
        Insn::InstanceOf { dst, value, class } => Op::Ask { what: Ask::InstanceOf, dst, a: value, b: class, c: class },
        Insn::HasProp { dst, key, obj } => Op::Ask { what: Ask::Has, dst, a: key, b: obj, c: obj },
        Insn::PrivateGet { dst, obj, key } => Op::Ask { what: Ask::PrivateGet, dst, a: obj, b: key, c: key },
        Insn::PrivateSet { obj, key, src } => Op::Ask { what: Ask::PrivateSet, dst: 0, a: obj, b: key, c: src },
        Insn::PrivateAdd { obj, key, src } => Op::Ask { what: Ask::PrivateAdd, dst: 0, a: obj, b: key, c: src },
        Insn::ForInStill { dst, args } => Op::Ask { what: Ask::ForInStill, dst, a: slot(args)?, b: slot(args + 1)?, c: slot(args + 2)? },
        Insn::WalkNext { dst, store, at } => Op::Ask { what: Ask::WalkNext, dst, a: store, b: at, c: at },
        Insn::WalkItem { dst, args } => Op::Ask { what: Ask::WalkItem, dst, a: slot(args)?, b: slot(args + 1)?, c: slot(args + 2)? },
        Insn::IteratorMethod { dst, src } => Op::Ask { what: Ask::IteratorMethod, dst, a: src, b: src, c: src },
        Insn::GetFree { dst, args } => {
            let (_, _, site) = names.site(operand(args)?)?;
            Op::Free { dst, site }
        }
        Insn::ArrayPush { dst, array, value } => Op::Ask { what: Ask::ArrayPush, dst, a: array, b: value, c: value },
        Insn::DefineProp { src, site } => {
            let (object, _, site) = names.site(site)?;
            Op::DefineProperty { object, site, src }
        }
        Insn::TryEnter { passes, slot, target } => Op::TryEnter { passes, slot, target: place(target as usize, start) },
        Insn::TryExit { count } => Op::TryExit { count },
        Insn::Switch { src, table } => {
            let words = program.operands.get(table as usize..)?;
            let to = |offset: u32| place(target(pc, offset as i32), start);
            if words[0] != 0 {
                let slots = switch::string_slots(words).chain(switch::number_slots(words));
                let offsets: BTreeSet<u32> = slots.map(|at| words[at + switch::OFFSET]).collect();
                let cases = offsets.into_iter().map(|offset| (offset as i32, to(offset))).collect();
                names.switches.push(Cases { cases, default: to(words[switch::DEFAULT]) });
                return Some(Op::SwitchText { src, table: names.switches.len() as u32 - 1, words: names.value(table.into()) });
            }
            let mut cases = Vec::new();
            for at in switch::number_slots(words) {
                let number = f64::from_bits(u64::from(words[at + 1]) << 32 | u64::from(words[at]));
                let whole = number as i32;
                if f64::from(whole) != number {
                    return None;
                }
                cases.push((whole, to(words[at + switch::OFFSET])));
            }
            names.switches.push(Cases { cases, default: to(words[switch::DEFAULT]) });
            Op::Switch { src, table: names.switches.len() as u32 - 1 }
        }
        _ => return None,
    })
}

/// The read of a property at `pc` as the call of a getter, when its site found one last.
fn read_by_getter(program: &Program, sites: &[Site], pc: usize, from: i32, names: &mut Names) -> Option<Vec<Step>> {
    let Insn::GetProp { dst, site } = program.insn(pc)?.plain() else { return None };
    if !sites.get(site as usize)?.ic.gets() {
        return None;
    }
    let (object, _, site) = names.site(site)?;
    Some(vec![Step { from, leave: from, op: Op::Call { dst, callee: Callee::Getter { object, site }, args: 0, count: 0, spread: false } }])
}

/// Where the interpreter may go on after the instruction at `pc`, which is left to it: `None` for
/// one that no code can be around.
pub(super) fn after_left(program: &Program, pc: usize) -> Option<Vec<usize>> {
    let to = |offset: i16| target(pc, offset.into());
    Some(match program.insn(pc)? {
        Insn::Undecoded {} => return None,
        Insn::Throw { .. } | Insn::EachNext { .. } | Insn::PromiseDone { .. } => vec![],
        Insn::TryEnter { target, .. } => vec![pc + 1, target as usize],
        Insn::GuardOne { on_match, on_other, .. } => vec![to(on_match), to(on_other)],
        // It does the two after it as well.
        Insn::NewObjectProto { fused: true, .. } => vec![pc + 3],
        Insn::ArrayNext { .. } => vec![pc + 1, pc + 2, pc + 3],
        // The next is a call of its kind.
        Insn::ArmSuper {} if matches!(program.insn(pc + 1), Some(Insn::CallThis { .. })) => vec![pc + 2],
        Insn::Switch { table, .. } => {
            let words = program.operands.get(table as usize..)?;
            let slots = switch::string_slots(words).chain(switch::number_slots(words));
            slots.map(|at| words[at + switch::OFFSET]).chain([words[switch::DEFAULT]]).map(|offset| target(pc, offset as i32)).collect()
        }
        Insn::Branch { on_true, on_false, .. } => vec![to(on_true), to(on_false)],
        // It looks at those after it, which stay as they are, and does them.
        Insn::StepNext { .. } => match program.steps_over(pc) {
            Some((read, done)) => vec![read + 1, done],
            None => vec![pc + 1],
        },
        Insn::Jump { target } => vec![target as usize],
        Insn::JumpIfNotLess { target, .. }
        | Insn::JumpIfNotGreater { target, .. }
        | Insn::JumpIfNotLessNum { target, .. }
        | Insn::JumpIfNotStrictEq { target, .. }
        | Insn::JumpIfStrictEq { target, .. }
        | Insn::JumpIfNotIs { target, .. }
        | Insn::JumpIfIs { target, .. }
        | Insn::JumpIfOrder { target, .. } => vec![pc + 1, to(target)],
        Insn::AddLoop { body, .. } | Insn::IncLoop { body, .. } => vec![pc + 1, pc + 2, to(body)],
        Insn::Return { .. } | Insn::ReturnIs { .. } => vec![],
        _ => vec![pc + 1],
    })
}

impl Region {
    /// All of function `info`, but for what is declined: that is left to the interpreter. `declined` says
    /// so of an instruction, or nothing when what the `sites` found is not to count either.
    pub(super) fn of_function(program: &Program, sites: &[Site], info: FuncInfo, declined: impl Fn(usize) -> Option<bool>) -> Option<Self> {
        // What calls it has 16 bits for the size of its frame.
        if info.entry == FuncInfo::LATER || info.frame > u16::MAX.into() {
            return None;
        }
        let start = info.entry as usize;
        // Where the interpreter runs what code does not, it does these better: one that only passes
        // its call on leaves at once. One that only stores gets code too, for it may be a method:
        // without it, every call from code would leave, and its callers with it.
        let whole_way = one::everywhere();
        if !whole_way && (info.forwarding || info.frame > 1 << 12) {
            return None;
        }
        let mut names = Names::whole(sites);
        let mut found: BTreeMap<usize, Vec<Step>> = BTreeMap::new();
        let mut entries = BTreeSet::new();
        let mut quiet = BTreeSet::new();
        let mut next = vec![start];
        while let Some(pc) = next.pop() {
            if found.contains_key(&pc) {
                continue;
            }
            let from = place(pc, start);
            // There is no room for more: what is not looked at yet is done by itself.
            if found.len() >= MOST_OF_ALL || entries.len() >= MOST_OF_ALL {
                found.insert(pc, vec![Step { from, leave: from, op: Op::Leave }]);
                continue;
            }
            // A property that is an accessor, as far as is known, is a call.
            let known = declined(pc);
            let gets = known.and_then(|_| read_by_getter(program, sites, pc, from, &mut names));
            let made = if gets.is_some() { gets } else if known == Some(true) { None } else { steps(program, pc, start, &mut names) };
            let steps = match made {
                Some(steps) => {
                    match steps.last()?.op {
                        Op::Call { callee, .. } => {
                            let back = pc + callee.takes() as usize;
                            entries.insert(back);
                            next.push(back);
                        }
                        // Where the constructor returns to, and where all of it is done.
                        Op::New { .. } => {
                            entries.extend([pc + 2, pc + 3]);
                            next.extend([pc + 2, pc + 3]);
                        }
                        // What catches is gone to from anywhere.
                        Op::TryEnter { target: to, .. } => {
                            let catches = start.wrapping_add_signed(to as isize);
                            entries.insert(catches);
                            next.extend([catches, pc + 1]);
                        }
                        Op::StepInto { item, done, .. } => {
                            let all = [item, done].map(|to| start.wrapping_add_signed(to as isize));
                            entries.extend(all);
                            next.extend(all);
                        }
                        Op::Yield { .. } => {
                            entries.insert(pc + 1);
                            next.push(pc + 1);
                        }
                        Op::Switch { table, .. } | Op::SwitchText { table, .. } => {
                            let Cases { cases, default } = &names.switches[table as usize];
                            let all = cases.iter().map(|&(_, to)| to).chain([*default]);
                            next.extend(all.map(|to| start.wrapping_add_signed(to as isize)));
                        }
                        _ => next.extend(after(&steps, pc, start)),
                    }
                    steps
                }
                None => {
                    let after = after_left(program, pc)?;
                    entries.extend(&after);
                    next.extend(after);
                    let op = match program.insn(pc)? {
                        Insn::Yield { .. } | Insn::Suspend { .. } => Op::Cross { enters: false },
                        Insn::StepNext { .. } if program.steps_over(pc).is_some() => Op::Cross { enters: true },
                        _ => Op::Leave,
                    };
                    vec![Step { from, leave: from, op }]
                }
            };
            if one::everywhere() {
                let after = one::after_left_alone(program, pc, start, &steps);
                quiet.extend(&after);
                next.extend(after);
            }
            // The interpreter is at a loop's start when that had no steps left.
            for to in steps.iter().flat_map(|step| step.op.targets()).filter(|&to| to <= from) {
                entries.insert(start.wrapping_add_signed(to as isize));
            }
            found.insert(pc, steps);
            // One with more would keep others waiting for long.
            if !whole_way && found.len() > MOST {
                return None;
            }
        }
        let mut all: Vec<Step> = Vec::new();
        let mut places = BTreeMap::new();
        for (pc, steps) in found {
            places.insert(place(pc, start), all.len() as u32);
            all.extend(steps);
        }
        let quiet: Vec<i32> = quiet.difference(&entries).map(|&pc| place(pc, start)).collect();
        let mut entries: Vec<i32> = entries.into_iter().map(|pc| place(pc, start)).collect();
        entries.extend(&quiet);
        entries.sort_unstable();
        let mut labels: BTreeSet<i32> = all.iter().flat_map(|step| step.op.targets()).collect();
        labels.extend(names.switches.iter().flat_map(|table| table.cases.iter().map(|&(_, to)| to).chain([table.default])));
        labels.extend(&entries);
        labels.insert(0);
        let labels = labels.into_iter().filter_map(|to| Some((to, *places.get(&to)?))).collect();
        // Every slot is in the frame the code is entered with.
        let used = all.iter().flat_map(|step| step.op.sources().chain(step.op.dst())).max().map_or(0, |slot| u32::from(slot) + 1);
        if used > info.frame || (!one::everywhere() && names.lists.len() > MOST) || names.lists.iter().any(|&slot| u32::from(slot) >= info.frame) || entries.len() >= usize::from(u16::MAX) - 2 {
            return None;
        }
        let function = Frame { params: info.params, captures: info.captures, cleared: info.cleared, slots: info.frame, counting: info.counting };
        Some(Self {
            only: None,
            steps: all,
            labels,
            slots: info.frame,
            globals: names.globals,
            sites: names.used,
            function: Some(function),
            entries,
            quiet,
            lists: names.lists,
            switches: names.switches,
            values: names.values,
            guesses: None,
        })
    }

    /// Whether going into the code at `place` is worth the way, which is as long as a few
    /// instructions of the interpreter's: some way on from there has a call, or more than those
    /// before it leaves, also round a loop.
    fn worth(&self, place: i32) -> bool {
        const FEW: u32 = 16;
        if self.quiet.binary_search(&place).is_ok() {
            return false;
        }
        let label = |place: i32| self.labels.binary_search_by_key(&place, |&(place, _)| place).ok().map(|at| self.labels[at].1 as usize);
        // Where there is more to look at, and how many steps that is on.
        let mut next: Vec<(usize, u32)> = label(place).map(|at| (at, 0)).into_iter().collect();
        let mut seen = BTreeSet::new();
        while let Some((at, count)) = next.pop() {
            let Some(step) = self.steps.get(at) else { continue };
            match step.op {
                Op::Leave | Op::Throw | Op::Cross { enters: false } | Op::Yield { .. } | Op::Return { .. } | Op::ReturnIs { .. } => continue,
                Op::Call { .. } | Op::New { .. } | Op::Cross { enters: true } | Op::StepInto { .. } => return true,
                _ if count == FEW => return true,
                _ => {}
            }
            if !seen.insert((at, count)) {
                continue;
            }
            next.extend(step.op.targets().filter_map(label).map(|at| (at, count + 1)));
            match step.op {
                // To more places than are worth looking at.
                Op::Switch { .. } | Op::SwitchText { .. } => return true,
                op if !op.ends() => next.push((at + 1, count + 1)),
                _ => {}
            }
        }
        false
    }
}

/// Whether `insn`, a function's first, says that it only stores (see [crate::load::stores]).
fn only_stores(insn: Insn) -> bool {
    matches!(insn, Insn::This { stores, .. } if stores != crate::load::NO_INIT)
}

/// What of a function compiled code leaves to the interpreter ([Program::left_out]).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LeftOut {
    /// Its name, or nothing.
    pub function: String,
    /// The file, line and column it begins at.
    pub place: Option<(String, u32, u32)>,
    /// Each instruction by its name, with its line and column; or `function` alone, when none of it
    /// is compiled.
    pub instructions: Vec<(String, Option<(u32, u32)>)>,
}

/// A function with code.
struct Made {
    /// What it was made from is kept as long as the program: another may be on its way out of it.
    _native: Native,
    constants: Box<[u64]>,
    /// Of how many steps.
    steps: u32,
    /// Where a running function may go over into other code: its loops, from and to.
    loops: Vec<(i32, i32)>,
    /// What the second compiler made of it: for calls, and for one that runs a loop.
    tight: Option<examples::Tight>,
    over: Vec<examples::Tight>,
    /// The instructions its entries took the place of.
    patched: Vec<(u32, Insn)>,
    /// Where [Functions::ways] has it.
    ways: Vec<u32>,
}

#[derive(Default)]
struct State {
    /// How often each function was seen, by its entry; and how often it was asked for.
    heat: FastMap<u32, (u32, u32)>,
    made: FastMap<u32, Made>,
    /// The code and constants of functions that were made again.
    gone: Vec<Made>,
    /// The instructions left to the interpreter, though there is code for their kind.
    declined: FastMap<u32, ()>,
    /// For the second compiler: how far it is with each function; how often guesses failed at
    /// instructions, and how often that made it guess less; and its code that calls no longer
    /// go to.
    hot: FastMap<u32, examples::Hot>,
    missed: FastMap<u32, (u8, u8)>,
    dropped: Vec<examples::Tight>,
    resting: Vec<Rest>,
    /// How often each entry rested.
    rested: FastMap<u32, u32>,
}

/// The functions of a program that have code.
pub(crate) struct Functions {
    /// Tells it from every other program.
    id: OnceCell<u64>,
    /// By instruction, as long as the program's code.
    ways: OnceCell<Option<Box<[Cell<Way>]>>>,
    /// What they share.
    stubs: Cell<*const *const u8>,
    originals: OnceCell<Option<Table<Insn>>>,
    /// The instructions left at lately, and how often: those the code could not do, and calls.
    refused: Lately,
    calls: Lately,
    /// What was done at the entries that the interpreter came by lately.
    earned: OnceCell<Box<[Cell<(u32, u32, u64)>]>>,
    /// When the first of those that rest is to be tried again, in steps left; 0 when none rests.
    wakes: Cell<u64>,
    state: RefCell<State>,
}

/// An entry that the interpreter passes by for now: its `Insn::Loop`, and when it is there again.
struct Rest {
    pc: u32,
    entry: Insn,
    until: u64,
}

/// How often each of a few instructions was met, of those met lately.
struct Lately([Cell<(u32, u32, u64)>; 128]);

impl Default for Lately {
    fn default() -> Self {
        Self([const { Cell::new((0, 0, 0)) }; 128])
    }
}

impl Lately {
    /// Counts `pc`, with `left` steps left: when it was met `many` times, over how many steps.
    #[inline]
    fn count(&self, pc: usize, left: u64, many: u32) -> Option<u64> {
        let slot = &self.0[pc % self.0.len()];
        let (known, count, first) = slot.get();
        let (count, first) = if known == pc as u32 && count != 0 { (count + 1, first) } else { (1, left) };
        let enough = count == many;
        slot.set((pc as u32, if enough { 0 } else { count }, first));
        enough.then(|| first.saturating_sub(left))
    }
}

impl Default for Functions {
    fn default() -> Self {
        Self {
            id: OnceCell::new(),
            ways: OnceCell::new(),
            stubs: Cell::new(std::ptr::null()),
            originals: OnceCell::new(),
            refused: Lately::default(),
            calls: Lately::default(),
            earned: OnceCell::new(),
            wakes: Cell::new(0),
            state: RefCell::default(),
        }
    }
}

const NOWHERE: Way = Way { code: 0, constants: std::ptr::null() };

/// `len` times [NOWHERE], which takes no memory until it is written.
fn no_ways(len: usize) -> Option<Box<[Cell<Way>]>> {
    let layout = std::alloc::Layout::array::<Cell<Way>>(len).ok().filter(|layout| layout.size() != 0)?;
    // SAFETY: the layout is not empty, zero bytes are `NOWHERE`, and a `Box` of the slice frees
    // it with the same layout.
    unsafe {
        let start = std::alloc::alloc_zeroed(layout).cast::<Cell<Way>>();
        (!start.is_null()).then(|| Box::from_raw(std::ptr::slice_from_raw_parts_mut(start, len)))
    }
}

/// What the code of the function `region` is gets when it runs (see [Way::constants]).
fn constants(region: &Region) -> Box<[u64]> {
    let slots = region.function.map_or(0, |function| function.slots);
    let sites = region.sites.iter().map(|&site| site as u64 * layout::SITE as u64);
    let globals = region.globals.iter().map(|&cell| cell.into());
    [u64::from(slots)].into_iter().chain(sites).chain(globals).chain(region.values.iter().copied()).collect()
}

/// What a function's code is made for, on its way there and back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asked {
    program: u64,
    entry: u32,
}

/// How a function's code left, or that of one it called.
pub(crate) enum Out {
    /// Goes on at the instruction.
    At(usize),
    /// Goes on by the interpreter alone, or nothing would change.
    Here,
    /// The same, after a collection.
    Due(usize),
    /// The instruction failed: `Heap::failed`.
    Failed(usize),
    /// The last frame of the run returned this, and the run is over: a task that it was has ended.
    Last(Val),
    NoSteps { from: usize, to: usize },
    /// Of [Vm::run_only]: the dispatch loop does the instruction.
    Alone(usize),
    /// The same: the run is over, with this, or with `Heap::failed`, which nothing in it catches.
    Ended(Val),
    Uncaught,
}

impl Functions {
    fn id(&self) -> u64 {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        *self.id.get_or_init(|| NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }

    pub(super) fn original(&self, at: u32) -> Option<Insn> {
        self.originals.get()?.as_ref()?.get((at & !FIRST) as usize).copied()
    }

    /// Puts an `Insn::Loop` in place of the instruction in `cell`, with `kind`. False without room.
    fn patch(&self, cell: &Cell<Insn>, kind: u32) -> bool {
        let Some(originals) = self.originals.get_or_init(|| Table::with_room(ENTRIES)).as_ref().filter(|table| table.room() != 0) else { return false };
        let insn = cell.replace(Insn::Loop { at: ENTRY | kind | originals.len() as u32 });
        originals.push_all(vec![insn]);
        true
    }

    /// How many functions have code.
    pub(super) fn len(&self) -> usize {
        self.state.borrow().made.len()
    }

    /// Gives the function at `asked` its code.
    fn install(&self, code: &[Cell<Insn>], asked: Asked, region: &Region, native: Native) {
        let Some(ways) = self.ways.get_or_init(|| no_ways(code.len())) else { return };
        let (Some(_), Some((stubs, body))) = (region.function, native.function()) else { return };
        if body as u64 >> ways::SHIFT != 0 {
            return;
        }
        self.remove(code, asked.entry);
        self.stubs.set(stubs);
        let start = asked.entry as usize;
        let constants = constants(region);
        let loops = region.heads().into_iter().filter_map(|(_, head)| Some((head, region.loop_end(head)?))).collect();
        let mut made = Made { _native: native, constants, steps: region.steps.len() as u32, loops, tight: None, over: Vec::new(), patched: Vec::new(), ways: Vec::new() };
        // A `new` without a frame reads the instructions of one that only stores.
        let is_read = code.get(start).is_some_and(|cell| only_stores(cell.get()));
        let all = region.entries.iter().enumerate().map(|(at, &to)| (to, ways::ENTRIES + at as u64));
        // Its start last: that one is a call's, also when a jump goes there.
        for (to, way) in all.chain([(0, ways::CALL)]) {
            let pc = start.wrapping_add_signed(to as isize);
            let (Some(cell), Some(slot)) = (code.get(pc), ways.get(pc)) else { continue };
            slot.set(Way { code: body as u64 | way << ways::SHIFT, constants: made.constants.as_ptr() });
            made.ways.push(pc as u32);
            let insn = cell.get();
            if !is_read && !matches!(insn, Insn::Loop { .. }) && region.worth(to) && self.patch(cell, 0) {
                made.patched.push((pc as u32, insn));
            }
        }
        self.state.borrow_mut().made.insert(asked.entry, made);
    }

    /// The way into the code there is at `pc`.
    fn way(&self, pc: usize) -> Way {
        self.ways.get().and_then(Option::as_ref).and_then(|ways| ways.get(pc)).map_or(NOWHERE, Cell::get)
    }

    /// Counts that the interpreter went into the code at `pc`, which then took `spent` steps: whether that
    /// is too little for the way there and back, as it is where the code calls functions that have none yet.
    #[inline]
    fn too_little(&self, pc: usize, spent: u64) -> bool {
        let slot = &self.earned.get_or_init(|| vec![Cell::new((0, 0, 0)); LOOKED_AT].into())[pc % LOOKED_AT];
        let (known, count, all) = slot.get();
        let (count, all) = if known == pc as u32 { (count + 1, all + spent) } else { (1, spent) };
        let enough = count == TRIED;
        slot.set((pc as u32, if enough { 0 } else { count }, if enough { 0 } else { all }));
        enough && all < u64::from(TRIED) * EARNS
    }

    /// Has the interpreter pass by the entry at `pc`, with `left` steps left, each time for longer. Code
    /// that calls the function, or returns to it, goes on in its code as before.
    #[cold]
    #[inline(never)]
    fn rest(&self, code: &[Cell<Insn>], pc: usize, left: u64) {
        let entry = code[pc].get();
        let Insn::Loop { at } = entry else { return };
        let Some(original) = self.original(at & !ENTRY).filter(|_| at & ENTRY != 0 && at & FIRST == 0) else { return };
        code[pc].set(original);
        let mut state = self.state.borrow_mut();
        let times = state.rested.entry(pc as u32).or_default();
        let until = left.saturating_sub(RESTS << *times);
        *times = (*times + 1).min(LONGEST);
        state.resting.push(Rest { pc: pc as u32, entry, until });
        self.wakes.set(self.wakes.get().max(until));
    }

    /// Puts the entries back that have rested enough.
    #[cold]
    #[inline(never)]
    fn wake(&self, code: &[Cell<Insn>], left: u64) {
        let state = &mut *self.state.borrow_mut();
        for Rest { pc, entry, .. } in state.resting.extract_if(.., |rest| rest.until >= left) {
            let cell = &code[pc as usize];
            // Its code can be gone, or have been made again, which put its own entry there.
            if self.way(pc as usize).code != 0 && !matches!(cell.get(), Insn::Loop { .. }) {
                cell.set(entry);
            }
        }
        self.wakes.set(state.resting.iter().map(|rest| rest.until).max().unwrap_or(0));
    }

    fn remove(&self, code: &[Cell<Insn>], entry: u32) {
        let mut state = self.state.borrow_mut();
        let Some(made) = state.made.remove(&entry) else { return };
        // The second compiler's code goes with it, and is made again of the new.
        if let Some(hot) = state.hot.get_mut(&entry) {
            hot.asked = false;
            hot.over.clear();
        }
        for &(pc, original) in &made.patched {
            // Not where a loop's own code took its place since.
            if matches!(code[pc as usize].get(), Insn::Loop { at } if at & ENTRY != 0) {
                code[pc as usize].set(original);
            }
        }
        if let Some(Some(ways)) = self.ways.get() {
            made.ways.iter().for_each(|&pc| ways[pc as usize].set(NOWHERE));
        }
        state.gone.push(made);
    }
}

impl Program {
    /// The functions of the program's code that can be compiled, for doing so ahead of time.
    pub(super) fn function_regions(&self, sites: &[Site], first: usize) -> Vec<Region> {
        self.funcs.iter().skip(first).filter_map(|info| Region::of_function(self, sites, info.get(), |_| None)).collect()
    }

    /// What of each of the program's functions compiled code leaves to the interpreter, always: for
    /// a program that is to run without one. Those with nothing are left out. What was not read or
    /// lowered yet is not looked at, and an instruction that is compiled can still leave, for
    /// operands it has no way for.
    pub fn left_out(&self) -> Vec<LeftOut> {
        self.left_out_of(|_| true)
    }

    /// [Program::left_out] of the functions that `which` picks by their number, which is that in the
    /// [vela_ir::Module] the program was made of.
    pub fn left_out_of(&self, which: impl Fn(usize) -> bool) -> Vec<LeftOut> {
        self.left_out_with(&self.sites, which, |func| self.fn_meta.get(func))
    }

    fn left_out_with<'a>(&'a self, sites: &[Site], which: impl Fn(usize) -> bool, meta: impl Fn(usize) -> Option<&'a crate::heap::FnMeta>) -> Vec<LeftOut> {
        let mut all = Vec::new();
        for (func, info) in self.funcs.iter().enumerate().filter(|&(func, _)| which(func)) {
            let info = info.get();
            let entry = info.entry as usize;
            if info.entry == FuncInfo::LATER || matches!(self.insn(entry), None | Some(Insn::Undecoded {})) {
                continue;
            }
            let place = |pc: usize| self.frame(pc).map(|frame| (frame.file, frame.line, frame.column));
            let instructions = match Region::of_function(self, sites, info, |_| None) {
                Some(region) => {
                    let left = region.steps.iter().filter(|step| matches!(step.op, Op::Leave | Op::Cross { .. } | Op::StepInto { .. } | Op::Yield { .. }));
                    let named = |step: &Step| {
                        let pc = entry.wrapping_add_signed(step.from as isize);
                        let insn = format!("{:?}", self.insn(pc)?);
                        let name = insn.split(' ').next().unwrap_or_default().to_string();
                        Some((name, place(pc).map(|(_, line, column)| (line, column))))
                    };
                    left.filter_map(named).collect()
                }
                None => vec![("function".to_string(), None)],
            };
            if !instructions.is_empty() {
                let name = meta(func).map(|meta| String::from_utf16_lossy(meta.name.units(self.pool().units))).unwrap_or_default();
                all.push(LeftOut { function: name, place: place(entry), instructions });
            }
        }
        all
    }

    /// Has the functions `which` ask for code made ahead of time when they first run.
    fn await_first_run(&self, which: std::ops::Range<usize>) {
        for info in &self.funcs[which] {
            let entry = info.get().entry;
            let Some(cell) = self.code.get(entry as usize).filter(|_| entry != FuncInfo::LATER) else { continue };
            // Those that are read when they run, and those run by looking at them.
            let stays = match cell.get() {
                Insn::Undecoded {} | Insn::Loop { .. } => true,
                insn => only_stores(insn),
            };
            if !stays && !self.natives.functions.patch(cell, FIRST) {
                return;
            }
        }
    }

    /// How many of its functions have been given machine code.
    pub fn native_functions(&self) -> usize {
        self.natives.functions.len()
    }
}

impl Vm {
    /// What can be compiled of a file that a program loads while it runs, as `require` does, with all
    /// its functions: the arguments are those of [crate::api::Cx::load_ir_module]. It is loaded, and
    /// not run, beside `program`, which this ran.
    pub fn regions_of_loaded(
        &mut self,
        program: &Program,
        host: &dyn Host,
        module: vela_ir::Module,
        prelude_globals: u32,
        late: Option<Box<dyn vela_ir::FunctionSource>>,
        shares: Option<vela_ir::Shares>,
    ) -> Result<Vec<Region>, RunError> {
        self.look_at_loaded(program, host, (module, prelude_globals, late, shares), |program, _, sites, code, first| program.regions_in(sites, code, first))
    }

    /// [Program::left_out] of a file that a program loads while it runs, as [Vm::regions_of_loaded].
    pub fn left_out_of_loaded(&mut self, program: &Program, host: &dyn Host, module: vela_ir::Module, prelude_globals: u32, late: Option<Box<dyn vela_ir::FunctionSource>>, shares: Option<vela_ir::Shares>) -> Result<Vec<LeftOut>, RunError> {
        self.look_at_loaded(program, host, (module, prelude_globals, late, shares), |program, heap, sites, _, first| {
            program.left_out_with(sites, |func| func >= first, |func| heap.fn_meta(program.pool(), program.func_base + func as u32))
        })
    }

    /// Loads a file with all its functions, and gives what `look` finds in the code and the functions
    /// that each program got by it.
    fn look_at_loaded<T>(
        &mut self,
        program: &Program,
        host: &dyn Host,
        (module, prelude_globals, late, shares): (vela_ir::Module, u32, Option<Box<dyn vela_ir::FunctionSource>>, Option<vela_ir::Shares>),
        look: impl Fn(&Program, &Heap, &[Site], std::ops::Range<usize>, usize) -> Vec<T>,
    ) -> Result<Vec<T>, RunError> {
        let sizes = |vm: &Self| -> Vec<(usize, usize)> { [program].into_iter().chain(vm.dynamic_programs.iter().map(|program| &**program)).map(|program| (program.filled.get(), program.funcs.len())).collect() };
        let before = sizes(self);
        self.load_dynamic_module(program, host, module, prelude_globals, late, shares)?;
        self.compile_all_late(program, host);
        let programs = [program].into_iter().chain(self.dynamic_programs.iter().map(|program| &**program));
        let found = programs.enumerate().flat_map(|(at, program)| {
            let (code, funcs) = before.get(at).copied().unwrap_or_default();
            look(program, &self.heap, &self.sites, code..program.filled.get(), funcs)
        });
        Ok(found.collect())
    }

    /// Functions `which` were added to `program`, or it is about to start.
    pub(crate) fn await_first_run(&self, program: &Program, which: std::ops::Range<usize>) {
        if self.tier.as_ref().is_some_and(|tier| tier.when.is_only() || tier.compiler.has_ahead()) {
            program.await_first_run(which);
        }
    }

    /// The function whose first instruction is at `pc` runs for the first time: it gets the code that
    /// was made for it ahead of time. With [When::Only] it is made now when there is none.
    #[cold]
    #[inline(never)]
    pub(crate) fn first_run(&mut self, program: &Program, pc: usize) {
        let functions = &program.natives.functions;
        program.code[pc].set(program.known(pc));
        let Some(tier) = &mut self.tier else { return };
        let Some(info) = program.func_at(pc).and_then(|func| program.funcs.get(func as usize)) else { return };
        let asked = Asked { program: functions.id(), entry: info.get().entry };
        if tier.when.is_only() {
            functions.state.borrow_mut().heat.insert(asked.entry, (WARM, 0));
        }
        // As when it was made: nothing is known of what its sites find.
        let Some(region) = Region::of_function(program, &self.sites, info.get(), |_| None) else { return };
        if let Some(native) = tier.compiler.ahead(&region) {
            functions.state.borrow_mut().heat.insert(asked.entry, (WARM, 0));
            functions.install(&program.code, asked, &region, native);
        } else if tier.when.is_only() {
            tier.compiler.ask(asked, region, true);
            tier.put_made(program);
        }
    }

    /// Has the function around `pc`, which [Vm::run_only] came to, read and compiled if it was not.
    pub(super) fn code_here(&mut self, program: &Program, pc: usize) -> Result<(), RunError> {
        if matches!(program.code.get(pc).map(Cell::get), Some(Insn::Undecoded {})) {
            self.read_to_run(program, pc)?;
        }
        let functions = &program.natives.functions;
        if functions.way(pc).code != 0 {
            return Ok(());
        }
        let Some(info) = program.func_at(pc).and_then(|func| program.funcs.get(func as usize)) else { return Ok(()) };
        let entry = info.get().entry;
        let asked = functions.state.borrow().heat.get(&entry).is_some_and(|&(seen, _)| seen >= WARM);
        if !asked {
            self.first_run(program, entry as usize);
        }
        Ok(())
    }

    /// The same, for the entries that the interpreter passes by: those are tried again that rested enough.
    #[inline]
    pub(crate) fn wake_functions(&self, program: &Program, steps: u64) {
        let functions = &program.natives.functions;
        let left = self.heap.steps.saturating_add(steps);
        if functions.wakes.get() >= left {
            functions.wake(&program.code, left);
        }
    }

    /// A run at `pc` has just taken more steps: what was compiled since is put in place, and
    /// the functions it is in are counted.
    #[cold]
    #[inline(never)]
    pub(crate) fn warm_functions(&mut self, program: &Program, pc: usize, base: usize, steps: u64) {
        // In the loop of `forEach` and its kin the time goes into what that calls.
        let called = match program.insn(pc) {
            Some(Insn::EachNext { .. }) => self.regs.get(base + crate::each_reg::CALLEE).and_then(|&callee| self.function(callee)),
            _ => None,
        };
        let called = called.and_then(|(func, _)| program.funcs.get(program.is_local_func(func)? as usize)).map(|info| info.get().entry as usize);
        let pc = called.unwrap_or(pc);
        let Some(tier) = &mut self.tier else { return };
        let functions = &program.natives.functions;
        tier.put_made(program);
        // A run takes its first steps before any time went into it.
        let left = self.heap.steps.saturating_add(steps);
        let spent = tier.sampled.saturating_sub(left);
        if spent < SPENT && tier.when != When::Always {
            tier.sampled = tier.sampled.max(left);
            return;
        }
        tier.sampled = left;
        self.warm_tight(program, pc, base);
        let Some(tier) = &mut self.tier else { return };
        let callers = self.frames.iter().rev().take(CALLERS).map(|frame| frame.ret_pc as usize);
        let warm = if tier.when == When::Always { 1 } else { WARM };
        for pc in [pc].into_iter().chain(callers) {
            let Some(info) = program.func_at(pc).and_then(|func| program.funcs.get(func as usize)) else { continue };
            let entry = info.get().entry;
            {
                let mut state = functions.state.borrow_mut();
                let (seen, _) = state.heat.entry(entry).or_default();
                *seen += 1;
                if *seen != warm {
                    continue;
                }
            }
            ask(tier, program, &self.sites, info.get());
        }
    }

    /// The function that the instruction at `pc` calls, if it is a call, is one that compiled code
    /// calls often: it is compiled too.
    #[cold]
    #[inline(never)]
    fn warm_callee(&mut self, program: &Program, pc: usize, base: usize) {
        let operand = |at: u32| program.operands.get(at as usize).copied();
        let slot = |slot: u32| self.regs.get(base + slot as usize).copied();
        let callee = match program.insn(pc) {
            Some(Insn::Call { args, .. }) => operand(args).map(Val::function),
            Some(Insn::CallValue { args, .. } | Insn::CallThis { args, .. } | Insn::CallSpread { args, .. }) => operand(args).and_then(slot),
            Some(Insn::CallMethod { args, .. } | Insn::CallMethodSpread { args, .. }) => operand(args).and_then(|site| {
                let site = self.sites.get(site as usize)?;
                self.heap.value_cached(slot(site.obj.into())?, site.ic)
            }),
            Some(Insn::ArmSuper {}) => match program.insn(pc + 1) {
                Some(Insn::CallThis { args, .. }) => operand(args).and_then(slot).and_then(|class| self.heap.constructor(class)),
                _ => None,
            },
            Some(Insn::NewObjectProto { callee, .. }) => slot(callee.into()).map(|class| self.heap.constructor(class).unwrap_or(class)),
            Some(insn) => match insn.plain() {
                Insn::GetProp { site, .. } => self.sites.get(site as usize).and_then(|site| self.heap.getter_cached(slot(site.obj.into())?, site.ic)),
                _ => None,
            },
            None => None,
        };
        let Some((func, _)) = callee.and_then(|callee| self.function(callee)) else { return };
        let Some(info) = program.is_local_func(func).and_then(|local| program.funcs.get(local as usize)) else { return };
        self.ask_for(program, info.get());
    }

    /// Asks for the code of function `info`, which is gone into often, if nothing did. With
    /// [When::Only] each gets it where it first runs ([Vm::code_here]).
    fn ask_for(&mut self, program: &Program, info: FuncInfo) {
        let Some(tier) = self.tier.as_mut().filter(|tier| !tier.when.is_only()) else { return };
        {
            let mut state = program.natives.functions.state.borrow_mut();
            let (seen, _) = state.heat.entry(info.entry).or_default();
            // Asked for already.
            if *seen >= WARM {
                return;
            }
            *seen = WARM;
        }
        ask(tier, program, &self.sites, info);
    }

    /// Has the function around `pc` made again, without code for the instruction there.
    #[cold]
    #[inline(never)]
    fn decline(&mut self, program: &Program, pc: usize) {
        let functions = &program.natives.functions;
        // With [When::Only] all code stays as it is.
        let Some(tier) = self.tier.as_mut().filter(|tier| !tier.when.is_only()) else { return };
        let Some(info) = program.func_at(pc).and_then(|func| program.funcs.get(func as usize)) else { return };
        {
            let mut state = functions.state.borrow_mut();
            state.declined.insert(pc as u32, ());
            let (_, made) = state.heat.entry(info.get().entry).or_default();
            *made += 1;
            if *made > REMADE {
                return;
            }
        }
        ask(tier, program, &self.sites, info.get());
    }

    /// Asks for the code of the function around `pc`, where code would have gone on often.
    #[cold]
    #[inline(never)]
    fn warm_here(&mut self, program: &Program, pc: usize) {
        if let Some(info) = program.func_at(pc).and_then(|func| program.funcs.get(func as usize)) {
            self.ask_for(program, info.get());
        }
    }

    /// The way on in the code at `at`, in this frame of the stack there is now, which `context` then
    /// has. `None`: it is the interpreter's, which collects first when that is due.
    #[inline]
    fn goes_on(&mut self, program: &Program, limits: &Limits, context: &mut Context, at: usize, (base, top): (usize, usize)) -> Option<Way> {
        if program.natives.functions.way(at).code == 0 && self.runs_only() {
            // What fails here fails again in [Vm::run_only], which has the error thrown.
            let _ = self.code_here(program, at);
        }
        self.reserve(top + ABOVE);
        self.stack_of(context, limits, base..top);
        // SAFETY: the context is the one of the code that runs.
        unsafe { made(context, &mut self.heap) };
        let functions = &program.natives.functions;
        let way = functions.way(at);
        // SAFETY: the constants of code that is there start with the slots of its frame.
        let known = way.code != 0 && unsafe { *way.constants } == context.slots;
        if !known && functions.calls.count(at, self.heap.steps + context.steps, CALLED).is_some() {
            self.warm_here(program, at);
        }
        (known && context.due == 0 && !self.realms && self.current_realm == Val::UNDEFINED && !self.runs_again(base, at)).then_some(way)
    }

    /// Has `context` go on in the frame `at` of the stack there is now.
    #[inline]
    fn stack_of(&mut self, context: &mut Context, limits: &Limits, at: Range<usize>) {
        let regs: *mut u64 = self.regs.as_mut_ptr().cast();
        context.regs = regs;
        (context.frame, context.slots) = (regs.wrapping_add(at.start), at.len() as u64);
        // There are as many above every frame.
        context.last_top = regs.wrapping_add(self.regs.len() - ABOVE);
        context.frames = self.frames.as_mut_ptr().cast();
        let depth = self.frames.len();
        context.depth = depth as u64;
        context.deepest = self.frames.capacity().min(limits.call_depth) as u64;
        context.below = self.outer_depth as u64;
        // What was called may have loaded a file.
        (context.sites, context.site_count) = (self.sites.as_mut_ptr().cast(), self.sites.len() as u64);
        context.inherited = self.heap.proto_indices.into();
    }

    /// Gives each generator that code was visiting the `Vm`'s stack, as [Vm::resume] would have:
    /// the code left in the innermost.
    #[cold]
    #[inline(never)]
    fn settle(&mut self, program: &Program, context: &mut Context) {
        let mut visits = std::mem::take(&mut self.visits);
        for visit in visits.drain(..) {
            let from = visit.from as usize;
            let (ret_pc, dst, step) = if visit.looped {
                let (read, done) = program.steps_over(from).expect("it was compiled as one");
                let (Some(Insn::CallThis { dst, .. }), Some(Insn::GetProp { dst: value, .. } | Insn::GetPropGet { dst: value, .. })) = (program.insn(from + 1), program.insn(read)) else {
                    unreachable!("it was compiled as one")
                };
                (visit.from + 2, dst.into(), Some(crate::task::Step { dst: value, value: (read + 1) as u32, done: done as u32 }))
            } else {
                (visit.from, visit.dst, None)
            };
            // SAFETY: as in `run_native`, of the stack the visit interrupted.
            unsafe { self.frames.set_len(visit.depth as usize) };
            let task = &mut self.heap.tasks.items[visit.task as usize];
            let Range { start: base, end: top } = visit.frame;
            task.resumer = crate::Frame { closure: 0, ret_pc, base, top, dst, realm: self.current_realm };
            task.step = step;
            task.top = top;
            task.depth = self.frames.len() as u32 + 1;
            self.outer_depth += task.depth as usize;
            std::mem::swap(&mut self.regs, &mut task.regs);
            std::mem::swap(&mut self.frames, &mut task.frames);
            std::mem::swap(&mut self.handlers, &mut task.handlers);
            std::mem::swap(&mut self.run_realm, &mut task.realm);
        }
        self.visits = visits;
        context.visiting = 0;
        context.handlers = (&raw mut self.handlers).cast();
    }

    /// Does the [Op::Cross] at `pc` of the frame `base..top`, as the interpreter does: where that
    /// goes on. `None`, with nothing done, when it is the interpreter's.
    fn cross(&mut self, program: &Program, limits: &Limits, pc: usize, base: usize, top: usize, steps: &mut u64) -> Option<Result<(usize, usize, usize), RunError>> {
        let insn = program.insn(pc)?;
        if let Insn::StepNext { iterator, next } = insn {
            let [iterator, next] = [iterator, next].map(|slot| self.regs[base + slot as usize]);
            let (read, done) = program.steps_over(pc)?;
            let (Insn::CallThis { dst, .. }, Insn::GetProp { dst: value, .. } | Insn::GetPropGet { dst: value, .. }) = (program.insn(pc + 1)?, program.insn(read)?) else { return None };
            if !self.heap.is_generator_next(next) {
                if !self.heap.is_builtin_next(next) {
                    return None;
                }
                return match self.heap.step_builtin(program.pool(), iterator, next) {
                    Ok(Ok(Some(item))) => {
                        self.regs[base + value as usize] = item;
                        Some(Ok((read + 1, base, top)))
                    }
                    Ok(Ok(None)) => Some(Ok((done, base, top))),
                    Ok(Err(())) => None,
                    Err(error) => Some(Err(error)),
                };
            }
            let left = steps.checked_sub(1)?;
            self.fault_pc = pc + 1;
            // What it resumes would go on after the call, as a stack trace and a `yield*` have it.
            let next = match self.resume_generator_next_direct(program, iterator, Val::UNDEFINED, dst, pc + 2, base, top, limits) {
                Ok(next) => next?,
                Err(error) => return Some(Err(error)),
            };
            *steps = left;
            self.heap.tasks.set_step(crate::task::Step { dst: value, value: (read + 1) as u32, done: done as u32 });
            return Some(Ok(next));
        }
        let called = match insn {
            Insn::CallValue { dst, args } => Some((self.regs[base + program.operands[args as usize] as usize], Val::UNDEFINED, args + 1, dst)),
            Insn::CallThis { dst, args } if !self.heap.construct_call => {
                let [callee, this] = [0, 1].map(|at| self.regs[base + program.operands[args as usize + at] as usize]);
                Some((callee, this, args + 2, dst))
            }
            Insn::CallMethod { dst, args } => {
                let site = self.sites[program.operands[args as usize] as usize];
                let target = self.regs[base + site.obj as usize];
                Some((self.heap.value_cached(target, site.ic)?, target, args + 1, dst))
            }
            _ => None,
        };
        if let Some((callee, this, args, dst)) = called {
            // What is no plain call of a function is the interpreter's: it knows what to say of it.
            if !callee.is_function() || self.heap.needs_new(callee) || self.heap.class_call(callee).is_some() || self.runs_again(base, pc) {
                return None;
            }
            let host = self.active_host?;
            let left = steps.checked_sub(1)?;
            *steps = left;
            self.fault_pc = pc;
            let argc = self.pass_args(program, args, base, top);
            let call = crate::Call { callee, this, args, dst, left: false };
            // SAFETY: the host outlives the run it is the host of.
            let made = self.make_call(program, unsafe { &*host }, *limits, call, argc, base, top, pc + 1);
            return Some(made.map(|made| match made {
                crate::Made::Value(value) => {
                    self.regs[base + dst as usize] = value;
                    (pc + 1, base, top)
                }
                crate::Made::Entered { pc, base, top } => {
                    // It may have code that there was no room to call.
                    self.reserve(top + ROOM);
                    if self.frames.capacity() < self.frames.len() + CALLS_OF_ONE {
                        self.frames.reserve(CALLS_OF_ONE);
                    }
                    (pc, base, top)
                }
            }));
        }
        if let Insn::Throw { src } = insn {
            // One that nothing here catches is the interpreter's.
            if self.handlers.is_empty() {
                return None;
            }
            self.fault_pc = pc;
            return Some(self.throw_value(program, self.regs[base + src as usize], *limits));
        }
        // Done whole, and back here at the instruction after it, or in what it resumed.
        if matches!(insn, Insn::Resume { .. }) {
            return match self.switch_stack(program, limits, insn, Place { pc, base, top }) {
                Ok(Did::At(Place { pc, base, top })) => Some(Ok((pc, base, top))),
                Ok(_) => None,
                Err(error) => Some(Err(error)),
            };
        }
        // The last frame of a run ends that.
        if self.frames.is_empty() && !(self.in_task() && self.heap.tasks.items[*self.heap.tasks.running.last()? as usize].resumer.ret_pc != u32::MAX) {
            return None;
        }
        match insn {
            Insn::Suspend { dst, src } => self.suspend(program, self.regs[base + src as usize], dst, pc + 1, base, top).transpose(),
            Insn::Yield { dst, src } => match self.yield_step(program, self.regs[base + src as usize], dst, pc + 1, base, top) {
                Ok(crate::YieldStep::Drained) => Some(Ok((pc + 1, base, top))),
                Ok(crate::YieldStep::Suspended(pc, base, top)) => Some(Ok((pc, base, top))),
                Ok(crate::YieldStep::Return(_)) => None,
                Err(error) => Some(Err(error)),
            },
            _ => None,
        }
    }

    /// Runs the code there is at `pc` for the frame `base..top`, and moves both to the frame it
    /// left in. `None`: there is none, or not for this.
    #[inline]
    pub(crate) fn run_native(&mut self, program: &Program, limits: &Limits, pc: usize, base: &mut usize, top: &mut usize, steps: &mut u64) -> Option<Out> {
        let functions = &program.natives.functions;
        let way = functions.ways.get()?.as_ref()?.get(pc)?.get();
        // Calls and returns between realms are the interpreter's.
        if way.code == 0 || self.realms || self.current_realm != Val::UNDEFINED {
            return None;
        }
        // SAFETY: the constants of code that is there start with the slots of its frame.
        let slots = unsafe { *way.constants } as usize;
        if *top - *base != slots {
            return None;
        }
        let lowest = super::fails::lowest()?;
        self.reserve(*top + ABOVE);
        let depth = self.frames.len();
        // As many as there is memory for: more may be made on the way.
        let (ready, states, stored) = self.heap.ready_for_code();
        let (cells, cell_count) = (self.heap.cells.start_mut().cast(), self.heap.cells.room() as u64);
        let regs: *mut u64 = self.regs.as_mut_ptr().cast();
        // SAFETY: the frame is inside the registers.
        let frame = unsafe { regs.add(*base) };
        let mut context = Context {
            frame,
            steps: *steps,
            cells,
            cell_count,
            arrays: self.heap.arrays.start_mut().cast(),
            objects: self.heap.objects.start_mut().cast(),
            values: self.heap.slots.data.as_mut_ptr().cast(),
            sites: self.sites.as_mut_ptr().cast(),
            inherited: self.heap.proto_indices.into(),
            regs,
            // SAFETY: there are as many above this frame.
            last_top: unsafe { regs.add(self.regs.len() - ABOVE) },
            frames: self.frames.as_mut_ptr().cast(),
            depth: depth as u64,
            deepest: self.frames.capacity().min(limits.call_depth) as u64,
            this: (&raw mut self.this_arg).cast(),
            callee: (&raw mut self.callee).cast(),
            mode: (&raw mut self.resume_mode).cast(),
            visits: (&raw mut self.visits).cast(),
            most: limits.call_depth as u64,
            below: self.outer_depth as u64,
            targets: self.heap.targets.start().cast(),
            likes: self.heap.targets.likes().cast(),
            ways: functions.ways.get()?.as_ref()?.as_ptr().cast(),
            captured: self.heap.captured.data.as_ptr(),
            chains: self.heap.chain_counts().cast(),
            shared: self.heap.shared_tables().0,
            written: self.heap.shared_tables().1,
            ready,
            states,
            stored,
            constructing: self.heap.construct_call.into(),
            stubs: functions.stubs.get(),
            slots: slots as u64,
            due: 0,
            world: self.heap.world(),
            site_count: self.sites.len() as u64,
            constructor: 0,
            heap: (&raw mut self.heap).cast(),
            vm: (&raw mut *self).cast(),
            limits: (&raw const *limits).cast(),
            program: (&raw const *program).cast(),
            helpers: &HELPERS,
            strs: program.pool().strs.as_ptr().cast(),
            views: self.heap.buffers.elements_start().cast(),
            handlers: (&raw mut self.handlers).cast(),
            lowest,
            ..Context::NONE
        };
        // SAFETY: `Native::of_function`'s contract, as in what follows: where there is code there
        // are stubs.
        let shim = unsafe { std::mem::transmute::<*const u8, Shim>(*context.stubs) };
        let (mut way, mut at, mut crossed) = (way, pc, false);
        let gives = loop {
            let which = (way.code >> ways::SHIFT).max(ways::START);
            let code = (way.code & ((1 << ways::SHIFT) - 1)) as *const u8;
            // SAFETY: the frame is one of the function's, as its size says and the interpreter being
            // at this instruction of it; what the code calls has frames in the registers up to
            // their end, and records in `frames` up to its capacity. The heap is borrowed for
            // the call, and does not move in it.
            let gave = unsafe { shim(&mut context, context.frame, at as u64, way.constants, which, 0, 0, code) };
            if !context.moved.is_null() {
                // SAFETY: the code left with the frame as it knew it.
                let base = unsafe { context.frame.offset_from(context.moved) };
                context.frame = context.regs.wrapping_offset(base);
                context.moved = std::ptr::null_mut();
            }
            if !self.visits.is_empty() {
                self.settle(program, &mut context);
                crossed = true;
            }
            // SAFETY: the code wrote those records it added, each a whole `crate::Frame`.
            unsafe { self.frames.set_len(context.depth as usize) };
            if gave.how != left::RETURNED && !matches!(gave.how >> 32, left::CROSSES | left::PLANNED) {
                break gave.how;
            }
            // SAFETY: the code leaves with a frame in the registers, and returns with the one it was
            // entered with.
            let here = unsafe { context.frame.offset_from(context.regs) } as usize;
            let value = Val::from_raw(gave.value);
            // It returned to who called it, whose code is not on the stack any more, or never was.
            if gave.how == left::RETURNED
                && let Some(caller) = self.frames.pop()
            {
                context.depth = self.frames.len() as u64;
                (context.frame, context.slots) = (context.regs.wrapping_add(caller.base as usize), u64::from(caller.top - caller.base));
                // SAFETY: the frame of a call under way is in the registers, and has the call's slot.
                unsafe { *context.frame.add(caller.dst as usize) = gave.value };
                at = caller.ret_pc as usize;
                way = functions.way(at);
                // SAFETY: as above, of the constants.
                #[cfg(feature = "threaded")]
                if way.code == 0
                    && context.steps != 0
                    && let Some(Insn::EachNext { kind }) = program.insn(at)
                {
                    // The loop of `forEach` and its kin: the next element, or what the method gives.
                    let mut frame = (caller.base as usize, caller.top as usize);
                    self.fault_pc = at;
                    if let Some(next) = crate::threaded::each_again(self, program, limits, &mut frame, kind, at) {
                        context.steps -= 1;
                        crossed = true;
                        at = next;
                        // The next element's call of the same function: only its record is new.
                        let slots = (frame.1 - frame.0) as u64;
                        if self.regs.as_mut_ptr().cast() == context.regs && frame.1 + ABOVE <= self.regs.len() && self.frames.as_mut_ptr().cast() == context.frames {
                            let again = functions.way(at);
                            // SAFETY: the constants of code that is there start with the slots of its frame.
                            if again.code != 0 && unsafe { *again.constants } == slots && !self.runs_again(frame.0, at) {
                                (context.frame, context.slots) = (context.regs.wrapping_add(frame.0), slots);
                                context.depth = self.frames.len() as u64;
                                way = again;
                                continue;
                            }
                        }
                        match self.goes_on(program, limits, &mut context, at, frame) {
                            Some(next) => way = next,
                            None => break left::DUE << 32 | at as u64,
                        }
                        continue;
                    }
                }
                // An instruction that runs again, with what it called JavaScript for, is the interpreter's.
                if way.code == 0 || self.runs_again(caller.base as usize, at) || unsafe { *way.constants } != context.slots {
                    break left::PLANNED << 32 | at as u64;
                }
                continue;
            }
            // Or to another stack, where there may be code to go on with as well.
            let end = here + context.slots as usize;
            let next = if gave.how == left::RETURNED {
                match self.in_task().then(|| self.return_from_task(program.func_base, value)).flatten() {
                    Some(next) => next,
                    None => {
                        (*steps, *base, *top) = (context.steps, here, end);
                        return Some(Out::Last(value));
                    }
                }
            } else {
                at = gave.how as u32 as usize;
                match self.cross(program, limits, at, here, end, &mut context.steps) {
                    Some(next) => next,
                    None => break left::PLANNED << 32 | at as u64,
                }
            };
            crossed = true;
            let (next, base, top) = match next {
                Ok(next) => next,
                Err(error) => {
                    self.heap.failed = Some(error);
                    (context.frame, context.regs) = (self.regs.as_mut_ptr().cast::<u64>().wrapping_add(here), self.regs.as_mut_ptr().cast());
                    break left::FAILED << 32 | at as u64;
                }
            };
            at = next;
            // The interpreter goes through an array quicker than this, for a callback that is not
            // worth going into.
            let small = !self.runs_only()
                && !matches!(program.code.get(at).map(Cell::get), Some(Insn::Loop { .. }))
                && self.frames.last().is_some_and(|frame| matches!(program.insn(frame.ret_pc as usize), Some(Insn::EachNext { .. })));
            match self.goes_on(program, limits, &mut context, at, (base, top)) {
                Some(next) if !small => way = next,
                _ => break left::DUE << 32 | at as u64,
            }
        };
        let stands = !crossed && context.steps == *steps && context.depth == depth as u64;
        let spent = steps.saturating_sub(context.steps);
        *steps = context.steps;
        // SAFETY: the code leaves with a frame in the registers.
        let left_in = unsafe { context.frame.offset_from(context.regs) } as usize;
        let same = left_in == *base;
        (*base, *top) = (left_in, left_in + context.slots as usize);
        let (to, how) = (gives as u32 as usize, gives >> 32);
        if how >= left::NO_STEPS {
            return Some(Out::NoSteps { from: (how - left::NO_STEPS) as usize, to });
        }
        let all = self.heap.steps + *steps;
        if functions.too_little(pc, spent) && self.tier.as_ref().is_some_and(|tier| tier.when == When::Hot) {
            functions.rest(&program.code, pc, all);
            // What it goes to has none: then there is less to come back from.
            self.warm_here(program, to);
        }
        match how {
            left::GUESSED => self.guess_failed(program, to, context.guesser),
            left::REFUSED if functions.refused.count(to, all, REFUSED).is_some_and(|steps| steps < u64::from(REFUSED) * OFTEN) => self.decline(program, to),
            left::PLANNED if functions.calls.count(to, all, CALLED).is_some() => {
                self.warm_callee(program, to, *base);
                // Or there was no room for what it calls: a generator's stack begins with its frame.
                self.reserve(*top + ROOM);
                self.frames.reserve(CALLS_OF_ONE);
            }
            left::DUE => return Some(Out::Due(to)),
            left::FAILED => return Some(Out::Failed(to)),
            _ => {}
        }
        Some(if to == pc && same && stands { Out::Here } else { Out::At(to) })
    }
}

impl Tier {
    /// Puts the functions of `program` in place that were made since.
    fn put_made(&mut self, program: &Program) {
        let functions = &program.natives.functions;
        let id = functions.id();
        while let Some(done) = self.compiler.finished() {
            self.ready.push(done);
        }
        for (asked, region, native) in self.ready.extract_if(.., |(asked, ..)| asked.program == id) {
            if let Some(native) = native {
                match region.guesses {
                    Some(_) => functions.install_tight(program, asked, &region, native),
                    None => functions.install(&program.code, asked, &region, native),
                }
            }
        }
    }
}

/// Asks for the code of function `info`.
fn ask(tier: &mut Tier, program: &Program, sites: &[Site], info: FuncInfo) {
    let functions = &program.natives.functions;
    let declined = |pc: usize| Some(functions.state.borrow().declined.contains_key(&(pc as u32)));
    let Some(region) = Region::of_function(program, sites, info, declined) else { return };
    tier.compiler.ask(Asked { program: functions.id(), entry: info.entry }, region, tier.when != When::Hot);
}

/// Where the fields are of what a call reads and writes (see [super::layout]).
pub mod layout_of_calls {
    use super::Known;
    use crate::Frame;
    use crate::heap::{COUNT, COUNTED};
    use std::mem::offset_of;

    /// The functions called lately: how many places there are, and what each has.
    pub const TARGETS: usize = crate::heap::targets::SLOTS;
    pub const TARGET: usize = size_of::<Known>();
    pub const TARGET_CALLEE: usize = offset_of!(Known, callee);
    pub const TARGET_IDENTITY: usize = offset_of!(Known, identity);
    pub const TARGET_ENTRY: usize = offset_of!(Known, entry);
    pub const TARGET_CAPTURES: usize = offset_of!(Known, caps_start);
    pub const TARGET_FRAME: usize = offset_of!(Known, frame);
    pub const FRAME: usize = size_of::<Frame>();
    pub const FRAME_CLOSURE: usize = offset_of!(Frame, closure);
    pub const FRAME_RETURN: usize = offset_of!(Frame, ret_pc);
    pub const FRAME_BASE: usize = offset_of!(Frame, base);
    pub const FRAME_TOP: usize = offset_of!(Frame, top);
    pub const FRAME_DST: usize = offset_of!(Frame, dst);
    pub const FRAME_REALM: usize = offset_of!(Frame, realm);
    /// The count of each prototype chain's changes.
    pub const CHAIN: usize = COUNT;
    pub const CHAIN_COUNT: usize = COUNTED;
    pub const ALL: [usize; 16] = [
        TARGETS, TARGET, TARGET_CALLEE, TARGET_IDENTITY, TARGET_ENTRY, TARGET_CAPTURES, TARGET_FRAME, FRAME, FRAME_CLOSURE, FRAME_RETURN, FRAME_BASE,
        FRAME_TOP, FRAME_DST, FRAME_REALM, CHAIN, CHAIN_COUNT,
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_entry(cell: &Cell<Insn>) -> Option<u32> {
        if let Insn::Loop { at } = cell.get() { Some(at) } else { None }
    }

    /// An entry that rests is back after that, unless its code is gone, or was made again with an entry of its own.
    #[test]
    fn an_entry_that_rests_comes_back_to_the_code_there_is() {
        let functions = Functions::default();
        let code: Vec<Cell<Insn>> = (0..4).map(|slot| Cell::new(Insn::Return { src: slot })).collect();
        let original = |at: usize| matches!(code[at].get(), Insn::Return { src } if src as usize == at);
        let ways = functions.ways.get_or_init(|| no_ways(code.len())).as_ref().unwrap();
        for (cell, way) in code.iter().zip(ways) {
            assert!(functions.patch(cell, 0));
            way.set(Way { code: 1, constants: std::ptr::null() });
        }
        let entries: Vec<_> = code.iter().map(is_entry).collect();
        let left = 1 << 40;
        (0..3).for_each(|at| functions.rest(&code, at, left));
        assert!((0..3).all(original) && is_entry(&code[3]) == entries[3]);
        // The code of the second is gone, and that of the third made again.
        ways[1].set(NOWHERE);
        assert!(functions.patch(&code[2], 0));
        let again = is_entry(&code[2]);
        assert!(again.is_some() && again != entries[2]);

        functions.wake(&code, left - RESTS + 1);
        assert!(original(0), "not yet");
        assert!(functions.wakes.get() == left - RESTS);
        functions.wake(&code, left - RESTS);
        assert_eq!(is_entry(&code[0]), entries[0]);
        assert!(original(1) && is_entry(&code[2]) == again);
        assert_eq!(functions.wakes.get(), 0);

        // The next time it is twice as long, and never longer than the longest.
        for times in [1, 2, 3, 4, 4, 4] {
            functions.rest(&code, 0, left);
            assert_eq!(functions.wakes.get(), left - (RESTS << times));
            functions.wake(&code, 0);
            assert_eq!(is_entry(&code[0]), entries[0]);
        }
    }
}
