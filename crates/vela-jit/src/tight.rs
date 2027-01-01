//! The second compiler: code for calls of a function that is hot, which keeps the values in
//! registers and takes for granted what was seen ([vela_vm::tier::Guesses]). Made at run time only.
//!
//! It has one way in, a call (or the start, with the frame as the interpreter made it). A value is
//! stored in the frame where something reads it: before a call or a step of wide code's, and where
//! the code leaves. A guess that does not hold leaves to the interpreter at an instruction, with the
//! frame in order, and wide code goes on from its next entry.
//!
//! What each slot is held as at the start of each block is found by writing the code until nothing
//! more comes in than it was written for.

use crate::functions::Whole;
use crate::kinds::Kinds;
use crate::lower::{Lower, Side, conditions, offset};
use crate::stubs::{Stub, code};
use crate::webs::Webs;
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::types::{F64, I8, I32, I64};
use cranelift_codegen::ir::{Block, BlockArg, Function, InstBuilder, MemFlagsData, TrapCode, Value};
use cranelift_codegen::isa::TargetIsa;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable as Var};
use std::collections::{BTreeMap, HashMap};
use std::mem::offset_of;
use vela_vm::tier::orders::{LOOSE, STRICT};
use vela_vm::tier::{Arith, Bitwise, Callee, Context, Found, Guess, Guesses, Hint, Inline, Kind, Op, Operand, Region, Step, bits, moved, layout, layout_of_calls as calls, leaves, left};

/// The passes after which a function is given up: each widens what some slot is held as.
const PASSES: usize = 24;

/// What a slot's register is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Form {
    Int,
    Float,
    Bool,
    Boxed,
}

/// What else is known of it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Fact {
    None,
    Number,
    /// An object with this structure, until something may change an object.
    Shape(u32),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Slot {
    form: Form,
    fact: Fact,
    /// The frame does not have what the register has.
    dirty: bool,
}

const UNKNOWN: Slot = Slot { form: Form::Boxed, fact: Fact::None, dirty: false };

impl Slot {
    fn number(self) -> bool {
        matches!(self.form, Form::Int | Form::Float) || self.fact == Fact::Number
    }

    fn join(self, other: Self) -> Self {
        let form = if self.form == other.form { self.form } else { Form::Boxed };
        let fact = match (self.fact, other.fact) {
            _ if form != Form::Boxed => Fact::None,
            _ if self.number() && other.number() => Fact::Number,
            (a, b) if a == b => a,
            _ => Fact::None,
        };
        Self { form, fact, dirty: self.dirty || other.dirty }
    }
}

type State = Vec<Slot>;

/// Widens `into` by `from`.
fn join(into: &mut Option<State>, from: &State) {
    match into {
        Some(into) => into.iter_mut().zip(from).for_each(|(a, &b)| *a = a.join(b)),
        None => *into = Some(from.clone()),
    }
}

/// The registers of [Lower] while it writes this code.
pub(crate) struct Regs {
    /// Of each slot, one for each [Form].
    vars: Vec<[Var; 4]>,
    slots: State,
    /// Whether slots are in the registers: off where wide code's own steps are written.
    pub(crate) on: bool,
    /// Where the code leaves: the block that stores what is dirty, where it goes then, and that.
    leaves: Vec<(Block, Block, Vec<(u16, Side)>)>,
    /// Inside a function put in its caller: where all that cannot go on goes, which is to the
    /// call, undone.
    pub(crate) undo: Option<Block>,
}

