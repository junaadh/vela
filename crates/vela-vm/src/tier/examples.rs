//! What the second compiler takes for granted of a function (vela-jit's `tight`), and when it is
//! asked for. There is no counting as code runs: where a run takes new steps and meets a function
//! that has code, or a call of one, the arguments of that call are looked at as examples.

use super::*;
use crate::ElementKind;
use crate::heap::{ClosureRec, Ic};

/// What a value is taken to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hint {
    /// A number in its integer form.
    Int,
    /// A number.
    Number,
    Bool,
}

/// What a site's cache found: on an object with structure `shape` the property is in `slot` of
/// `holder` (the object itself, or none when no object of the chain has it), and unless it is the
/// object's own, `chain` has changed `count` times.
#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub shape: u32,
    pub slot: u32,
    pub holder: u32,
    pub chain: u32,
    pub count: u32,
}

/// Of one step.
#[derive(Clone, Copy, Debug, Default)]
pub struct Guess {
    /// Of what it gives.
    pub result: Option<Hint>,
    /// Of a load: the variable has this value for good ([constant_of]).
    pub constant: Option<u64>,
    /// Of what it computes with, when those are taken to be numbers.
    pub operands: Option<Hint>,
    /// Whether arithmetic of whole numbers has stayed in them.
    pub ints: bool,
    pub found: Option<Found>,
    /// Of an element or a length: the example had an array or a string there.
    pub plain: bool,
    /// Of a call: which of [Guesses::inlines] is done in its place.
    pub inline: Option<u32>,
    /// Of a call: the function of `Math` that the example calls, which code does itself.
    pub like: Option<Like>,
    /// Of an element, a length or the getter of one: the example had a typed array of this kind.
    pub typed: Option<ElementKind>,
    /// Of a call that stays one: which of [Guesses::directs] the example calls.
    pub direct: Option<u32>,
}

/// A function whose code a call goes to without looking it up: what [Stub::Enter] would find in
/// the targets is known, and all of it holds for as long as the function's value is the same.
#[derive(Clone, Copy, Debug)]
pub struct Straight {
    /// The function's value, as the call has to find it.
    pub callee: u64,
    /// Where its instructions begin, which is where its code is looked up when the call runs: it
    /// may have been given up or made again since.
    pub entry: u32,
    /// What a record of its call has as the closure.
    pub identity: u64,
    /// Where its captured cells are, and the slots of its frame.
    pub captures: u32,
    pub frame: u32,
    /// For a call of a property: where that is.
    pub method: Option<Found>,
}

/// A function that is done where it is called. Until it has changed something but its own slots,
/// the caller leaves before the call wherever its code cannot go on, which then happens as any
/// does; after that it leaves inside the function, with the records that calls would have made.
#[derive(Clone, Debug)]
pub struct Inline {
    /// The function's value, as the call has to find it.
    pub callee: u64,
    /// Where its instructions begin, and what a record of its call has as the closure.
    pub entry: u32,
    pub identity: u64,
    /// It, or one put in it, changes what others see.
    pub writes: bool,
    /// For a call of a property: where that is.
    pub method: Option<Found>,
    /// Its captured variables' cells, as its slots after the parameters have them: the same for as
    /// long as the function's value is the same.
    pub captures: Vec<u64>,
    pub params: u32,
    pub cleared: u32,
    pub slots: u32,
    /// As [Region::steps] and [Region::labels], with the outermost function's [Region::globals],
    /// [Region::sites] and [Region::values].
    pub steps: Vec<Step>,
    pub labels: Vec<(i32, u32)>,
    /// As [Region::lists].
    pub lists: Vec<u16>,
    pub guesses: Guesses,
}

/// What code is made to take for granted.
#[derive(Clone, Debug)]
pub struct Guesses {
    /// The heap whose structures these are.
    pub world: u64,
    /// The code is of one loop of a function that runs: it is come into at the loops' heads, and
    /// not by calls. Apart from the calls' code, which is slower with ways in into the middle of
    /// its loops. What the frame had then, by slot, which the code begins with.
    pub over: Option<Vec<Option<Hint>>>,
    /// What tells that a call is of a closure with the variables that are taken as constants.
    pub closure: Option<Of>,
    /// Of each parameter, as the frame has them.
    pub params: Vec<Option<Hint>>,
    /// Of each of [Region::steps].
    pub steps: Vec<Guess>,
    pub inlines: Vec<Inline>,
    pub directs: Vec<Straight>,
    /// For tests: code of a function put in its caller that takes each call on a `this` which stays
    /// for a construction, and leaves there.
    pub constructs: bool,
}

/// The closures that code is for when it has their variables' values built in: each captured cell that
/// counts, by its slot; and when there is one such closure alone, that, which is sooner compared.
#[derive(Clone, Debug)]
pub struct Of {
    pub callee: Option<u64>,
    pub cells: Vec<(u16, u64)>,
}

/// How often a function with code is met before the second compiler is asked for it: its code
/// costs the compiler about as long again, which only what a program spends its time in pays.
const HOT: u32 = 32;
/// And so much more for each of its steps: the larger it is the longer that takes, and the later its
/// time is won back.
const HOT_A_STEP: u32 = 16;
/// What the second code of a function gains, in steps: for a call that is done where it stands. And
/// what it costs: for coming into it, and for each call that stays one.
const CALLED: u32 = 8;
const COMING: u32 = 2;
const KEPT: u32 = 3;
/// The most steps of a function that is put where it is called, how deep that goes, and the most that
/// all of those in one function have.
const SMALL: usize = 40;
const DEEP: u32 = 3;
const ROOM: usize = 240;
/// How often a guess at an instruction fails before the code is made again without it.
const GUESSES: u8 = 3;
/// How often it is made.
const MADE: u32 = 8;
/// The most steps of a function it is made of: a longer one spends its time in what it calls, and
/// its code takes the compiler long.
const LONGEST: usize = 200;

/// How often a function that is running a loop is met before it: what is left of that call is
/// what there is to gain, and the code is made beside the program.
const LOOPING: u32 = 128;

/// The second code of a function, which calls of it go to.
pub(super) struct Tight {
    _native: Native,
    _constants: Box<[u64]>,
    /// The way a call had before, which it has again without this.
    wide: Way,
    /// The loops a running function comes into it at, with the ways they had.
    heads: Vec<(u32, Way)>,
    /// It was made to guess wrong.
    wrong: bool,
}

/// How far the second compiler is with a function.
#[derive(Default)]
pub(super) struct Hot {
    met: u32,
    pub(super) asked: bool,
    /// The same of the code to go over into, and the loops that was asked for.
    looping: u32,
    pub(super) over: Vec<i32>,
    made: u32,
    /// Of the one asked for.
    wrong: bool,
}

/// A walk through a function with an example.
struct Walk<'a> {
    wrong: bool,
    /// See [Guesses::constructs].
    constructs: bool,
    /// The functions it is in, by where they begin: none is put in itself.
    within: &'a [u32],
    /// What functions put in others name, which goes after the outermost's.
    names: &'a mut Named,
    /// How many steps the outermost may still get.
    room: &'a mut usize,
    /// Of the outermost: which captured variables are the same in all its closures.
    same: &'a [bool],
}

/// [Region::globals], [Region::sites] and [Region::values].
#[derive(Clone)]
struct Named {
    globals: Vec<u32>,
    sites: Vec<u32>,
    values: Vec<u64>,
}

impl Named {
    fn of(region: &Region) -> Self {
        Self { globals: region.globals.clone(), sites: region.sites.clone(), values: region.values.clone() }
    }

    /// Puts what `steps` and `inlines` name by `own` after these, and has them name it there.
    fn take(&mut self, own: Self, steps: &mut [Step], inlines: &mut [Inline]) {
        rebase(steps, inlines, [self.globals.len(), self.sites.len(), self.values.len()].map(|len| len as u32));
        self.globals.extend(own.globals);
        self.sites.extend(own.sites);
        self.values.extend(own.values);
    }
}

/// The step with its slots moved up by `by`, when it is one that a function put where it is
/// called may have.
pub fn moved(op: Op, by: u16) -> Option<Op> {
    let slot = |slot: u16| slot + by;
    let operand = |operand: Operand| match operand {
        Operand::Slot(at) => Operand::Slot(at + by),
        int => int,
    };
    Some(match op {
        Op::Const { dst, bits } => Op::Const { dst: slot(dst), bits },
        Op::Move { dst, src } => Op::Move { dst: slot(dst), src: slot(src) },
        Op::Read { dst, src } => Op::Read { dst: slot(dst), src: slot(src) },
        Op::Write { first, dst, src } => Op::Write { first, dst: slot(dst), src: slot(src) },
        Op::Load { dst, from: from @ Variable::Global(_) } => Op::Load { dst: slot(dst), from },
        Op::Load { dst, from: Variable::Captured(cell) } => Op::Load { dst: slot(dst), from: Variable::Captured(slot(cell)) },
        Op::Store { first, to: to @ Variable::Global(_), src } => Op::Store { first, to, src: slot(src) },
        Op::Store { first, to: Variable::Captured(cell), src } => Op::Store { first, to: Variable::Captured(slot(cell)), src: slot(src) },
        Op::This { dst } => Op::This { dst: slot(dst) },
        Op::SetProperty { object, site, src } => Op::SetProperty { object: slot(object), site, src: slot(src) },
        Op::Element { dst, array, key } => Op::Element { dst: slot(dst), array: slot(array), key: slot(key) },
        Op::SetElement { array, key, src } => Op::SetElement { array: slot(array), key: slot(key), src: slot(src) },
        Op::Length { dst, object, site } => Op::Length { dst: slot(dst), object: slot(object), site },
        Op::ArrayLength { dst, array } => Op::ArrayLength { dst: slot(dst), array: slot(array) },
        Op::Return { src } => Op::Return { src: slot(src) },
        Op::ReturnIs { .. } | Op::Jump { .. } => op,
        Op::JumpOrder { orders, a, b, yes, no } => Op::JumpOrder { orders, a: operand(a), b: operand(b), yes, no },
        Op::Order { orders, dst, a, b } => Op::Order { orders, dst: slot(dst), a: operand(a), b: operand(b) },
        Op::Truthy { not, dst, src } => Op::Truthy { not, dst: slot(dst), src: slot(src) },
        Op::JumpTruthy { src, yes, no } => Op::JumpTruthy { src: slot(src), yes, no },
        Op::JumpIs { src, one, other, yes, no } => Op::JumpIs { src: slot(src), one, other, yes, no },
        Op::JumpNumber { src, yes, no } => Op::JumpNumber { src: slot(src), yes, no },
        Op::JumpTest { src, test, yes, no } => Op::JumpTest { src: slot(src), test, yes, no },
        Op::Arith { op, dst, a, b } => Op::Arith { op, dst: slot(dst), a: operand(a), b: operand(b) },
        Op::Bitwise { op, dst, a, b } => Op::Bitwise { op, dst: slot(dst), a: operand(a), b: operand(b) },
        Op::Negate { dst, src } => Op::Negate { dst: slot(dst), src: slot(src) },
        Op::Number { dst, src } => Op::Number { dst: slot(dst), src: slot(src) },
        Op::Property { dst, object, site } => Op::Property { dst: slot(dst), object: slot(object), site },
        Op::Call { dst, callee, args, count, spread: false } => {
            let callee = match callee {
                Callee::Known(at) => Callee::Known(at),
                Callee::Slot(at) => Callee::Slot(slot(at)),
                Callee::Method { object, site, like } => Callee::Method { object: slot(object), site, like },
                Callee::On { callee, this, like } => Callee::On { callee: slot(callee), this: slot(this), like },
                _ => return None,
            };
            Op::Call { dst: slot(dst), callee, args, count, spread: false }
        }
        _ => return None,
    })
}

/// A call's function and what is known of what it is given.
struct Example {
    /// For one that runs a loop: what all slots of its frame have, and the loop's head.
    frame: Vec<Val>,
    over: Option<i32>,
    /// What the slots of its captured variables have: the cells, where known.
    captures: Vec<Val>,
    info: FuncInfo,
    args: Vec<Val>,
    this: Option<Val>,
}