impl Lower<'_> {
    fn regs(&mut self) -> &mut Regs {
        self.tight.as_mut().expect("the code of the second compiler")
    }

    fn slot(&mut self, slot: u16) -> Slot {
        self.regs().slots[usize::from(slot)]
    }

    /// What the register of `slot` has.
    pub(crate) fn register(&mut self, slot: u16) -> Side {
        let regs = self.tight.as_ref().expect("the code of the second compiler");
        let form = regs.slots[usize::from(slot)].form;
        let value = self.b.use_var(regs.vars[usize::from(slot)][form as usize]);
        match form {
            Form::Int => Side::Int(value),
            Form::Float => Side::Float(value),
            Form::Bool => Side::Bool(value),
            Form::Boxed => Side::Boxed(value),
        }
    }

    /// Puts `side` in the register of `slot`, which the frame then does not have.
    pub(crate) fn define(&mut self, slot: u16, side: Side) {
        let (form, value) = match side {
            Side::Int(value) => (Form::Int, value),
            Side::Float(value) => (Form::Float, value),
            Side::Wide(whole) => (Form::Float, self.b.ins().fcvt_from_sint(F64, whole)),
            Side::Bool(value) => (Form::Bool, value),
            Side::Boxed(value) => (Form::Boxed, value),
        };
        let var = self.regs().vars[usize::from(slot)][form as usize];
        self.b.def_var(var, value);
        self.regs().slots[usize::from(slot)] = Slot { form, fact: Fact::None, dirty: true };
    }

    /// Reads `slot` from the frame, which is then the register's too.
    fn reload(&mut self, slot: u16) {
        let value = self.b.ins().load(I64, MemFlagsData::trusted(), self.frame, offset(slot));
        self.define(slot, Side::Boxed(value));
        self.regs().slots[usize::from(slot)].dirty = false;
    }

    /// A block that stores what the frame does not have and goes to `to`.
    pub(crate) fn leaves_storing(&mut self, to: Block) -> Block {
        let dirty: Vec<u16> = self.regs().slots.iter().enumerate().filter(|(_, slot)| slot.dirty).map(|(at, _)| at as u16).collect();
        let dirty = dirty.into_iter().map(|slot| (slot, self.register(slot))).collect();
        let block = self.b.create_block();
        self.regs().leaves.push((block, to, dirty));
        block
    }

    /// Where the code leaves when a guess does not hold, to go on at instruction `place`.
    fn missed(&mut self, place: i32) -> Block {
        self.leaves_as(place, left::GUESSED)
    }

    fn operand(&mut self, operand: Operand) -> (Side, Slot) {
        match operand {
            Operand::Slot(slot) => (self.register(slot), self.slot(slot)),
            Operand::Int(int) => (Side::Int(self.b.ins().iconst(I32, i64::from(int))), Slot { form: Form::Int, ..UNKNOWN }),
        }
    }

    /// The `i32` of an operand that is one, as far as is known; leaves when it is not. Its slot
    /// is held as one from here on.
    fn guess_int(&mut self, operand: Operand, miss: Block) -> Value {
        let (side, _) = self.operand(operand);
        let int = self.int(side, miss);
        if let (Operand::Slot(slot), Side::Boxed(_)) = (operand, side) {
            let dirty = self.slot(slot).dirty;
            self.define(slot, Side::Int(int));
            self.regs().slots[usize::from(slot)].dirty = dirty;
        }
        int
    }

    /// Has `slot`, which holds a value, be what `hint` says from here on; leaves when it is not.
    fn expect(&mut self, slot: u16, hint: Hint, miss: Block) {
        let side = self.register(slot);
        let was = self.slot(slot);
        let Side::Boxed(value) = side else { return };
        match hint {
            Hint::Int => {
                let int = self.int(side, miss);
                self.define(slot, Side::Int(int));
            }
            Hint::Bool => {
                let holds = self.open(value, Kind::Bool, miss);
                self.define(slot, holds);
            }
            // Held as a float: a number is the same value in both forms.
            Hint::Number => {
                let number = self.float(side, miss);
                self.define(slot, Side::Float(number));
            }
        }
        self.regs().slots[usize::from(slot)].dirty = was.dirty;
    }

    /// One more slot, for a function put in its caller; the frame does not have it.
    fn add_slot(&mut self) {
        let vars = [I32, F64, I8, I64].map(|ty| self.b.declare_var(ty));
        self.regs().vars.push(vars);
        self.regs().slots.push(UNKNOWN);
    }

    /// Takes the slots from `base` away.
    fn drop_slots(&mut self, base: u16) {
        self.regs().vars.truncate(usize::from(base));
        self.regs().slots.truncate(usize::from(base));
    }

    /// Has each register be what `to` says, which is the same or boxed.
    fn convert(&mut self, to: &[Slot]) {
        for (slot, to) in to.iter().enumerate() {
            let slot = slot as u16;
            let has = self.slot(slot);
            if has.form == to.form {
                continue;
            }
            debug_assert!(to.form == Form::Boxed);
            let side = self.register(slot);
            let value = self.boxed(side);
            self.define(slot, Side::Boxed(value));
            self.regs().slots[usize::from(slot)].dirty = has.dirty;
        }
    }

    /// Nothing is known of any object's structure any more.
    fn forget_shapes(&mut self) {
        for slot in &mut self.regs().slots {
            if matches!(slot.fact, Fact::Shape(_)) {
                slot.fact = Fact::None;
            }
        }
    }

    /// The record of the object in `slot`, which has structure `shape`; leaves when it does not.
    fn known_object(&mut self, slot: u16, shape: u32, miss: Block) -> Value {
        let side = self.register(slot);
        let value = self.boxed(side);
        if self.slot(slot).fact == Fact::Shape(shape) {
            return self.record_at(value, offset_of!(Context, objects), layout::OBJECT);
        }
        let record = self.record_of(value, true, miss);
        let has = self.field(record, layout::OBJECT_SHAPE);
        let same = self.b.ins().icmp_imm_u(IntCC::Equal, has, i64::from(shape));
        self.go_on_if(same, miss);
        if self.slot(slot).form == Form::Boxed {
            self.regs().slots[usize::from(slot)].fact = Fact::Shape(shape);
        }
        record
    }

    /// Where property slot `at` of the object with record `record` is.
    fn property_at(&mut self, record: Value, at: u32) -> Value {
        let start = self.field(record, layout::OBJECT_START);
        let at = self.b.ins().iconst(I64, i64::from(at));
        self.value_at(start, at)
    }

    /// The property that `found` is, of the object in `object`.
    fn read_known(&mut self, object: u16, found: Found, miss: Block) -> Value {
        let record = self.known_object(object, found.shape, miss);
        if found.holder == layout::OWN {
            let place = self.property_at(record, found.slot);
            return self.load(place, 0);
        }
        let chains = self.field_of_context(offset_of!(Context, chains));
        let chain = self.b.ins().iadd_imm_s(chains, (found.chain as usize * calls::CHAIN) as i64);
        let now = self.field(chain, calls::CHAIN_COUNT);
        let same = self.b.ins().icmp_imm_u(IntCC::Equal, now, i64::from(found.count));
        self.go_on_if(same, miss);
        if found.holder == layout::ABSENT {
            return self.bits(bits::UNDEFINED);
        }
        let objects = self.field_of_context(offset_of!(Context, objects));
        let holder = self.b.ins().iadd_imm_s(objects, (found.holder as usize * layout::OBJECT) as i64);
        let place = self.property_at(holder, found.slot);
        self.load(place, 0)
    }
}

/// The places a step may go to beside the next step.
fn goes_to(from: i32, op: Op) -> Vec<i32> {
    match op {
        Op::Call { callee, .. } => match callee {
            Callee::Getter { .. } => vec![from + 1],
            _ => vec![from + callee.takes()],
        },
        Op::New { .. } => vec![from + 2, from + 3],
        _ => op.targets().collect(),
    }
}