/// Moves the globals, sites and values that these name up by so many.
fn rebase(steps: &mut [Step], inlines: &mut [Inline], by: [u32; 3]) {
    let [globals, sites, values] = by;
    for step in steps {
        match &mut step.op {
            Op::Load { from: Variable::Global(at), .. } | Op::Store { to: Variable::Global(at), .. } => *at += globals,
            Op::Property { site, .. } | Op::SetProperty { site, .. } | Op::Length { site, .. } | Op::Call { callee: Callee::Method { site, .. }, .. } => *site += sites,
            Op::Call { callee: Callee::Known(at), .. } => *at += values,
            _ => {}
        }
    }
    for inline in inlines {
        rebase(&mut inline.steps, &mut inline.guesses.inlines, by);
    }
}

fn place_of(ic: Ic) -> Found {
    Found { shape: ic.shape, slot: ic.slot, holder: ic.holder, chain: ic.chain.id, count: ic.chain.count }
}

fn hint(value: Val) -> Option<Hint> {
    match Kind::of(value.raw_bits()) {
        Kind::Int => Some(Hint::Int),
        Kind::Float => Some(Hint::Number),
        Kind::Bool => Some(Hint::Bool),
        Kind::Other => None,
    }
}

/// `hint` after `missed` guesses that did not hold: whole numbers are taken to be any numbers,
/// and then nothing is guessed.
fn after(hint: Option<Hint>, missed: u8) -> Option<Hint> {
    match (missed, hint) {
        (0, hint) => hint,
        (1, Some(Hint::Int)) => Some(Hint::Number),
        _ => None,
    }
}

impl Functions {
    /// Takes the second code of the function at `entry` away.
    pub(super) fn drop_tight(&self, entry: u32) {
        let mut state = self.state.borrow_mut();
        let Some(made) = state.made.get_mut(&entry) else { return };
        let (tight, over) = (made.tight.take(), std::mem::take(&mut made.over));
        let Some(Some(ways)) = self.ways.get() else { return };
        if let Some(tight) = &tight {
            ways[entry as usize].set(tight.wide);
        }
        over.iter().flat_map(|over| &over.heads).for_each(|&(pc, way)| ways[pc as usize].set(way));
        // Calls of it may be under way.
        state.dropped.extend(tight.into_iter().chain(over));
    }

    /// Whether the second code of the function around `pc` is come into there.
    pub(crate) fn comes_in(&self, program: &Program, pc: usize) -> bool {
        let Some(info) = program.func_at(pc).and_then(|func| program.funcs.get(func as usize)) else { return false };
        self.state.borrow().made.get(&info.get().entry).is_some_and(|made| made.over.iter().any(|over| over.heads.iter().any(|&(head, _)| head as usize == pc)))
    }

    /// Gives the function at `asked` its second code, beside the first: for calls, or to go over
    /// into from its loops.
    pub(super) fn install_tight(&self, program: &Program, asked: Asked, region: &Region, native: Native) {
        let Some(Some(ways)) = self.ways.get() else { return };
        let (Some((_, body)), Some(way), Some(guesses)) = (native.function(), ways.get(asked.entry as usize), region.guesses.as_ref()) else { return };
        if body as u64 >> ways::SHIFT != 0 {
            return;
        }
        let mut state = self.state.borrow_mut();
        let wrong = state.hot.entry(asked.entry).or_default().wrong;
        let Some(made) = state.made.get_mut(&asked.entry) else { return };
        // One that came before is the program's to keep, and is not made twice.
        let over = guesses.over.is_some();
        let again = match region.heads().first() {
            Some(&(_, first)) if over => made.over.iter().any(|over| over.heads.iter().any(|&(pc, _)| pc == asked.entry.wrapping_add_signed(first))),
            _ => !over && made.tight.is_some(),
        };
        if way.get().code == 0 || again {
            return;
        }
        let constants = constants(region);
        let code = |which: u64| Way { code: body as u64 | which << ways::SHIFT, constants: constants.as_ptr() };
        let wide = way.get();
        let mut heads = Vec::new();
        if over {
            for (number, place) in region.heads() {
                let pc = asked.entry.wrapping_add_signed(place);
                let (Some(cell), Some(way), Some(real)) = (program.code.get(pc as usize), ways.get(pc as usize), program.insn(pc as usize)) else { continue };
                heads.push((pc, way.get()));
                way.set(code(ways::ENTRIES + number as u64));
                // One that has no way into code from the interpreter, or a loop's own code, which
                // runs the loops around it too.
                if !matches!(cell.get(), Insn::Loop { at } if at & ENTRY != 0) {
                    cell.set(real);
                    if self.patch(cell, 0) {
                        made.patched.push((pc, real));
                        made.ways.push(pc);
                    }
                }
            }
        } else {
            way.set(code(ways::CALL));
        }
        let tight = Tight { _native: native, _constants: constants, wide, heads, wrong };
        match over {
            true => made.over.push(tight),
            false => made.tight = Some(tight),
        }
    }
}

impl Vm {
    /// A run at `pc`, whose frame is at `base`, has just taken more steps: functions that have code,
    /// and are met here, are counted for the second compiler.
    #[cold]
    #[inline(never)]
    pub(super) fn warm_tight(&mut self, program: &Program, pc: usize, base: usize) {
        // Without the dispatch loop nothing goes on where a guess was wrong, yet.
        if self.tier.as_ref().is_none_or(|tier| tier.when.is_only()) {
            return;
        }
        self.meet(program, pc, base);
        for at in (0..self.frames.len()).rev().take(CALLERS) {
            let frame = self.frames[at];
            if let Some(call) = (frame.ret_pc as usize).checked_sub(1) {
                self.meet(program, call, frame.base as usize);
            }
        }
    }

    /// The instruction at `pc` of the frame at `base`: the function it is in, and the one it calls.
    fn meet(&mut self, program: &Program, pc: usize, base: usize) {
        if let Some(info) = program.func_at(pc).and_then(|func| program.funcs.get(func as usize)).map(Cell::get) {
            let args = |vm: &Self| (0..info.params as usize).map(|at| vm.regs.get(base + at).copied().unwrap_or(Val::UNDEFINED)).collect();
            let captures = |vm: &Self| (info.params..info.params + info.captures).filter_map(|at| vm.regs.get(base + at as usize).copied()).collect();
            // One in a loop goes over there.
            let head = self.loop_at(program, info, pc);
            if let Some(head) = head
                && self.met(program, info, true)
            {
                let frame = self.regs.get(base..base + info.frame as usize).map_or_else(Vec::new, <[Val]>::to_vec);
                let example = Example { info, args: args(self), this: None, captures: captures(self), frame, over: Some(head) };
                self.ask_tight(program, example);
            }
            // And counts for its calls as well.
            if self.met(program, info, false) {
                let example = Example { info, args: args(self), this: None, captures: captures(self), frame: Vec::new(), over: None };
                self.ask_tight(program, example);
            }
        }
        if let Some(example) = self.called_at(program, pc, base) {
            self.ask_tight(program, example);
        }
    }

    /// Counts the function; whether it is now to be compiled again.
    /// Counts the function for its calls, or with `over` for a loop of it that runs; whether it
    /// is now to be compiled again.
    fn met(&mut self, program: &Program, info: FuncInfo, over: bool) -> bool {
        let Some(tier) = &self.tier else { return false };
        let always = tier.when == When::Always;
        let mut state = program.natives.functions.state.borrow_mut();
        let Some(made) = state.made.get(&info.entry).filter(|made| over || made.tight.is_none()) else { return false };
        let steps = made.steps;
        let hot = state.hot.entry(info.entry).or_default();
        if hot.made >= MADE || !over && hot.asked {
            return false;
        }
        let enough = match always {
            true => 1,
            false if over => LOOPING.min(HOT + HOT_A_STEP * steps),
            false => HOT + HOT_A_STEP * steps,
        };
        let met = if over { &mut hot.looping } else { &mut hot.met };
        *met += 1;
        *met >= enough
    }

    /// The head of the outermost loop of the function that instruction `pc` is in, when no code
    /// was asked for to go over into there.
    fn loop_at(&self, program: &Program, info: FuncInfo, pc: usize) -> Option<i32> {
        let place = i32::try_from(pc.checked_sub(info.entry as usize)?).ok()?;
        let state = program.natives.functions.state.borrow();
        let head = state.made.get(&info.entry)?.loops.iter().filter(|&&(head, last)| (head..=last).contains(&place)).map(|&(head, _)| head).min()?;
        (!state.hot.get(&info.entry).is_some_and(|hot| hot.over.contains(&head))).then_some(head)
    }

    /// The call that the instruction at `pc` makes of a function that is to be compiled again.
    fn called_at(&mut self, program: &Program, pc: usize, base: usize) -> Option<Example> {
        let operand = |at: u32| program.operands.get(at as usize).copied();
        let slot = |slot: u32| self.regs.get(base + slot as usize).copied();
        let (callee, this, list) = match program.insn(pc)? {
            Insn::Call { args, .. } => (Val::function(operand(args)?), None, args + 1),
            Insn::CallValue { args, .. } => (slot(operand(args)?)?, None, args + 1),
            Insn::CallThis { args, .. } => (slot(operand(args)?)?, slot(operand(args + 1)?), args + 2),
            Insn::CallMethod { args, .. } => {
                let site = self.sites.get(operand(args)? as usize)?;
                let this = slot(site.obj.into())?;
                (self.heap.value_cached(this, site.ic)?, Some(this), args + 1)
            }
            _ => return None,
        };
        let (func, rec) = self.function(callee)?;
        let info = program.funcs.get(program.is_local_func(func)? as usize)?.get();
        if !self.met(program, info, false) {
            return None;
        }
        let captures = rec.map_or_else(Vec::new, |rec| self.cells_of(rec));
        let slot = |slot: u32| self.regs.get(base + slot as usize).copied();
        let count = operand(list)? as usize;
        let slots = program.operands.get(list as usize + 1..)?.get(..count)?;
        let mut args: Vec<Val> = slots.iter().map(|&at| slot(at).unwrap_or(Val::UNDEFINED)).collect();
        let takes = info.params as usize - usize::from(info.counting);
        args.resize(takes, Val::UNDEFINED);
        if info.counting {
            args.push(Val::int(count as i32));
        }
        Some(Example { info, args, this, captures, frame: Vec::new(), over: None })
    }

    /// What a call of the closure `rec` puts in the slots of its captured variables.
    fn cells_of(&self, rec: ClosureRec) -> Vec<Val> {
        let cells = self.heap.captured.data.get(rec.caps_start as usize..).unwrap_or_default();
        let cells = cells.iter().take(rec.caps_len as usize);
        cells.map(|&cell| Val::from_raw(bits::CELL_TOP << bits::CELL_SHIFT | u64::from(cell))).collect()
    }