/// Whether there is code for it here at all.
fn can(op: Op) -> bool {
    !matches!(op, Op::TryEnter { .. } | Op::TryExit { .. } | Op::StepInto { .. } | Op::Yield { .. } | Op::Cross { .. } | Op::Switch { .. } | Op::SwitchText { .. } | Op::Mode { .. })
}

pub(crate) fn lower(region: &Region, guesses: &Guesses, isa: &dyn TargetIsa, func: &mut Function) -> Option<()> {
    if region.function.is_none() || !region.steps.iter().all(|step| can(step.op)) {
        return None;
    }
    let mut assumed = BTreeMap::new();
    for _ in 0..PASSES {
        func.clear();
        let mut context = FunctionBuilderContext::new();
        if pass(region, guesses, isa, func, &mut context, &mut assumed)? {
            return Some(());
        }
    }
    None
}

/// A way from one block to another, which is written when both are.
struct Edge {
    block: Block,
    slots: State,
    to: i32,
    /// A jump that spends a step.
    back: bool,
}

struct Pass<'a> {
    region: &'a Region,
    /// What is being written: the function, or one put in it; with what is guessed of each step.
    steps: &'a [Step],
    lists: &'a [u16],
    notes: &'a [Guess],
    inlines: &'a [Inline],
    body: Option<Body>,
    edges: Vec<Edge>,
    /// What comes into each block.
    found: BTreeMap<i32, Option<State>>,
    this: Var,
    callee: Var,
}

/// Of a function being written where it is called.
struct Body {
    /// Its first slot, and what it is called on.
    base: u16,
    this: Value,
    /// Where its value goes.
    done: Block,
    /// The ways to places further on, by the place.
    pending: BTreeMap<i32, Vec<(Block, State)>>,
    /// How deep it is, and the calls made so far on the way here, which are not spent yet.
    level: u32,
    spent: Var,
    /// Where it leaves for want of steps or of depth, which is nothing guessed wrongly.
    later: Block,
}

/// Writes the code for `assumed` at the start of each block. False, with `assumed` wider, when
/// more than that comes in.
fn pass(region: &Region, guesses: &Guesses, isa: &dyn TargetIsa, func: &mut Function, context: &mut FunctionBuilderContext, assumed: &mut BTreeMap<i32, State>) -> Option<bool> {
    let function = region.function?;
    let (webs, kinds) = (Webs::none(region), Kinds::none());
    func.signature = code();
    let mut b = FunctionBuilder::new(func, context);
    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    let &[given, frame, at, constants, way, callee, this] = b.block_params(entry) else { return None };
    let whole = Whole::new(region, function, constants, isa, &mut b);
    let blocks: HashMap<i32, Block> = region.labels.iter().map(|&(place, _)| (place, b.create_block())).collect();
    let vars: Vec<[Var; 4]> = (0..function.slots).map(|_| [I32, F64, I8, I64].map(|ty| b.declare_var(ty))).collect();
    // Along every way each register has something.
    let (int, float, byte, word) = (b.ins().iconst(I32, 0), b.ins().f64const(0.0), b.ins().iconst(I8, 0), b.ins().iconst(I64, 0));
    for all in &vars {
        for (&var, value) in all.iter().zip([int, float, byte, word]) {
            b.def_var(var, value);
        }
    }
    let (this_var, callee_var) = (b.declare_var(I64), b.declare_var(I64));
    let mut lower = Lower::whole_function(b, &webs, &kinds, given, frame, whole, blocks);
    lower.tight = Some(Regs { vars, slots: vec![UNKNOWN; function.slots as usize], on: false, leaves: Vec::new(), undo: None });
    let mut pass = Pass { region, steps: &region.steps, lists: &region.lists, notes: &guesses.steps, inlines: &guesses.inlines, body: None, edges: Vec::new(), found: BTreeMap::new(), this: this_var, callee: callee_var };

    // The two ways in.
    let (called, started, body) = (lower.b.create_block(), lower.b.create_block(), lower.b.create_block());
    let start = lower.own().start;
    lower.b.def_var(start, at);
    lower.b.ins().brif(way, started, &[], called, &[]);
    lower.b.switch_to_block(started);
    for (var, field) in [(this_var, offset_of!(Context, this)), (callee_var, offset_of!(Context, callee))] {
        let place = lower.field_of_context(field);
        let value = lower.load(place, 0);
        lower.b.def_var(var, value);
    }
    lower.b.ins().jump(body, &[]);
    lower.b.switch_to_block(called);
    lower.open_frame();
    lower.b.def_var(this_var, this);
    lower.b.def_var(callee_var, callee);
    // Where the interpreter reads them, for a function that does.
    let reads = |op: fn(&Op) -> bool| region.steps.iter().any(|step| op(&step.op));
    if reads(|op| matches!(op, Op::This { .. })) {
        let place = lower.field_of_context(offset_of!(Context, this));
        lower.store(this, place, 0);
    }
    if reads(|op| matches!(op, Op::Callee { .. })) {
        let place = lower.field_of_context(offset_of!(Context, callee));
        lower.store(callee, place, 0);
    }
    lower.b.ins().jump(body, &[]);
    lower.b.switch_to_block(body);

    lower.regs().on = true;
    // The structures it knows are those of one heap.
    let miss = lower.missed(0);
    let world = lower.load(given, offset_of!(Context, world));
    let same = lower.b.ins().icmp_imm_u(IntCC::Equal, world, guesses.world as i64);
    lower.go_on_if(same, miss);
    // Those that no step reads cost nothing.
    for slot in 0..function.slots as u16 {
        lower.reload(slot);
    }
    for (slot, &hint) in guesses.params.iter().enumerate().take(function.slots as usize) {
        if let Some(hint) = hint {
            let miss = lower.missed(0);
            lower.expect(slot as u16, hint, miss);
        }
    }
    let to = pass.edge(&mut lower, 0, false);
    lower.b.ins().jump(to, &[]);

    let mut used: BTreeMap<i32, State> = BTreeMap::new();
    let starts: HashMap<u32, i32> = region.labels.iter().map(|&(place, at)| (at, place)).collect();
    // Whether the step before goes on to this one.
    let mut open = false;
    for (at, step) in region.steps.iter().enumerate() {
        if let Some(&place) = starts.get(&(at as u32)) {
            if open {
                let to = pass.edge(&mut lower, place, false);
                lower.b.ins().jump(to, &[]);
            }
            lower.b.switch_to_block(lower.blocks[&place]);
            let mut state = assumed.get(&place).cloned();
            if let Some(Some(found)) = pass.found.get(&place) {
                join(&mut state, found);
            }
            open = state.is_some();
            match state {
                Some(state) => {
                    used.insert(place, state.clone());
                    lower.regs().slots = state;
                }
                None => {
                    lower.b.ins().trap(TrapCode::user(1).expect("not 0"));
                }
            }
        } else if !open {
            continue;
        }
        if open {
            pass.step(&mut lower, at);
            open = !step.op.ends();
        }
    }

    let mut stable = true;
    for (place, found) in &pass.found {
        let Some(found) = found else { continue };
        let mut all = used.get(place).cloned();
        join(&mut all, found);
        if all.as_ref() != used.get(place) {
            stable = false;
        }
        if let Some(all) = all {
            let mut state = assumed.remove(place);
            join(&mut state, &all);
            assumed.insert(*place, state.expect("it was joined"));
        }
    }
    if !stable {
        return Some(false);
    }

    // The ways between blocks, now that what each is held as is known.
    for edge in std::mem::take(&mut pass.edges) {
        lower.b.switch_to_block(edge.block);
        lower.regs().slots = edge.slots;
        let to = &used[&edge.to];
        if edge.back {
            let out = lower.leaves_as(edge.to, left::PLANNED);
            let steps = lower.load(given, offset_of!(Context, steps));
            lower.go_on_if(steps, out);
            let steps = lower.b.ins().iadd_imm_s(steps, -1);
            lower.store(steps, given, offset_of!(Context, steps));
        }
        lower.convert(to);
        lower.b.ins().jump(lower.blocks[&edge.to], &[]);
    }
    for (block, to, dirty) in std::mem::take(&mut lower.regs().leaves) {
        lower.b.switch_to_block(block);
        for (slot, side) in dirty {
            let value = lower.stored(side);
            lower.b.ins().store(MemFlagsData::trusted(), value, frame, offset(slot));
        }
        lower.b.ins().jump(to, &[]);
    }
    lower.regs().on = false;
    lower.ways_out();
    lower.b.seal_all_blocks();
    lower.b.finalize(isa.frontend_config());
    Some(true)
}