    fn ask_tight(&mut self, program: &Program, example: Example) {
        let functions = &program.natives.functions;
        let entry = example.info.entry;
        // Once, whether or not there comes code of it.
        {
            let mut state = functions.state.borrow_mut();
            let hot = state.hot.entry(entry).or_default();
            match example.over {
                Some(head) => {
                    hot.over.push(head);
                    hot.looping = 0;
                }
                None => hot.asked = true,
            }
        }
        // What it is given has been of too many kinds: wide code does as well.
        if functions.state.borrow().missed.get(&entry).is_some_and(|&(_, level)| level >= 2) {
            return;
        }
        let declined = |pc: usize| Some(functions.state.borrow().declined.contains_key(&(pc as u32)));
        let Some(mut region) = Region::of_function(program, &self.sites, example.info, declined) else { return };
        if let Some(head) = example.over {
            let Some(last) = region.loop_end(head) else { return };
            region.only = Some((head, last));
        }
        if region.steps.iter().filter(|step| region.written(step.from)).count() > LONGEST {
            return;
        }
        let Some(always) = self.tier.as_ref().map(|tier| tier.when == When::Always) else { return };
        let (wrong, constructs) = {
            let mut state = functions.state.borrow_mut();
            let hot = state.hot.entry(entry).or_default();
            // For tests: code that leaves where it guessed.
            hot.wrong = always && (hot.made + entry) % 3 == 0;
            let constructs = always && (hot.made + entry) % 3 == 1;
            hot.made += 1;
            (hot.wrong, constructs)
        };
        // Its own, then those of what is put in it.
        let mut names = Named::of(&region);
        let mut room = ROOM;
        let (same, callee) = self.closures_like(program, &example);
        let mut guesses = self.guesses(program, &region, &example, Walk { wrong, constructs, within: &[entry], names: &mut names, room: &mut room, same: &same });
        let params = example.info.params;
        let of_cell = |(step, guess): (&Step, &Guess)| match step.op {
            Op::Load { from: Variable::Captured(slot), .. } if guess.constant.is_some() => Some((slot, example.captures.get((u32::from(slot) - params) as usize)?.raw_bits())),
            _ => None,
        };
        let mut cells: Vec<(u16, u64)> = region.steps.iter().zip(&guesses.0.steps).filter_map(of_cell).collect();
        cells.sort_unstable();
        cells.dedup();
        if !cells.is_empty() {
            // For tests, one that is never called.
            let callee = callee.map(|callee| if wrong && entry % 2 == 0 { bits::HOLE } else { callee.raw_bits() });
            guesses.0.closure = Some(Of { callee, cells });
        }
        // What is known saves a little each time, and a call that is done here much. One that stays
        // costs more than in wide code, which has everything in the frame already, as does coming in.
        // A loop's own code is as good for fractions that come of no typed array.
        if example.over.is_some() && !always {
            let of_loops = || region.steps.iter().zip(&guesses.0.steps).filter(|(step, _)| region.written(step.from));
            let typed = of_loops().any(|(_, guess)| guess.typed.is_some());
            // And for properties where there are calls too, which it does in place.
            let properties = of_loops().any(|(step, _)| matches!(step.op, Op::Property { .. } | Op::SetProperty { .. }));
            let fractions = of_loops().any(|(step, guess)| matches!(step.op, Op::Arith { .. }) && guess.operands == Some(Hint::Number));
            let calls = of_loops().any(|(step, _)| matches!(step.op, Op::Call { .. } | Op::New { .. }));
            if (fractions || properties && calls) && !typed {
                return;
            }
        }
        let counted = region.steps.iter().zip(&guesses.0.steps).filter(|(step, _)| region.written(step.from));
        let (gains, costs) = counted.fold((0, COMING), |(gains, costs), (step, guess)| match step.op {
            Op::Call { .. } if guess.inline.is_some() || guess.like.is_some() => (gains + CALLED, costs),
            // Without it each is a call.
            Op::Call { .. } | Op::Element { .. } | Op::SetElement { .. } | Op::ArrayLength { .. } if guess.typed.is_some() => (gains + CALLED, costs),
            Op::Call { .. } if guess.direct.is_some() => (gains, costs),
            Op::Call { .. } | Op::New { .. } => (gains, costs + KEPT),
            Op::Arith { .. } | Op::Bitwise { .. } | Op::Negate { .. } | Op::Order { .. } | Op::JumpOrder { .. } if guess.operands.is_some() => (gains + 1, costs),
            Op::Property { .. } | Op::SetProperty { .. } if guess.found.is_some() => (gains + 1, costs),
            Op::Load { .. } if guess.constant.is_some() => (gains + 1, costs),
            _ => (gains, costs),
        });
        if gains <= costs && !always {
            return;
        }
        // The closures that calls compare with: none's place is another's while code that looks
        // for it may run. Its captured cells stay where they are for as long: the code has that
        // place built in, and a chunk in [Heap::captured] moves only by being freed.
        let closures = guesses.0.directs.iter().filter(|direct| direct.identity != 0 && direct.callee != bits::HOLE).map(|direct| Val::from_raw(direct.callee));
        self.heap.held.extend(closures);
        // Nor is the place of one that it is for, or its cells'.
        if guesses.0.closure.is_some() {
            self.heap.held.extend(callee);
            self.heap.held.extend(&example.captures);
        }
        (region.globals, region.sites, region.values) = (names.globals, names.sites, names.values);
        region.guesses = Some(Box::new(guesses.0));
        let Some(tier) = &mut self.tier else { return };
        if let Some(guesses) = &mut region.guesses
            && example.over.is_some()
        {
            let cells = region.globals.iter().map(|&cell| self.heap.cells.get(cell).copied().and_then(hint));
            guesses.over = Some(example.frame.iter().map(|&value| hint(value)).chain(cells).collect());
        }
        tier.compiler.ask(Asked { program: functions.id(), entry }, region, always);
    }

    /// Which captured variables are the same one in every closure of the example's function that there is,
    /// and its closure, when it is the only one. A later one may have others, so code looks.
    fn closures_like(&self, program: &Program, example: &Example) -> (Vec<bool>, Option<Val>) {
        let fixed = usize::from(example.info.fixed).min(example.captures.len());
        let mut same = vec![true; fixed];
        let Some(func) = program.func_at(example.info.entry as usize).filter(|_| fixed != 0) else { return (Vec::new(), None) };
        let (mut callee, mut count) = (None, 0);
        for index in self.heap.closures.taken() {
            let Some(rec) = self.heap.closures.get(index).filter(|rec| program.is_local_func(rec.func) == Some(func)) else { continue };
            count += 1;
            callee = Some(Val::closure(index));
            let cells = self.heap.captures(*rec).unwrap_or_default();
            for (at, same) in same.iter_mut().enumerate() {
                *same &= cells.get(at).is_some_and(|&cell| example.captures[at].raw_bits() as u32 == cell);
            }
        }
        (same, callee.filter(|_| count == 1))
    }

    /// What captured variable `at` of function `info`, whose cell is `cell`, has for good, if that is known:
    /// nothing in the program writes it again.
    fn constant_of(&self, info: FuncInfo, at: u32, cell: u64) -> Option<Val> {
        let value = self.heap.cells.get(cell as u32).copied().filter(|_| at < u32::from(info.fixed))?;
        // One is before its declaration, and the other a `var` may have before its first value.
        (value != Val::UNINIT && value != Val::UNDEFINED).then_some(value)
    }

    /// Goes through the function with the example's values, which has no effect, and notes what
    /// is met.
    fn guesses(&mut self, program: &Program, region: &Region, example: &Example, walk: Walk) -> (Guesses, Option<Val>) {
        let Walk { wrong, constructs, within, names, room, same } = walk;
        let depth = within.len() as u32 - 1;
        let missed = |pc: usize| program.natives.functions.state.borrow().missed.get(&(pc as u32)).map_or(0, |&(_, level)| level);
        let mut inlines = Vec::new();
        let mut directs = Vec::new();
        let mut returns = None;
        let start = example.info.entry as usize;
        let spoil = |hint: Option<Hint>| match hint {
            Some(Hint::Int) if wrong => Some(Hint::Bool),
            hint => hint,
        };
        let mut seen: Vec<Option<Val>> = vec![None; region.slots as usize];
        let params: Vec<Option<Hint>> = example.args.iter().map(|&value| spoil(after(hint(value), missed(start)))).collect();
        for (slot, &value) in seen.iter_mut().zip(&example.args) {
            *slot = Some(value);
        }
        for (slot, &cell) in seen.iter_mut().skip(example.info.params as usize).zip(&example.captures) {
            *slot = Some(cell);
        }
        // A loop starts with what the frame has by then.
        for (slot, &value) in seen.iter_mut().zip(&example.frame) {
            *slot = Some(value);
        }
        let mut steps = Vec::with_capacity(region.steps.len());
        for step in &region.steps {
            let pc = start.wrapping_add_signed(step.from as isize);
            let (here, next) = (missed(pc), missed(pc + 1));
            let mut guess = Guess { ints: here == 0, ..Guess::default() };
            let value = |seen: &[Option<Val>], slot: u16| seen.get(usize::from(slot)).copied().flatten();
            let operand = |seen: &[Option<Val>], operand: Operand| match operand {
                Operand::Slot(slot) => value(seen, slot),
                Operand::Int(int) => Some(Val::int(int)),
            };
            // Numbers, unless an example is none; whole ones, unless an example is not.
            let numbers = |all: &[Option<Val>]| {
                all.iter().flatten().try_fold(Hint::Int, |found, &value| match hint(value) {
                    Some(Hint::Int) => Some(found),
                    Some(Hint::Number) => Some(Hint::Number),
                    _ => None,
                })
            };
            let number = |ints: Option<Hint>| Some(if ints == Some(Hint::Number) { Val::num(0.5) } else { Val::int(1) });
            let mut gives = None;
            match step.op {
                Op::Return { src } => returns = value(&seen, src).or(returns),
                Op::Call { callee: Callee::Getter { object, site }, .. } if here == 0 => {
                    let site = region.sites.get(site as usize).and_then(|&site| self.sites.get(site as usize));
                    if let Some(object) = value(&seen, object).filter(|_| site.is_some_and(|site| site.atom == crate::value::LENGTH)) {
                        let kind = self.typed_kind_of(object);
                        if let Some(len) = kind.and_then(|_| self.heap.plain_typed_length(object)) {
                            guess.typed = kind;
                            gives = Some(Val::int(len as i32));
                        }
                    }
                }
                Op::Call { callee, args, count, spread: false, .. } if here == 0 => {
                    let (method, called, this) = match callee {
                        Callee::Method { object, site, .. } => {
                            let object = value(&seen, object);
                            let site = region.sites.get(site as usize).and_then(|&site| self.sites.get(site as usize));
                            let found = site.and_then(|site| {
                                let (ic, called) = self.cache_of(site.ic, object, true)?;
                                let called = called.or_else(|| self.heap.inherited_cached(ic))?;
                                Some((place_of(ic), called))
                            });
                            (found.map(|(found, _)| found), found.map(|(_, called)| called), object)
                        }
                        Callee::Slot(slot) => (None, value(&seen, slot), Some(Val::UNDEFINED)),
                        Callee::On { callee, this, .. } => (None, value(&seen, callee), value(&seen, this)),
                        Callee::Known(at) => (None, region.values.get(at as usize).map(|&bits| Val::from_raw(bits)), Some(Val::UNDEFINED)),
                        _ => (None, None, None),
                    };
                    let given = region.lists.get(args as usize..args as usize + usize::from(count)).unwrap_or_default();
                    let given: Vec<Option<Val>> = given.iter().map(|&slot| value(&seen, slot)).collect();
                    let like = called.and_then(|called| self.like_of(called)).filter(|&like| {
                        like != Like::Push && like != Like::Pop && !like.of_string() && !like.of_view() && like.takes(count.into()) && !matches!(callee, Callee::On { .. }) && given.iter().all(|value| value.is_some_and(|value| hint(value).is_some_and(|hint| hint != Hint::Bool)))
                    });
                    if like.is_some() {
                        guess.like = like;
                        guess.found = method;
                        gives = Some(Val::num(0.5));
                    }
                    let walk = Walk { wrong, constructs, within, names: &mut *names, room: &mut *room, same: &[] };
                    let inline = called.filter(|_| like.is_none() && depth < DEEP).and_then(|called| self.inline(program, called, method, this, &given, walk));
                    if let Some((inline, gave)) = inline {
                        gives = gave;
                        guess.result = gave.and_then(hint);
                        guess.inline = Some(inlines.len() as u32);
                        inlines.push(inline);
                    }
                    if like.is_none() && guess.inline.is_none() {
                        guess.direct = called.and_then(|called| self.direct_of(program, called, method)).map(|mut direct| {
                            // For tests: one that is never the one called. No call's callee is a
                            // hole, while other bits close to these may be another function's.
                            if wrong {
                                direct.callee = bits::HOLE;
                            }
                            directs.push(direct);
                            directs.len() as u32 - 1
                        });
                    }
                }
                Op::Const { bits, .. } => gives = Some(Val::from_raw(bits)),
                Op::Move { src, .. } | Op::Read { src, .. } | Op::Write { src, .. } => gives = value(&seen, src),
                Op::This { .. } => gives = example.this,
                Op::Load { from: Variable::Captured(cell), .. } => {
                    let at = u32::from(cell).wrapping_sub(example.info.params);
                    let cell = value(&seen, cell).map(Val::raw_bits).filter(|raw| raw >> bits::CELL_SHIFT == bits::CELL_TOP);
                    gives = cell.and_then(|raw| self.heap.cells.get(raw as u32).copied());
                    guess.result = gives.and_then(hint);
                    // Of a function that is put in its caller the closure is known.
                    if let Some(constant) = cell.filter(|_| depth > 0 || same.get(at as usize) == Some(&true)).and_then(|cell| self.constant_of(example.info, at, cell)) {
                        guess.constant = Some(constant.raw_bits());
                        self.heap.held.push(constant);
                    }
                }
                Op::Load { from: Variable::Global(at), .. } => {
                    gives = region.globals.get(at as usize).and_then(|&cell| self.heap.cells.get(cell).copied());
                    guess.result = gives.and_then(hint);
                }
                Op::Arith { op, a, b, .. } => {
                    let all = numbers(&[operand(&seen, a), operand(&seen, b)]);
                    guess.operands = after(all.map(|all| if matches!(op, Arith::Div | Arith::Pow) { Hint::Number } else { all }), here);
                    gives = all.and_then(|_| number(guess.operands));
                }
                Op::Bitwise { a, b, .. } => {
                    guess.operands = after(numbers(&[operand(&seen, a), operand(&seen, b)]), here);
                    gives = number(Some(Hint::Int));
                }
                Op::Order { a, b, .. } | Op::JumpOrder { a, b, .. } => guess.operands = after(numbers(&[operand(&seen, a), operand(&seen, b)]), here),
                Op::Negate { src, .. } | Op::Number { src, .. } => {
                    guess.operands = after(numbers(&[value(&seen, src)]), here);
                    gives = number(guess.operands);
                }
                Op::Property { object, site, .. } | Op::SetProperty { object, site, .. } => {
                    let read = matches!(step.op, Op::Property { .. });
                    let site = region.sites.get(site as usize).and_then(|&site| self.sites.get(site as usize));
                    let object = value(&seen, object);
                    let found = site.and_then(|site| self.cache_of(site.ic, object, read));
                    if let Some((ic, value)) = found {
                        // Of an object that is not known, what its prototype has for all.
                        gives = value.or_else(|| self.heap.inherited_cached(ic).filter(|_| read));
                        if here == 0 {
                            let shape = if wrong { u32::MAX >> 1 } else { ic.shape };
                            guess.found = Some(Found { shape, ..place_of(ic) });
                        }
                    }
                    if read {
                        guess.result = gives.and_then(hint);
                    }
                }
                Op::Element { array, key, .. } => {
                    let array = value(&seen, array);
                    guess.plain = here == 0 && array.is_some_and(Val::is_array);
                    gives = array.and_then(|array| self.heap.array_element(array, value(&seen, key).unwrap_or(Val::int(0))));
                    if let Some(kind) = array.filter(|_| here == 0).and_then(|array| self.typed_kind_of(array)) {
                        guess.typed = Some(kind);
                        gives = Some(match kind {
                            ElementKind::Uint32 | ElementKind::Float32 | ElementKind::Float64 => Val::num(0.5),
                            _ => Val::int(1),
                        });
                    }
                    guess.result = gives.and_then(hint);
                }
                Op::SetElement { array, .. } => {
                    let array = value(&seen, array);
                    guess.plain = here == 0 && array.is_some_and(Val::is_array);
                    guess.typed = array.filter(|_| here == 0).and_then(|array| self.typed_kind_of(array));
                }
                Op::Length { object: array, .. } | Op::ArrayLength { array, .. } => {
                    if let Some(array) = value(&seen, array).filter(|_| here == 0) {
                        guess.typed = self.typed_kind_of(array).filter(|_| self.heap.plain_typed_length(array).is_some());
                    }
                    guess.plain = here == 0 && value(&seen, array).is_some_and(Val::is_array);
                    guess.result = Some(Hint::Int);
                }
                _ => {}
            }
            guess.result = spoil(after(guess.result, next));
            // A call's too, and nothing when what it gives is not known.
            let written = match step.op {
                Op::Call { dst, .. } => [Some(dst), None, None],
                Op::New { dst, result, made, .. } => [Some(dst), Some(result), Some(made)],
                op => [op.dst(), None, None],
            };
            for dst in written.into_iter().flatten() {
                if let Some(slot) = seen.get_mut(usize::from(dst)) {
                    // What the walk cannot tell, the running frame may have.
                    *slot = gives.or_else(|| example.frame.get(usize::from(dst)).copied());
                }
            }
            steps.push(guess);
        }
        (Guesses { world: self.heap.world(), over: None, closure: None, params, steps, inlines, directs, constructs: constructs && depth > 0 }, returns)
    }