impl Pass<'_> {
    /// A block that goes on to `to` with what the registers have now.
    fn edge(&mut self, lower: &mut Lower, to: i32, back: bool) -> Block {
        let slots = lower.regs().slots.clone();
        join(self.found.entry(to).or_default(), &slots);
        let block = lower.b.create_block();
        self.edges.push(Edge { block, slots, to, back });
        block
    }

    /// Where the step at `from` goes when it jumps to `to`.
    fn target(&mut self, lower: &mut Lower, from: i32, to: i32) -> Block {
        if let Some(body) = &mut self.body {
            let block = lower.b.create_block();
            body.pending.entry(to).or_default().push((block, lower.regs().slots.clone()));
            return block;
        }
        match lower.blocks.contains_key(&to) {
            true => self.edge(lower, to, to <= from),
            false => lower.leaves_as(to, left::PLANNED),
        }
    }

    fn step(&mut self, lower: &mut Lower, at: usize) {
        let step = self.steps[at];
        let (from, mut op) = (step.from, step.op);
        let guess = self.notes[at];
        if let Some(body) = &self.body {
            op = moved(op, body.base).expect("one that may be put in its caller");
            let (done, this) = (body.done, body.this);
            let value = match op {
                Op::Return { src } => {
                    let side = lower.register(src);
                    lower.boxed(side)
                }
                Op::ReturnIs { bits } => lower.bits(bits),
                Op::This { dst } => return lower.define(dst, Side::Boxed(this)),
                _ => this,
            };
            if matches!(op, Op::Return { .. } | Op::ReturnIs { .. }) {
                lower.b.ins().jump(done, &[BlockArg::Value(value)]);
                return;
            }
        }
        // Whether the instruction is this step alone, so that what it gave can be looked at and
        // the interpreter go on after it.
        let alone = self.steps.get(at + 1).is_none_or(|next| next.from != from) && (at == 0 || self.steps[at - 1].from != from);
        match op {
            Op::Const { dst, bits } => {
                let side = match Kind::of(bits) {
                    Kind::Int => Side::Int(lower.b.ins().iconst(I32, i64::from(bits as u32 as i32))),
                    Kind::Float => Side::Float(lower.b.ins().f64const(f64::from_bits(bits))),
                    Kind::Bool => Side::Bool(lower.b.ins().iconst(I8, i64::from(bits == bits::TRUE))),
                    Kind::Other => Side::Boxed(lower.bits(bits)),
                };
                lower.define(dst, side);
            }
            Op::Move { dst, src } => self.moves(lower, dst, src),
            Op::Read { dst, src } => {
                let leave = lower.exit(leaves(step.leave));
                let side = lower.register(src);
                lower.initialized(side, false, leave);
                self.moves(lower, dst, src);
            }
            Op::Write { first, dst, src } => {
                let leave = lower.exit(leaves(step.leave));
                let old = lower.register(dst);
                lower.initialized(old, first, leave);
                self.moves(lower, dst, src);
            }
            Op::Load { dst, from: variable } => {
                let leave = lower.exit(leaves(step.leave));
                let place = lower.variable(variable, leave);
                let value = lower.load(place, 0);
                let unset = lower.is(value, bits::UNINIT);
                let next = lower.b.create_block();
                lower.b.ins().brif(unset, leave, &[], next, &[]);
                lower.b.switch_to_block(next);
                lower.define(dst, Side::Boxed(value));
                self.result(lower, from, dst, guess, alone);
            }
            Op::Store { .. } => lower.step(from, step.leave, op),
            Op::This { dst } | Op::Callee { dst } => {
                let var = if matches!(op, Op::This { .. }) { self.this } else { self.callee };
                let value = lower.b.use_var(var);
                lower.define(dst, Side::Boxed(value));
            }
            Op::Return { src } => {
                let side = lower.register(src);
                let value = lower.stored(side);
                let value = match side {
                    Side::Float(_) => lower.boxed(side),
                    _ => value,
                };
                lower.gives_back(value);
            }
            Op::ReturnIs { bits } => {
                let value = lower.bits(bits);
                lower.gives_back(value);
            }
            Op::Jump { to } => {
                let to = self.target(lower, from, to);
                lower.b.ins().jump(to, &[]);
            }
            Op::JumpOrder { orders, a, b, yes, no } => {
                let leave = lower.exit(leaves(step.leave));
                let miss = lower.missed(step.leave);
                let (a, b) = self.ready(lower, orders, a, b, guess, miss);
                let (yes, no) = (self.target(lower, from, yes), self.target(lower, from, no));
                order(lower, orders, a, b, leave, yes, no);
            }
            Op::Order { orders, dst, a, b } => {
                let leave = lower.exit(leaves(step.leave));
                let miss = lower.missed(step.leave);
                let (a, b) = self.ready(lower, orders, a, b, guess, miss);
                decide(lower, dst, false, |lower, yes, no| order(lower, orders, a, b, leave, yes, no));
            }
            Op::Truthy { not, dst, src } => {
                let side = lower.register(src);
                decide(lower, dst, not, |lower, yes, no| truthy(lower, side, yes, no));
            }
            Op::JumpTruthy { src, yes, no } => {
                let side = lower.register(src);
                let (yes, no) = (self.target(lower, from, yes), self.target(lower, from, no));
                truthy(lower, side, yes, no);
            }
            Op::JumpIs { src, one, other, yes, no } => {
                let side = lower.register(src);
                let (yes, no) = (self.target(lower, from, yes), self.target(lower, from, no));
                let value = lower.boxed(side);
                let mut holds = lower.is(value, one);
                if other != one {
                    let is_other = lower.is(value, other);
                    holds = lower.b.ins().bor(holds, is_other);
                }
                lower.b.ins().brif(holds, yes, &[], no, &[]);
            }
            Op::JumpNumber { src, yes, no } => {
                let slot = lower.slot(src);
                let side = lower.register(src);
                let (yes, no) = (self.target(lower, from, yes), self.target(lower, from, no));
                if slot.number() {
                    lower.b.ins().jump(yes, &[]);
                } else {
                    let value = lower.boxed(side);
                    let (int, float) = (lower.is_int(value), lower.is_float(value));
                    let number = lower.b.ins().bor(int, float);
                    lower.b.ins().brif(number, yes, &[], no, &[]);
                }
            }
            Op::JumpTest { src, test, yes, no } => {
                let side = lower.register(src);
                let value = lower.boxed(side);
                let test = lower.b.ins().iconst(I64, i64::from(test));
                let holds = lower.ask(Stub::Is, value, test, test);
                let (yes, no) = (self.target(lower, from, yes), self.target(lower, from, no));
                lower.b.ins().brif(holds, yes, &[], no, &[]);
            }
            Op::Arith { op: arithmetic, dst, a, b } => {
                if !self.arith(lower, at, arithmetic, dst, a, b) {
                    self.wide(lower, at);
                }
            }
            Op::Bitwise { op: bitwise, dst, a, b } => {
                if !self.bitwise(lower, at, bitwise, dst, a, b) {
                    self.wide(lower, at);
                }
            }
            Op::Negate { dst, src } | Op::Number { dst, src } => {
                let slot = lower.slot(src);
                if !slot.number() && guess.operands.is_none() {
                    return self.wide(lower, at);
                }
                let miss = lower.missed(step.leave);
                let side = lower.register(src);
                let negate = matches!(op, Op::Negate { .. });
                match side {
                    Side::Bool(_) => self.wide(lower, at),
                    Side::Int(_) if !negate => lower.define(dst, side),
                    _ => {
                        let number = lower.float(side, miss);
                        let number = if negate { lower.b.ins().fneg(number) } else { number };
                        lower.define(dst, Side::Float(number));
                    }
                }
            }
            Op::Property { dst, object, site } => {
                match guess.found {
                    Some(found) => {
                        let miss = lower.missed(step.leave);
                        let value = lower.read_known(object, found, miss);
                        lower.define(dst, Side::Boxed(value));
                    }
                    None if lower.regs().undo.is_some() => return self.wide(lower, at),
                    None => {
                        let leave = lower.exit(leaves(step.leave));
                        let side = lower.register(object);
                        let value = lower.boxed(side);
                        let value = lower.find(value, site, Stub::Property, leave);
                        lower.define(dst, Side::Boxed(value));
                    }
                }
                self.result(lower, from, dst, guess, alone);
            }
            Op::SetProperty { object, src, .. } => match guess.found {
                Some(found) => {
                    let miss = lower.missed(step.leave);
                    let side = lower.register(src);
                    let value = lower.boxed(side);
                    let record = lower.known_object(object, found.shape, miss);
                    let capacity = lower.field(record, layout::OBJECT_CAPACITY);
                    let has = lower.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThan, capacity, i64::from(found.slot));
                    lower.go_on_if(has, miss);
                    let place = lower.property_at(record, found.slot);
                    lower.store(value, place, 0);
                }
                None => {
                    lower.step(from, step.leave, op);
                    lower.forget_shapes();
                }
            },
            Op::Element { dst, .. } | Op::ArrayLength { dst, .. } => {
                lower.step(from, step.leave, op);
                self.result(lower, from, dst, guess, alone);
            }
            Op::Length { dst, object, site } => {
                let leave = lower.exit(leaves(step.leave));
                lower.length(dst, object, Some(site), leave);
                self.result(lower, from, dst, guess, alone);
            }
            Op::SetElement { .. } => {
                lower.step(from, step.leave, op);
                lower.forget_shapes();
            }
            Op::Within { end, .. } => {
                let to = self.target(lower, from, end);
                let was = lower.blocks.insert(end, to);
                lower.step(from, step.leave, op);
                if let Some(was) = was {
                    lower.blocks.insert(end, was);
                }
            }
            Op::Call { .. } if guess.inline.is_some() => self.call_inline(lower, at, op, guess.inline.unwrap_or(0) as usize),
            _ => self.wide(lower, at),
        }
    }

    /// A call of a function that is done here. Nothing it does shows until it has returned, so
    /// where it cannot go on the code leaves before the call.
    fn call_inline(&mut self, lower: &mut Lower, at: usize, op: Op, which: usize) {
        let (step, guess) = (self.steps[at], self.notes[at]);
        let Op::Call { dst, callee, args, count, .. } = op else { return };
        let inline: &Inline = &self.inlines[which];
        let level = self.body.as_ref().map_or(0, |body| body.level);
        let miss = lower.missed(step.leave);
        let (value, this) = match (callee, inline.method) {
            (Callee::Method { object, .. }, Some(found)) => {
                let value = lower.read_known(object, found, miss);
                let side = lower.register(object);
                (value, lower.boxed(side))
            }
            (Callee::Slot(slot), _) => {
                let side = lower.register(slot);
                (lower.boxed(side), lower.bits(bits::UNDEFINED))
            }
            (Callee::Known(at), _) => (lower.given_value(at), lower.bits(bits::UNDEFINED)),
            _ => {
                lower.b.ins().jump(miss, &[]);
                let dead = lower.b.create_block();
                lower.b.switch_to_block(dead);
                let nothing = lower.bits(bits::UNDEFINED);
                (nothing, nothing)
            }
        };
        let same = lower.is(value, inline.callee);
        lower.go_on_if(same, miss);
        // The slots of the arguments, which are the caller's own.
        let up = self.body.as_ref().map_or(0, |body| body.base);
        let args: Vec<u16> = self.lists[args as usize..args as usize + usize::from(count)].iter().map(|&slot| slot + up).collect();
        let outer = self.body.take();
        let (spent, later) = match &outer {
            Some(body) => (body.spent, body.later),
            None => {
                let spent = lower.b.declare_var(I64);
                let none = lower.b.ins().iconst(I64, 0);
                lower.b.def_var(spent, none);
                // Made out here: inside, all leaves are the undoing one.
                (spent, lower.leaves_as(step.leave, left::PLANNED))
            }
        };
        // Where the call would be the interpreter's: no step left for it, or no depth.
        let context = lower.given;
        let depth = lower.load(context, offset_of!(Context, depth));
        let depth = lower.b.ins().iadd_imm_s(depth, i64::from(level));
        let deepest = lower.field_of_context(offset_of!(Context, deepest));
        let room = lower.b.ins().icmp(IntCC::UnsignedLessThan, depth, deepest);
        lower.go_on_if(room, later);
        let steps = lower.load(context, offset_of!(Context, steps));
        let made = lower.b.use_var(spent);
        let left = lower.b.ins().icmp(IntCC::UnsignedGreaterThan, steps, made);
        lower.go_on_if(left, later);
        let made = lower.b.ins().iadd_imm_s(made, 1);
        lower.b.def_var(spent, made);

        let saved = lower.regs().slots.clone();
        let base = saved.len() as u16;
        let undefined = lower.bits(bits::UNDEFINED);
        for slot in 0..inline.slots {
            lower.add_slot();
            let here = base + slot as u16;
            match args.get(slot as usize).filter(|_| slot < inline.params) {
                Some(&from) => self.moves(lower, here, from),
                None if (inline.params..inline.params + inline.cleared).contains(&slot) => {
                    let unset = lower.bits(bits::UNINIT);
                    lower.define(here, Side::Boxed(unset));
                }
                None => lower.define(here, Side::Boxed(undefined)),
            }
        }
        let done = lower.b.create_block();
        let result = lower.b.append_block_param(done, I64);
        let written = (self.steps, self.lists, self.notes, self.inlines);
        (self.steps, self.lists, self.notes, self.inlines) = (&inline.steps, &inline.lists, &inline.guesses.steps, &inline.guesses.inlines);
        self.body = Some(Body { base, this, done, pending: BTreeMap::new(), level: level + 1, spent, later });
        let was = lower.regs().undo.replace(miss);
        self.body_of(lower, inline);
        lower.regs().undo = was;
        (self.steps, self.lists, self.notes, self.inlines) = written;
        self.body = outer;

        lower.b.switch_to_block(done);
        lower.regs().slots = saved;
        lower.drop_slots(base);
        lower.define(dst, Side::Boxed(result));
        if let Some(hint) = guess.result {
            lower.expect(dst, hint, miss);
        }
        // Done: the calls are spent.
        if level == 0 {
            let steps = lower.load(context, offset_of!(Context, steps));
            let made = lower.b.use_var(spent);
            let steps = lower.b.ins().isub(steps, made);
            lower.store(steps, context, offset_of!(Context, steps));
        }
        let to = self.target(lower, step.from, step.from + callee.takes());
        lower.b.ins().jump(to, &[]);
    }

    /// The steps of the function put in its caller, which jump only forward.
    fn body_of(&mut self, lower: &mut Lower, inline: &Inline) {
        let starts: HashMap<u32, i32> = inline.labels.iter().map(|&(place, at)| (at, place)).collect();
        let mut open = true;
        for at in 0..inline.steps.len() {
            if let Some(&place) = starts.get(&(at as u32)) {
                let mut ways = self.body.as_mut().and_then(|body| body.pending.remove(&place)).unwrap_or_default();
                if !ways.is_empty() {
                    if open {
                        let block = lower.b.create_block();
                        lower.b.ins().jump(block, &[]);
                        ways.push((block, lower.regs().slots.clone()));
                    }
                    let mut all = None;
                    ways.iter().for_each(|(_, state)| join(&mut all, state));
                    let all = all.expect("there is a way");
                    let to = lower.b.create_block();
                    for (block, state) in ways {
                        lower.b.switch_to_block(block);
                        lower.regs().slots = state;
                        lower.convert(&all);
                        lower.b.ins().jump(to, &[]);
                    }
                    lower.b.switch_to_block(to);
                    lower.regs().slots = all;
                    open = true;
                }
            }
            if open {
                self.step(lower, at);
                open = !inline.steps[at].op.ends();
            }
        }
    }

    fn moves(&mut self, lower: &mut Lower, dst: u16, src: u16) {
        let (side, slot) = (lower.register(src), lower.slot(src));
        lower.define(dst, side);
        lower.regs().slots[usize::from(dst)].fact = slot.fact;
    }

    /// Looks at what a step that is a whole instruction gave, where something was guessed of it.
    fn result(&mut self, lower: &mut Lower, from: i32, dst: u16, guess: Guess, alone: bool) {
        if let Some(hint) = guess.result.filter(|_| alone) {
            let miss = lower.missed(from + 1);
            lower.expect(dst, hint, miss);
        }
    }

    /// A step as wide code does it, which works on the frame: that is put in order before, and
    /// what the step writes is read back after.
    fn wide(&mut self, lower: &mut Lower, at: usize) {
        // Wide code works on the frame, which a function put in its caller has none of.
        if let Some(undo) = lower.regs().undo {
            lower.b.ins().jump(undo, &[]);
            let dead = lower.b.create_block();
            lower.b.switch_to_block(dead);
            return;
        }
        let step = self.steps[at];
        let (from, op) = (step.from, step.op);
        let guess = self.notes[at];
        let writes: Vec<u16> = match op {
            Op::Call { dst, .. } => vec![dst],
            Op::New { dst, result, made, .. } => vec![dst, result, made],
            op => op.dst().into_iter().collect(),
        };
        // All of them: what the instruction reads is not all in the step.
        for slot in 0..lower.regs().slots.len() as u16 {
            if lower.slot(slot).dirty {
                let side = lower.register(slot);
                let value = lower.stored(side);
                lower.b.ins().store(MemFlagsData::trusted(), value, lower.frame, offset(slot));
            }
            lower.regs().slots[usize::from(slot)].dirty = false;
        }
        lower.forget_shapes();
        lower.regs().on = false;
        lower.own().known.clear();
        let places: Vec<i32> = if op.ends() { goes_to(from, op) } else { Vec::new() };
        let after: Vec<(i32, Block, Option<Block>)> = places
            .iter()
            .map(|&place| {
                let block = lower.b.create_block();
                (place, block, lower.blocks.insert(place, block))
            })
            .collect();
        lower.step(from, step.leave, op);
        // A guess about what a call gives is looked at where it returns: the frame has all.
        let miss = guess.result.map(|_| lower.leaves_as(from + 1, left::GUESSED));
        lower.regs().on = true;
        let state = lower.regs().slots.clone();
        if !op.ends() {
            for &slot in &writes {
                lower.reload(slot);
            }
            return;
        }
        for (place, block, was) in after {
            match was {
                Some(was) => lower.blocks.insert(place, was),
                None => lower.blocks.remove(&place),
            };
            lower.b.switch_to_block(block);
            lower.regs().slots = state.clone();
            for &slot in &writes {
                lower.reload(slot);
            }
            if let (Some(hint), Some(miss), Op::Call { dst, callee: Callee::Known(_) | Callee::Slot(_) | Callee::On { .. } | Callee::Method { .. }, .. }) = (guess.result, miss, op) {
                lower.expect(dst, hint, miss);
            }
            let to = self.target(lower, from, place);
            lower.b.ins().jump(to, &[]);
        }
    }

    /// Arithmetic on registers; false where it is not sure to be of numbers.
    fn arith(&mut self, lower: &mut Lower, at: usize, op: Arith, dst: u16, a: Operand, b: Operand) -> bool {
        let step = self.steps[at];
        let guess = self.notes[at];
        let (x, y) = (lower.operand(a).1, lower.operand(b).1);
        let fits = |slot: Slot| slot.number() || (slot.form == Form::Boxed && slot.fact == Fact::None && guess.operands.is_some());
        let int = |slot: Slot| slot.form == Form::Int || (slot.form == Form::Boxed && !matches!(slot.fact, Fact::Shape(_)) && guess.operands == Some(Hint::Int));
        let ints = guess.ints && op != Arith::Div && int(x) && int(y);
        if !ints && (op == Arith::Rem || !(fits(x) && fits(y))) {
            return false;
        }
        let miss = lower.missed(step.leave);
        if ints {
            let x = lower.guess_int(a, miss);
            let y = lower.guess_int(b, miss);
            let value = match op {
                Arith::Rem => lower.rest(x, y, miss),
                _ => lower.int_arith(op, x, y, miss),
            };
            lower.define(dst, Side::Int(value));
        } else {
            let (x, y) = (lower.operand(a).0, lower.operand(b).0);
            let value = lower.float_arith(op, x, y, miss);
            lower.define(dst, Side::Float(value));
        }
        true
    }

    fn bitwise(&mut self, lower: &mut Lower, at: usize, op: Bitwise, dst: u16, a: Operand, b: Operand) -> bool {
        let step = self.steps[at];
        let guess = self.notes[at];
        let (x, y) = (lower.operand(a).1, lower.operand(b).1);
        let fits = |slot: Slot| slot.number() || (slot.form == Form::Boxed && slot.fact == Fact::None && guess.operands.is_some());
        if !(fits(x) && fits(y)) {
            return false;
        }
        let miss = lower.missed(step.leave);
        let low = |lower: &mut Lower, operand: Operand| {
            let (side, slot) = lower.operand(operand);
            match slot.form != Form::Int && guess.operands == Some(Hint::Int) && slot.fact != Fact::Number {
                true if slot.form == Form::Boxed => lower.guess_int(operand, miss),
                _ => lower.to_int32(side, miss),
            }
        };
        let (x, y) = (low(lower, a), low(lower, b));
        let wanted = if guess.ints { Kind::Int } else { Kind::Other };
        let value = lower.bits_of(op, x, y, wanted, miss);
        lower.define(dst, value);
        true
    }

    /// The operands of a comparison, guarded where they are guessed to be numbers.
    fn ready(&mut self, lower: &mut Lower, orders: u8, a: Operand, b: Operand, guess: Guess, miss: Block) -> ((Side, Slot), (Side, Slot)) {
        let (x, y) = (lower.operand(a).1, lower.operand(b).1);
        let may = |slot: Slot| slot.form == Form::Int || (slot.form == Form::Boxed && !matches!(slot.fact, Fact::Shape(_)));
        if orders & (STRICT | LOOSE) == 0 && guess.operands == Some(Hint::Int) && guess.ints && may(x) && may(y) {
            lower.guess_int(a, miss);
            lower.guess_int(b, miss);
        }
        (lower.operand(a), lower.operand(b))
    }
}