    /// The function `called` as one whose code a call goes to itself, if it is a plain one.
    fn direct_of(&mut self, program: &Program, called: Val, method: Option<Found>) -> Option<Straight> {
        let (func, rec) = self.function(called)?;
        if self.heap.direct(func).is_some() || rec.is_some_and(|rec| rec.realm != Val::UNDEFINED) {
            return None;
        }
        let info = program.funcs.get(program.is_local_func(func)? as usize)?.get();
        // A rest parameter is made by the call.
        if info.rest && !info.counting || info.entry == FuncInfo::LATER {
            return None;
        }
        let (identity, captures) = rec.map_or((0, 0), |rec| (rec.identity, rec.caps_start));
        Some(Straight { callee: called.raw_bits(), entry: info.entry, identity, captures, frame: info.frame, method })
    }

    /// The function `called` as one to put where it is called with `this` and `given`, if it is
    /// one of those; and what it returned for the example.
    fn inline(&mut self, program: &Program, called: Val, method: Option<Found>, this: Option<Val>, given: &[Option<Val>], walk: Walk) -> Option<(Inline, Option<Val>)> {
        let (func, rec) = self.function(called)?;
        if self.heap.direct(func).is_some() || rec.is_some_and(|rec| rec.realm != Val::UNDEFINED) {
            return None;
        }
        let info = program.funcs.get(program.is_local_func(func)? as usize)?.get();
        if info.counting || info.rest || info.forwarding || info.callee || info.entry == FuncInfo::LATER {
            return None;
        }
        let functions = &program.natives.functions;
        let declined = |pc: usize| Some(functions.state.borrow().declined.contains_key(&(pc as u32)));
        if walk.within.contains(&info.entry) {
            return None;
        }
        let region = Region::of_function(program, &self.sites, info, declined).filter(|region| region.steps.len() <= (*walk.room).min(SMALL))?;
        // Forward only, and on `this` only as it is given: an object is the same in any mode.
        let object = this.is_some_and(|this| this.as_object().is_some());
        let fits = |step: &Step| moved(step.op, 0).is_some() && step.op.targets().all(|to| to > step.from) && (object || method.is_some() || !matches!(step.op, Op::This { .. }));
        if !region.steps.iter().all(fits) {
            return None;
        }
        let mut args: Vec<Val> = given.iter().map(|value| value.unwrap_or(Val::UNDEFINED)).collect();
        args.resize(info.params as usize, Val::UNDEFINED);
        let captures = rec.map_or_else(Vec::new, |rec| self.cells_of(rec));
        if captures.len() != info.captures as usize {
            return None;
        }
        let cells: Vec<u64> = captures.iter().map(|cell| cell.raw_bits()).collect();
        let example = Example { info, args, this, captures, frame: Vec::new(), over: None };
        let (wrong, constructs, depth) = (walk.wrong, walk.constructs, walk.within.len());
        let within: Vec<u32> = walk.within.iter().copied().chain([info.entry]).collect();
        // What it and what is put in it name, its own first.
        let mut own = Named::of(&region);
        let mut room = *walk.room - region.steps.len();
        let (mut guesses, returns) = self.guesses(program, &region, &example, Walk { wrong, constructs, within: &within, names: &mut own, room: &mut room, same: &[] });
        let writes = region.steps.iter().zip(&guesses.steps).any(|(step, guess)| match step.op {
            Op::Store { .. } | Op::SetProperty { .. } | Op::SetElement { .. } => true,
            // What is called may.
            Op::Call { .. } => guess.like.is_none() && guess.inline.is_none_or(|at| guesses.inlines[at as usize].writes),
            _ => false,
        });
        // There is no code here for arithmetic of other values than numbers: past a write, it leaves
        // inside the function.
        let known = |(step, guess): (&Step, &Guess)| match step.op {
            Op::Arith { .. } | Op::Bitwise { .. } => !writes || guess.operands.is_some(),
            _ => true,
        };
        if !region.steps.iter().zip(&guesses.steps).all(known) {
            return None;
        }
        let mut steps = region.steps.clone();
        // Where the outermost has what is named.
        walk.names.take(own, &mut steps, &mut guesses.inlines);
        *walk.room = room;
        // For tests: one that is never the one called, as no call's callee is a hole.
        let callee = if wrong && depth % 2 == 1 { bits::HOLE } else { called.raw_bits() };
        // One that has left often where it was put is not put there again.
        let often = |step: &Step| functions.state.borrow().missed.get(&(info.entry.wrapping_add_signed(step.from))).is_some_and(|&(_, level)| level >= 2);
        if writes && region.steps.iter().any(often) {
            return None;
        }
        let identity = rec.map_or(0, |rec| rec.identity);
        // Its place is not another's while code that looks for it may run.
        if rec.is_some() {
            self.heap.held.push(called);
        }
        let closures = guesses.directs.iter().filter(|direct| direct.identity != 0 && direct.callee != bits::HOLE).map(|direct| Val::from_raw(direct.callee));
        self.heap.held.extend(closures);
        Some((Inline { callee, entry: info.entry, identity, writes, method, captures: cells, params: info.params, cleared: info.cleared, slots: info.frame, steps, labels: region.labels, lists: region.lists, guesses }, returns))
    }