/// Goes to `yes` when `a` and `b` are in one of `orders`, else to `no`.
fn order(lower: &mut Lower, orders: u8, a: (Side, Slot), b: (Side, Slot), leave: Block, yes: Block, no: Block) {
    let equal = orders & (STRICT | LOOSE);
    let orders = orders & !(STRICT | LOOSE);
    let (ints, reals) = conditions(orders);
    match (a.0, b.0) {
        (Side::Int(x), Side::Int(y)) => {
            let holds = lower.b.ins().icmp(ints, x, y);
            lower.b.ins().brif(holds, yes, &[], no, &[]);
        }
        _ if a.1.number() && b.1.number() => {
            let (x, y) = (lower.float(a.0, leave), lower.float(b.0, leave));
            let holds = lower.b.ins().fcmp(reals, x, y);
            lower.b.ins().brif(holds, yes, &[], no, &[]);
        }
        (x, y) => {
            let mut numeric = |side| match side {
                Side::Bool(_) => Side::Boxed(lower.boxed(side)),
                side => side,
            };
            let (x, y) = (numeric(x), numeric(y));
            lower.order_of_values(orders, equal, x, y, leave, yes, no);
        }
    }
}

fn truthy(lower: &mut Lower, side: Side, yes: Block, no: Block) {
    let holds = match side {
        Side::Bool(holds) => holds,
        Side::Int(low) => lower.b.ins().icmp_imm_s(IntCC::NotEqual, low, 0),
        Side::Float(number) | Side::Wide(number) => {
            let zero = lower.b.ins().f64const(0.0);
            lower.b.ins().fcmp(FloatCC::OrderedNotEqual, number, zero)
        }
        Side::Boxed(value) => return lower.truthy_value(value, yes, no),
    };
    lower.b.ins().brif(holds, yes, &[], no, &[]);
}

/// A boolean in `dst` for a test that goes one of two ways.
fn decide(lower: &mut Lower, dst: u16, not: bool, test: impl FnOnce(&mut Lower, Block, Block)) {
    let (yes, no, done) = (lower.b.create_block(), lower.b.create_block(), lower.b.create_block());
    let result = lower.b.append_block_param(done, I8);
    test(lower, yes, no);
    for (block, holds) in [(yes, !not), (no, not)] {
        lower.b.switch_to_block(block);
        let holds = lower.b.ins().iconst(I8, i64::from(holds));
        lower.b.ins().jump(done, &[BlockArg::Value(holds)]);
    }
    lower.b.switch_to_block(done);
    lower.define(dst, Side::Bool(result));
}