    /// The built-in that `called` is, when code can do it itself.
    fn like_of(&self, called: Val) -> Option<Like> {
        let (func, _) = self.function(called)?;
        crate::heap::targets::like_of(self.heap.direct(func)?.direct)
    }

    /// The kind of typed array `value` is, when code can be made for its elements.
    fn typed_kind_of(&self, value: Val) -> Option<ElementKind> {
        let (_, kind) = self.heap.typed_array(value)?;
        (!kind.is_bigint() && kind != ElementKind::Float16).then_some(kind)
    }

    /// What a site's cache `ic` has for an object like `object`, if it is of use, and the value there.
    fn cache_of(&self, ic: Ic, object: Option<Val>, read: bool) -> Option<(Ic, Option<Val>)> {
        // Not a getter's, nor one of primitives or arrays, nor an empty one.
        if ic.shape >= crate::cache::GETTER || (!read && ic.next != ic.shape) {
            return None;
        }
        let Some(object) = object else { return Some((ic, None)) };
        // The site has found another since.
        let record = self.heap.objects.get(object.as_object()?)?;
        if record.shape != ic.shape {
            return None;
        }
        Some((ic, if read { self.heap.value_cached(object, ic) } else { None }))
    }

    /// A guess did not hold, and the interpreter goes on at `pc`.
    #[cold]
    #[inline(never)]
    pub(super) fn guess_failed(&mut self, program: &Program, pc: usize, guesser: u64) {
        let functions = &program.natives.functions;
        // Code that leaves inside a function put in it says which it is.
        let of = guesser.checked_sub(1).map_or(pc, |start| start as usize);        let Some(info) = program.func_at(of).and_then(|func| program.funcs.get(func as usize)) else { return };
        let entry = info.get().entry;
        let always = self.tier.as_ref().is_some_and(|tier| tier.when == When::Always);
        {
            let mut state = functions.state.borrow_mut();
            // A loop that was not as the code takes it to be is not gone into there again.
            if let Some(made) = state.made.get_mut(&entry)
                && let Some(tight) = made.over.iter_mut().find(|tight| tight.heads.iter().any(|&(head, _)| head as usize == pc))
                && let Some(at) = tight.heads.iter().position(|&(head, _)| head as usize == pc)
                && let Some(Some(ways)) = functions.ways.get()
            {
                ways[pc].set(tight.heads.swap_remove(at).1);
                // Which says nothing of what calls are given.
                return;
            }
            let wrong = match state.made.get(&entry).and_then(|made| made.tight.as_ref().or(made.over.first())) {
                Some(tight) => tight.wrong,
                // Of one that is gone, whose calls were under way.
                None => return,
            };
            // What was wrong on purpose says nothing of the function.
            if !wrong {
                let (count, level) = state.missed.entry(pc as u32).or_default();
                *count += 1;
                if *count < if always { 1 } else { GUESSES } {
                    return;
                }
                (*count, *level) = (0, level.saturating_add(1));
            }
            let hot = state.hot.entry(entry).or_default();
            (hot.met, hot.asked, hot.looping) = (0, false, 0);
            hot.over.clear();
        }
        functions.drop_tight(entry);
    }
}
