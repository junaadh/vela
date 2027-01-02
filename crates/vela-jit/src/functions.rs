//! A whole function as Cranelift's IR.
//!
//! The frame has every value at all times, as the interpreter has it, and code goes on in registers
//! with those it saw since the last place that something else jumps to. So it can leave, call and
//! be entered anywhere, with nothing to put in order.
//!
//! There is much code of functions and it runs a little at a time, so it is short: a function has
//! the usual way of each step, and the rest is in [crate::stubs], which all functions share.

use crate::kinds::Kinds;
use crate::lower::{Lower, Side, conditions, offset};
use crate::stubs::{Called, Stub, asked, code, entered, enters};
use crate::webs::Webs;
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::types::{F64, I32, I64};
use cranelift_codegen::ir::{Block, BlockArg, Function, InstBuilder, MemFlagsData, SigRef, Value};
use cranelift_codegen::isa::{CallConv, TargetIsa};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Switch, Variable as Var};
use std::collections::{BTreeMap, HashMap};
use std::mem::offset_of;
use vela_vm::tier::everywhere;
use vela_vm::tier::orders::{EQUAL, LOOSE, STRICT};
use vela_vm::tier::{Arith, Ask, Bitwise, Callee, Cases, Context, Frame, Helpers, Kind, Like, Make, Op, Operand, Region, Runtime, bits, helpers, layout, leaves, left, types, ways};

/// How many arguments a call has: known, or found when it runs, as with a spread.
#[derive(Clone, Copy)]
enum Count {
    Known(usize),
    Found(Value),
}

/// What only a function's code has.
pub(crate) struct Whole<'a> {
    pub(crate) region: &'a Region,
    pub(crate) function: Frame,
    /// The values in registers, by their slots.
    pub(crate) known: BTreeMap<u16, Side>,
    /// The instruction it starts at, which differs from program to program.
    pub(crate) start: Var,
    constants: Value,
    /// Where it leaves at an instruction for another reason than that it could not do it, by that.
    planned: BTreeMap<(i32, u64), Block>,
    /// Where all returns are, and all calls that entered nothing and are not done.
    returns: Option<Block>,
    not_entered: Option<Block>,
    /// How functions' code is called, and how the stubs are.
    pub(crate) codes: SigRef,
    pub(crate) enters: SigRef,
    pub(crate) stubs: SigRef,
    /// Whether the processor rounds floats to whole ones by an instruction.
    pub(crate) rounds: bool,
    /// The calling convention of the runtime's functions that take no context.
    pub(crate) system: CallConv,
}

impl<'a> Whole<'a> {
    pub(crate) fn new(region: &'a Region, function: Frame, constants: Value, isa: &dyn TargetIsa, b: &mut FunctionBuilder) -> Self {
        let (codes, enters, stubs) = (b.import_signature(code()), b.import_signature(enters()), b.import_signature(asked(isa)));
        let rounds = crate::lower::rounds(isa);
        Self { region, function, known: BTreeMap::new(), start: b.declare_var(I64), constants, planned: BTreeMap::new(), returns: None, not_entered: None, codes, enters, stubs, rounds, system: isa.default_call_conv() }
    }
}

pub(crate) fn lower(region: &Region, isa: &dyn TargetIsa, func: &mut Function, context: &mut FunctionBuilderContext) -> Option<()> {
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
    let starts: HashMap<u32, i32> = region.labels.iter().map(|&(place, at)| (at, place)).collect();
    let mut lower = Lower::whole_function(b, &webs, &kinds, given, frame, whole, blocks);
    lower.ways_in(at, way, callee, this);

    let joins = joins(region);
    let mut open = false;
    for (at, step) in region.steps.iter().enumerate() {
        if let Some(place) = starts.get(&(at as u32)) {
            let block = lower.blocks[place];
            if open {
                lower.b.ins().jump(block, &[]);
            }
            lower.b.switch_to_block(block);
            if joins.contains(place) {
                lower.own().known.clear();
            }
        }
        lower.step(step.from, step.leave, step.op);
        open = !step.op.ends();
    }
    lower.ways_out();
    lower.b.seal_all_blocks();
    lower.b.finalize(isa.frontend_config());
    Some(())
}

/// The places that code gets to from elsewhere than the step before.
fn joins(region: &Region) -> std::collections::BTreeSet<i32> {
    let mut joins: std::collections::BTreeSet<i32> = region.entries.iter().copied().chain([0]).collect();
    joins.extend(region.switches.iter().flat_map(|table| table.cases.iter().map(|&(_, to)| to).chain([table.default])));
    let next = |at: usize| region.steps.get(at + 1).map(|step| step.from);
    let mut before = HashMap::new();
    for (at, step) in region.steps.iter().enumerate() {
        for to in step.op.targets() {
            *before.entry(to).or_insert(0) += 1;
            if next(at) != Some(to) {
                joins.insert(to);
            }
        }
        if !step.op.ends()
            && let Some(to) = next(at).filter(|&to| to != step.from)
        {
            *before.entry(to).or_insert(0) += 1;
        }
    }
    joins.extend(before.into_iter().filter(|&(_, count)| count > 1).map(|(to, _)| to));
    joins
}

impl<'a> Lower<'a> {
    pub(crate) fn own(&mut self) -> &mut Whole<'a> {
        self.whole.as_mut().expect("the code of a function")
    }

    pub(crate) fn load(&mut self, base: Value, at: usize) -> Value {
        self.b.ins().load(I64, MemFlagsData::trusted(), base, at as i32)
    }

    pub(crate) fn store(&mut self, value: Value, base: Value, at: usize) {
        self.b.ins().store(MemFlagsData::trusted(), value, base, at as i32);
    }

    pub(crate) fn store_low(&mut self, value: Value, base: Value, at: usize) {
        self.b.ins().istore32(MemFlagsData::trusted(), value, base, at as i32);
    }

    /// Item `index` of `size` bytes at `base`.
    pub(crate) fn item(&mut self, base: Value, index: Value, size: usize) -> Value {
        let at = match size.is_power_of_two() {
            true => self.b.ins().ishl_imm_u(index, i64::from(size.trailing_zeros())),
            false => self.b.ins().imul_imm_u(index, size as i64),
        };
        self.b.ins().iadd(base, at)
    }

    pub(crate) fn constant(&mut self, at: usize) -> Value {
        let constants = self.own().constants;
        self.b.ins().load(I64, MemFlagsData::trusted().with_readonly(true).with_can_move(true), constants, at as i32 * 8)
    }

    /// What is at `at` of [Region::values].
    pub(crate) fn given_value(&mut self, at: u32) -> Value {
        let region = self.own().region;
        self.constant(1 + region.sites.len() + region.globals.len() + at as usize)
    }

    /// Where the region's property site `site` is.
    pub(crate) fn site(&mut self, site: u32) -> Value {
        if self.whole.is_none() {
            return self.sites[site as usize];
        }
        let at = self.constant(1 + site as usize);
        let sites = self.field_of_context(offset_of!(Context, sites));
        self.b.ins().iadd(sites, at)
    }

    /// What is in `slot`.
    pub(crate) fn known(&mut self, slot: u16) -> Side {
        if let Some(&side) = self.own().known.get(&slot) {
            return side;
        }
        let side = Side::Boxed(self.b.ins().load(I64, MemFlagsData::trusted(), self.frame, offset(slot)));
        self.own().known.insert(slot, side);
        side
    }

    /// Writes `slot`.
    pub(crate) fn keep(&mut self, slot: u16, side: Side) {
        let value = self.stored(side);
        self.b.ins().store(MemFlagsData::trusted(), value, self.frame, offset(slot));
        self.own().known.insert(slot, side);
    }

    pub(crate) fn value(&mut self, slot: u16) -> Value {
        let side = self.get(slot);
        self.boxed(side)
    }

    /// What `stub` gives for these.
    pub(crate) fn ask(&mut self, stub: Stub, a: Value, b: Value, c: Value) -> Value {
        match stub.of_runtime() {
            Some(at) => self.ask_at(offset_of!(Context, helpers), at, a, b, c),
            None => self.ask_at(offset_of!(Context, stubs), stub as usize * 8, a, b, c),
        }
    }

    /// Where `stub`, one that is written here, is.
    pub(crate) fn stub_code(&mut self, stub: Stub) -> Value {
        let table = self.field_of_context(offset_of!(Context, stubs));
        self.b.ins().load(I64, MemFlagsData::trusted().with_readonly(true).with_can_move(true), table, stub as i32 * 8)
    }

    /// What the function at `at` of `table` gives for these.
    pub(crate) fn ask_at(&mut self, table: usize, at: usize, a: Value, b: Value, c: Value) -> Value {
        let table = self.field_of_context(table);
        let code = self.b.ins().load(I64, MemFlagsData::trusted().with_readonly(true).with_can_move(true), table, at as i32);
        let signature = self.own().stubs;
        let call = self.b.ins().call_indirect(signature, code, &[self.given, a, b, c]);
        self.b.inst_results(call)[0]
    }

    /// Where it leaves the instruction at `place` to the interpreter, as it was made to.
    fn planned(&mut self, place: i32) -> Block {
        self.leaves_as(place, left::PLANNED)
    }

    pub(crate) fn leaves_as(&mut self, place: i32, why: u64) -> Block {
        if let Some(undo) = self.tight.as_ref().and_then(|regs| regs.undo) {
            return undo;
        }
        if self.is_inside() {
            return self.inside(place, why);
        }
        let block = match self.own().planned.get(&(place, why)) {
            Some(&block) => block,
            None => {
                let block = self.b.create_block();
                self.cold(block);
                self.own().planned.insert((place, why), block);
                block
            }
        };
        match self.tight.as_ref().is_some_and(|regs| regs.on) {
            true => self.leaves_storing(block),
            false => block,
        }
    }

    /// The instruction at `place`.
    pub(crate) fn instruction(&mut self, place: i32) -> Value {
        let start = self.own().start;
        let start = self.b.use_var(start);
        self.b.ins().iadd_imm_s(start, i64::from(place))
    }

    /// Goes to where way `way` leads, which is at instruction `at`.
    fn ways_in(&mut self, at: Value, way: Value, callee: Value, this: Value) {
        let Whole { region, start, .. } = *self.own();
        let (called, others) = (self.b.create_block(), self.b.create_block());
        // The usual one first.
        self.b.ins().brif(way, others, &[], called, &[]);
        self.b.switch_to_block(others);
        let mut switch = Switch::new();
        let first = self.b.create_block();
        for (number, &place) in region.entries.iter().enumerate() {
            let block = self.b.create_block();
            switch.set_entry(u128::from(ways::ENTRIES) + number as u128, block);
            let here = self.b.current_block().expect("code is being written");
            self.b.switch_to_block(block);
            let from = self.b.ins().iadd_imm_s(at, -i64::from(place));
            self.b.def_var(start, from);
            let to = self.blocks[&place];
            self.b.ins().jump(to, &[]);
            self.b.switch_to_block(here);
        }
        switch.emit(&mut self.b, way, first);
        self.b.switch_to_block(first);
        self.b.def_var(start, at);
        let body = self.blocks[&0];
        self.b.ins().jump(body, &[]);
        self.b.switch_to_block(called);
        self.b.def_var(start, at);
        self.open_frame();
        // Where the interpreter reads them, for a function that does.
        let reads = |op: fn(&Op) -> bool| region.steps.iter().any(|step| op(&step.op));
        if reads(|op| matches!(op, Op::This { .. })) {
            let place = self.field_of_context(offset_of!(Context, this));
            self.store(this, place, 0);
        }
        if reads(|op| matches!(op, Op::Callee { .. })) {
            let place = self.field_of_context(offset_of!(Context, callee));
            self.store(callee, place, 0);
        }
        self.b.ins().jump(body, &[]);
    }

    /// What a call does to the frame, where the arguments are already.
    pub(crate) fn open_frame(&mut self) {
        let Frame { params, captures, cleared, counting, .. } = self.own().function;
        let given = self.load(self.given, offset_of!(Context, called_with));
        let low = self.b.ins().ireduce(I32, given);
        let count = self.b.ins().uextend(I64, low);
        let takes = params - u32::from(counting);
        if takes != 0 {
            let (missing, all) = (self.b.create_block(), self.b.create_block());
            self.cold(missing);
            let enough = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThanOrEqual, count, i64::from(takes));
            self.b.ins().brif(enough, all, &[], missing, &[]);
            self.b.switch_to_block(missing);
            let undefined = self.bits(bits::UNDEFINED);
            for slot in 0..takes {
                let value = self.load(self.frame, slot as usize * 8);
                let has = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThan, count, i64::from(slot));
                let value = self.b.ins().select(has, value, undefined);
                self.store(value, self.frame, slot as usize * 8);
            }
            self.b.ins().jump(all, &[]);
            self.b.switch_to_block(all);
        }
        if counting {
            let count = self.boxed(Side::Int(low));
            self.store(count, self.frame, takes as usize * 8);
        }
        if captures != 0 {
            let first = self.b.ins().ushr_imm_u(given, 32);
            let captured = self.field_of_context(offset_of!(Context, captured));
            let cells = self.item(captured, first, 4);
            let top = self.bits(bits::CELL_TOP << bits::CELL_SHIFT);
            for at in 0..captures {
                let cell = self.b.ins().uload32(MemFlagsData::trusted(), cells, at as i32 * 4);
                let cell = self.b.ins().bor(cell, top);
                self.store(cell, self.frame, (params + at) as usize * 8);
            }
        }
        if cleared > captures {
            let unset = self.bits(bits::UNINIT);
            for at in captures..cleared {
                self.store(unset, self.frame, (params + at) as usize * 8);
            }
        }
    }

    /// Keeps `block`, which is seldom gone to, out of the way of the rest: in a loop's code and in what
    /// is shared. In functions' it costs a seventh more code, as each has to jump there and back from
    /// afar, and nothing is gained.
    pub(crate) fn cold(&mut self, block: Block) {
        if self.whole.as_ref().is_none_or(|whole| whole.region.steps.is_empty()) {
            self.b.set_cold_block(block);
        }
    }

    /// Returns these, by the one place where the code does.
    pub(crate) fn returns(&mut self, how: Value, value: Value) {
        let block = match self.own().returns {
            Some(block) => block,
            None => {
                let block = self.b.create_block();
                self.b.append_block_param(block, I64);
                self.b.append_block_param(block, I64);
                *self.own().returns.insert(block)
            }
        };
        self.b.ins().jump(block, &[BlockArg::Value(how), BlockArg::Value(value)]);
    }

    /// Leaves with `gives`, from a frame of `slots` slots.
    pub(crate) fn leave_frame(&mut self, frame: Value, slots: Value, gives: Value) {
        self.store(slots, self.given, offset_of!(Context, slots));
        self.store(frame, self.given, offset_of!(Context, frame));
        self.returns(gives, gives);
    }

    /// Everywhere the code leaves, by one way.
    pub(crate) fn ways_out(&mut self) {
        let out = self.b.create_block();
        self.cold(out);
        let gives = self.b.append_block_param(out, I64);
        for ((from, to), block) in std::mem::take(&mut self.backward) {
            self.b.switch_to_block(block);
            let left = self.load(self.given, offset_of!(Context, steps));
            let empty = self.b.create_block();
            self.cold(empty);
            self.go_on_if(left, empty);
            let left = self.b.ins().iadd_imm_s(left, -1);
            self.store(left, self.given, offset_of!(Context, steps));
            let back = self.blocks[&to];
            self.b.ins().jump(back, &[]);
            self.b.switch_to_block(empty);
            if everywhere() {
                let unspent = self.bits(0);
                let more = self.ask(Stub::Refuel, unspent, unspent, unspent);
                let leave = self.b.create_block();
                self.b.set_cold_block(leave);
                self.b.ins().brif(more, back, &[], leave, &[]);
                self.b.switch_to_block(leave);
            }
            let (from, to) = (self.instruction(from), self.instruction(to));
            let from = self.b.ins().iadd_imm_s(from, left::NO_STEPS as i64);
            let from = self.b.ins().ishl_imm_u(from, 32);
            let both = self.b.ins().bor(from, to);
            self.b.ins().jump(out, &[BlockArg::Value(both)]);
        }
        let refused = std::mem::take(&mut self.exits).into_iter().map(|(gives, block)| (gives as u32 as i32, left::REFUSED, block));
        let planned = std::mem::take(&mut self.own().planned).into_iter().map(|((place, why), block)| (place, why, block));
        for (place, why, block) in refused.chain(planned).collect::<Vec<_>>() {
            self.b.switch_to_block(block);
            let at = self.instruction(place);
            let both = self.b.ins().iadd_imm_s(at, (why << 32) as i64);
            self.b.ins().jump(out, &[BlockArg::Value(both)]);
        }
        if let Some(block) = self.own().not_entered {
            self.b.switch_to_block(block);
            let &[why, places, how] = self.b.block_params(block) else { unreachable!("it has three") };
            // What it called left, and the frames are the interpreter's.
            let (left, leaves) = (self.b.create_block(), self.b.create_block());
            let is_left = self.b.ins().icmp_imm_u(IntCC::Equal, why, entered::LEFT as i64);
            self.b.ins().brif(is_left, left, &[], leaves, &[]);
            self.b.switch_to_block(left);
            self.returns(how, how);
            self.b.switch_to_block(leaves);
            let place = self.b.ins().ireduce(I32, places);
            let place = self.b.ins().sextend(I64, place);
            let next = self.b.ins().sshr_imm_u(places, 32);
            let [planned, failed, due] = [left::PLANNED, left::FAILED, left::DUE].map(|why| self.b.ins().iconst(I64, (why << 32) as i64));
            let is_failed = self.b.ins().icmp_imm_u(IntCC::Equal, why, entered::FAILED as i64);
            let gives = self.b.ins().select(is_failed, failed, planned);
            let is_due = self.b.ins().icmp_imm_u(IntCC::Equal, why, entered::DUE as i64);
            let gives = self.b.ins().select(is_due, due, gives);
            let place = self.b.ins().select(is_due, next, place);
            let start = self.own().start;
            let start = self.b.use_var(start);
            let at = self.b.ins().iadd(start, place);
            let both = self.b.ins().iadd(gives, at);
            self.b.ins().jump(out, &[BlockArg::Value(both)]);
        }
        self.b.switch_to_block(out);
        let slots = i64::from(self.own().function.slots);
        let slots = self.b.ins().iconst(I64, slots);
        self.leave_frame(self.frame, slots, gives);
        if let Some(block) = self.own().returns {
            self.b.switch_to_block(block);
            let gives = self.b.block_params(block).to_vec();
            self.b.ins().return_(&gives);
        }
    }

    /// Whether `slot` always has the cell of a variable the function captured.
    pub(crate) fn is_capture(&self, slot: u16) -> bool {
        self.whole.as_ref().is_some_and(|whole| {
            let Frame { params, captures, .. } = whole.function;
            (params..params + captures).contains(&u32::from(slot))
        })
    }

    /// The property that `site` is for, of `target`; leaves when that takes more than a look, which is
    /// `last`'s: [Stub::Property] or [Stub::Method].
    pub(crate) fn find(&mut self, target: Value, site: u32, last: Stub, leave: Block) -> Value {
        let site = self.site(site);
        let (slow, done) = (self.b.create_block(), self.b.create_block());
        self.cold(slow);
        let result = self.b.append_block_param(done, I64);
        let record = self.record_of(target, true, slow);
        let shape = self.field(record, layout::OBJECT_SHAPE);
        let known = self.field(site, layout::SITE_SHAPE);
        let same = self.b.ins().icmp(IntCC::Equal, shape, known);
        self.go_on_if(same, slow);
        let holder = self.field(site, layout::SITE_HOLDER);
        let own = self.b.ins().icmp_imm_u(IntCC::Equal, holder, i64::from(layout::OWN));
        self.go_on_if(own, slow);
        let start = self.field(record, layout::OBJECT_START);
        let slot = self.field(site, layout::SITE_SLOT);
        let place = self.value_at(start, slot);
        let value = self.load(place, 0);
        self.b.ins().jump(done, &[BlockArg::Value(value)]);
        self.b.switch_to_block(slow);
        let value = self.ask(Stub::Read, target, site, site);
        let none = self.is(value, bits::HOLE);
        let slower = self.b.create_block();
        self.cold(slower);
        self.b.ins().brif(none, slower, &[], done, &[BlockArg::Value(value)]);
        self.b.switch_to_block(slower);
        let value = self.ask(last, target, site, site);
        let none = self.is(value, bits::HOLE);
        self.b.ins().brif(none, leave, &[], done, &[BlockArg::Value(value)]);
        self.b.switch_to_block(done);
        result
    }

    /// Writes the property that `site` is for, by `stub` where it is not there yet.
    pub(crate) fn put(&mut self, object: u16, site: u32, src: u16, stub: Stub, leave: Block) {
        let (target, value) = (self.value(object), self.value(src));
        let (slow, done) = (self.b.create_block(), self.b.create_block());
        self.cold(slow);
        let place = self.property(object, site, true, slow);
        self.store(value, place, 0);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(slow);
        let site = self.site(site);
        let put = self.ask(stub, target, site, value);
        self.b.ins().brif(put, done, &[], leave, &[]);
        self.b.switch_to_block(done);
    }

    /// Writes to `dst` what `stub` gives; leaves when that is nothing.
    fn answer(&mut self, dst: u16, stub: Stub, a: Value, b: Value, c: Value, leave: Block) {
        let value = self.ask(stub, a, b, c);
        let none = self.is(value, bits::HOLE);
        let next = self.b.create_block();
        self.b.ins().brif(none, leave, &[], next, &[]);
        self.b.switch_to_block(next);
        self.set(dst, Side::Boxed(value));
    }

    /// `length` of an array or a string.
    pub(crate) fn length(&mut self, dst: u16, array: u16, site: Option<u32>, leave: Block) {
        let value = self.value(array);
        let (other, done) = (self.b.create_block(), self.b.create_block());
        let result = self.b.append_block_param(done, I64);
        let record = self.record_of(value, false, other);
        let len = self.field(record, layout::ARRAY_LEN);
        // None: it may be sparse. More than an `i32` has: no `i32`.
        let less = self.b.ins().iadd_imm_s(len, -1);
        let usual = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThan, less, i64::from(i32::MAX));
        self.go_on_if(usual, other);
        let len = self.b.ins().ireduce(I32, len);
        let len = self.boxed(Side::Int(len));
        self.b.ins().jump(done, &[BlockArg::Value(len)]);
        self.b.switch_to_block(other);
        let rare = self.b.create_block();
        self.cold(rare);
        let len = self.text_length(value, rare);
        let len = self.boxed(Side::Int(len));
        self.b.ins().jump(done, &[BlockArg::Value(len)]);
        self.b.switch_to_block(rare);
        let mut none_to = leave;
        if let Some(site) = site {
            // An object's is a property, but a typed array's is the runtime's to say.
            let texts = self.b.create_block();
            self.record_of(value, true, texts);
            let property = self.b.create_block();
            self.view_of(value, property);
            self.b.ins().jump(texts, &[]);
            self.b.switch_to_block(property);
            let len = self.find(value, site, Stub::Property, leave);
            self.b.ins().jump(done, &[BlockArg::Value(len)]);
            none_to = self.b.create_block();
            self.cold(none_to);
            self.b.switch_to_block(none_to);
            let at = self.site(site);
            let len = self.ask(Stub::Property, value, at, at);
            let none = self.is(len, bits::HOLE);
            self.b.ins().brif(none, leave, &[], done, &[BlockArg::Value(len)]);
            self.b.switch_to_block(texts);
        }
        let len = self.ask(Stub::Length, value, value, value);
        let none = self.is(len, bits::HOLE);
        self.b.ins().brif(none, none_to, &[], done, &[BlockArg::Value(len)]);
        self.b.switch_to_block(done);
        self.set(dst, Side::Boxed(result));
    }

    fn is_number(&self, side: Side) -> bool {
        matches!(side, Side::Int(_) | Side::Float(_))
    }

    /// Goes to `yes` when `a === c`, which are not both `i32`s.
    pub(crate) fn same(&mut self, a: Side, c: Side, yes: Block, no: Block) {
        if self.is_number(a) || self.is_number(c) {
            // What is no number is not the same as one.
            let (x, y) = (self.float(a, no), self.float(c, no));
            let holds = self.b.ins().fcmp(FloatCC::Equal, x, y);
            self.b.ins().brif(holds, yes, &[], no, &[]);
            return;
        }
        let (x, y) = (self.boxed(a), self.boxed(c));
        let holds = self.ask(Stub::Same, x, y, y);
        self.b.ins().brif(holds, yes, &[], no, &[]);
    }

    /// Goes to `yes` when `a` and `c` are in one of `orders`; `equal`: [STRICT] or [LOOSE], for all
    /// values, or 0.
    pub(crate) fn order_of_values(&mut self, orders: u8, equal: u8, a: Side, c: Side, leave: Block, yes: Block, no: Block) {
        let (ints, reals) = conditions(orders);
        let others = self.b.create_block();
        if !matches!((a, c), (Side::Float(_), _) | (_, Side::Float(_))) {
            let (x, y) = (self.int(a, others), self.int(c, others));
            let holds = self.b.ins().icmp(ints, x, y);
            self.b.ins().brif(holds, yes, &[], no, &[]);
        } else {
            self.b.ins().jump(others, &[]);
        }
        self.b.switch_to_block(others);
        if equal == STRICT && orders == EQUAL {
            return self.same(a, c, yes, no);
        }
        if equal == LOOSE && orders == EQUAL {
            let (x, y) = (self.boxed(a), self.boxed(c));
            let orders = self.b.ins().iconst(I64, i64::from(orders));
            let holds = self.ask(Stub::Alike, x, y, orders);
            let none = self.is(holds, bits::HOLE);
            let next = self.b.create_block();
            self.b.ins().brif(none, leave, &[], next, &[]);
            self.b.switch_to_block(next);
            self.b.ins().brif(holds, yes, &[], no, &[]);
            return;
        }
        // Two values that are no numbers may be BigInts, which the runtime orders.
        let big = matches!((a, c), (Side::Boxed(_), Side::Boxed(_))).then(|| self.b.create_block());
        let (x, y) = (self.real(a, big.unwrap_or(leave)), self.real(c, big.unwrap_or(leave)));
        let holds = self.b.ins().fcmp(reals, x, y);
        self.b.ins().brif(holds, yes, &[], no, &[]);
        if let Some(big) = big {
            self.cold(big);
            self.b.switch_to_block(big);
            let (x, y) = (self.boxed(a), self.boxed(c));
            let orders = self.b.ins().iconst(I64, i64::from(orders));
            let holds = self.ask(Stub::Compare, x, y, orders);
            let none = self.is(holds, bits::HOLE);
            let next = self.b.create_block();
            self.b.ins().brif(none, leave, &[], next, &[]);
            self.b.switch_to_block(next);
            self.b.ins().brif(holds, yes, &[], no, &[]);
        }
    }

    /// Goes to `yes` when `value` is true.
    pub(crate) fn truthy_value(&mut self, value: Value, yes: Block, no: Block) {
        for (constant, to) in [(bits::TRUE, yes), (bits::FALSE, no), (bits::UNDEFINED, no), (bits::NULL, no)] {
            let is_it = self.is(value, constant);
            let next = self.b.create_block();
            self.b.ins().brif(is_it, to, &[], next, &[]);
            self.b.switch_to_block(next);
        }
        let top = self.b.ins().ushr_imm_u(value, bits::OBJECT_SHIFT);
        let object = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThanOrEqual, top, bits::OBJECT_TOP as i64);
        let next = self.b.create_block();
        self.cold(next);
        self.b.ins().brif(object, yes, &[], next, &[]);
        self.b.switch_to_block(next);
        // A length or a counter: by a look here.
        let (int, other) = (self.b.create_block(), self.b.create_block());
        let is_int = self.is_int(value);
        self.b.ins().brif(is_int, int, &[], other, &[]);
        self.b.switch_to_block(int);
        let low = self.b.ins().ireduce(I32, value);
        self.b.ins().brif(low, yes, &[], no, &[]);
        self.b.switch_to_block(other);
        let holds = self.ask(Stub::Truthy, value, value, value);
        self.b.ins().brif(holds, yes, &[], no, &[]);
    }

    /// Goes to `yes` when `value` passes `test` (see [Op::JumpTest]): the types are told here,
    /// and the runtime is asked only of an object that may be a class, and of the rest.
    pub(crate) fn type_test(&mut self, value: Value, test: u16, yes: Block, no: Block) {
        let ask = self.b.create_block();
        match test {
            types::UNDEFINED => {
                let holds = self.is(value, bits::UNDEFINED);
                self.b.ins().brif(holds, yes, &[], no, &[]);
            }
            types::BOOLEAN => {
                let (is_false, is_true) = (self.is(value, bits::FALSE), self.is(value, bits::TRUE));
                let holds = self.b.ins().bor(is_false, is_true);
                self.b.ins().brif(holds, yes, &[], no, &[]);
            }
            types::NUMBER => {
                let (int, float) = (self.is_int(value), self.is_float(value));
                let holds = self.b.ins().bor(int, float);
                self.b.ins().brif(holds, yes, &[], no, &[]);
            }
            types::STRING => {
                let (holds, _) = self.string_tag(value);
                self.b.ins().brif(holds, yes, &[], no, &[]);
            }
            types::OBJECT => {
                let (other, not_array, object) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
                let null = self.is(value, bits::NULL);
                self.b.ins().brif(null, yes, &[], other, &[]);
                self.b.switch_to_block(other);
                let top = self.b.ins().ushr_imm_u(value, bits::OBJECT_SHIFT);
                let array = self.b.ins().icmp_imm_u(IntCC::Equal, top, bits::ARRAY_TOP as i64);
                self.b.ins().brif(array, yes, &[], not_array, &[]);
                self.b.switch_to_block(not_array);
                let is_object = self.b.ins().icmp_imm_u(IntCC::Equal, top, bits::OBJECT_TOP as i64);
                self.b.ins().brif(is_object, object, &[], no, &[]);
                self.b.switch_to_block(object);
                let class = self.class_kind(value);
                self.b.ins().brif(class, ask, &[], yes, &[]);
            }
            types::FUNCTION => {
                let (other, object) = (self.b.create_block(), self.b.create_block());
                let tag = self.b.ins().ushr_imm_u(value, bits::STR_SHIFT);
                let function = self.b.ins().iadd_imm_s(tag, -(bits::FN_TOP as i64));
                let function = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThanOrEqual, function, (bits::CLOSURE_TOP - bits::FN_TOP) as i64);
                self.b.ins().brif(function, yes, &[], other, &[]);
                self.b.switch_to_block(other);
                let top = self.b.ins().ushr_imm_u(value, bits::OBJECT_SHIFT);
                let is_object = self.b.ins().icmp_imm_u(IntCC::Equal, top, bits::OBJECT_TOP as i64);
                self.b.ins().brif(is_object, object, &[], no, &[]);
                self.b.switch_to_block(object);
                let class = self.class_kind(value);
                self.b.ins().brif(class, ask, &[], no, &[]);
            }
            _ => {
                self.b.ins().jump(ask, &[]);
            }
        }
        self.b.switch_to_block(ask);
        let test = self.b.ins().iconst(I64, i64::from(test));
        let holds = self.ask(Stub::Is, value, test, test);
        self.b.ins().brif(holds, yes, &[], no, &[]);
    }

    /// Nonzero when the object `value` is a class.
    fn class_kind(&mut self, value: Value) -> Value {
        let record = self.record_at(value, offset_of!(Context, objects), layout::OBJECT);
        let kinds = self.b.ins().uload8(I64, MemFlagsData::trusted(), record, layout::OBJECT_KINDS as i32);
        self.b.ins().band_imm_u(kinds, i64::from(layout::CLASS_KIND))
    }

    /// Arithmetic: of `i32`s, and else of floats. Both are here: most of what is not whole numbers
    /// is floats, and a call to find out costs more than the sum.
    pub(crate) fn arith_of_values(&mut self, from: i32, dst: u16, op: Arith, a: Operand, c: Operand, leave: Block) {
        let (a, c) = (self.numeric(a), self.numeric(c));
        if op == Arith::Rem {
            return self.rest_of_values(from, dst, a, c, leave);
        }
        let floats = matches!(op, Arith::Div | Arith::Pow) || matches!((a, c), (Side::Float(_), _) | (_, Side::Float(_)));
        // A counter that has become a float goes back to the other form, which is quicker for
        // whoever reads it.
        let counts = !matches!(op, Arith::Div | Arith::Pow) && matches!((a, c), (Side::Int(_), _) | (_, Side::Int(_)));
        // What `+` gives may be text, unless both are known to be numbers.
        let numbers = self.is_number(a) && self.is_number(c);
        // What is a float for sure is kept as one, for the step that reads it.
        // The runtime does `+` of text, and what two BigInts give.
        let values = matches!((a, c), (Side::Boxed(_), Side::Boxed(_)));
        let others_too = !numbers && (op == Arith::Add || op == Arith::Step || values);
        let open = floats && !counts && !others_too && (op != Arith::Add || numbers);
        let done = self.b.create_block();
        let result = self.b.append_block_param(done, if open { F64 } else { I64 });
        if !floats {
            let others = self.b.create_block();
            let (x, y) = (self.int(a, others), self.int(c, others));
            let int = self.int_arith(op, x, y, others);
            let value = self.boxed(Side::Int(int));
            self.b.ins().jump(done, &[BlockArg::Value(value)]);
            self.b.switch_to_block(others);
        }
        let texts = others_too.then(|| self.b.create_block());
        let (x, y) = (self.real(a, texts.unwrap_or(leave)), self.real(c, texts.unwrap_or(leave)));
        let number = self.float_arith(op, Side::Float(x), Side::Float(y), leave);
        let value = match (open, counts) {
            (true, _) => number,
            (false, true) => self.compact(number),
            (false, false) => self.boxed(Side::Float(number)),
        };
        self.b.ins().jump(done, &[BlockArg::Value(value)]);
        if let Some(texts) = texts {
            self.cold(texts);
            self.b.switch_to_block(texts);
            let value = self.operate(from, dst, op as u64, a, c, leave);
            self.b.ins().jump(done, &[BlockArg::Value(value)]);
        }
        self.b.switch_to_block(done);
        self.set(dst, if open { Side::Float(result) } else { Side::Boxed(result) });
    }

    /// [Helpers::operate], whose result is in the slot `dst` when code goes on, where a
    /// collection finds it; leaves when the runtime does not do it.
    fn operate(&mut self, from: i32, dst: u16, what: u64, a: Side, c: Side, leave: Block) -> Value {
        let (x, y) = (self.boxed(a), self.boxed(c));
        let what = self.b.ins().iconst(I64, what as i64);
        let value = self.ask(Stub::Operate, x, y, what);
        let none = self.is(value, bits::HOLE);
        let next = self.b.create_block();
        self.b.ins().brif(none, leave, &[], next, &[]);
        self.b.switch_to_block(next);
        self.store(value, self.frame, usize::from(dst) * 8);
        self.collects(from + 1);
        value
    }

    /// `a % c`: of `i32`s here, and of all else by the runtime.
    fn rest_of_values(&mut self, from: i32, dst: u16, a: Side, c: Side, leave: Block) {
        let (others, done) = (self.b.create_block(), self.b.create_block());
        self.cold(others);
        let result = self.b.append_block_param(done, I64);
        if matches!((a, c), (Side::Float(_), _) | (_, Side::Float(_))) {
            self.b.ins().jump(others, &[]);
        } else {
            let (x, y) = (self.int(a, others), self.int(c, others));
            let int = self.rest(x, y, others);
            let value = self.boxed(Side::Int(int));
            self.b.ins().jump(done, &[BlockArg::Value(value)]);
        }
        self.b.switch_to_block(others);
        let (x, y) = (self.boxed(a), self.boxed(c));
        let value = self.ask(Stub::Rest, x, y, y);
        let none = self.is(value, bits::HOLE);
        // No numbers: two BigInts have one too.
        let big = matches!((a, c), (Side::Boxed(_), Side::Boxed(_))).then(|| self.b.create_block());
        self.b.ins().brif(none, big.unwrap_or(leave), &[], done, &[BlockArg::Value(value)]);
        if let Some(big) = big {
            self.cold(big);
            self.b.switch_to_block(big);
            let value = self.operate(from, dst, Arith::Rem as u64, a, c, leave);
            self.b.ins().jump(done, &[BlockArg::Value(value)]);
        }
        self.b.switch_to_block(done);
        self.set(dst, Side::Boxed(result));
    }

    /// ToInt32 of `side`; leaves when it is no number.
    fn low(&mut self, side: Side, leave: Block) -> Value {
        match side {
            Side::Int(int) => return int,
            Side::Float(_) => return self.to_int32(side, leave),
            _ => {}
        }
        let value = self.boxed(side);
        let (others, done) = (self.b.create_block(), self.b.create_block());
        self.cold(others);
        let result = self.b.append_block_param(done, I32);
        let int = self.int(Side::Boxed(value), others);
        self.b.ins().jump(done, &[BlockArg::Value(int)]);
        self.b.switch_to_block(others);
        let whole = self.ask(Stub::Low, value, value, value);
        let none = self.is(whole, bits::HOLE);
        let low = self.b.ins().ireduce(I32, whole);
        self.b.ins().brif(none, leave, &[], done, &[BlockArg::Value(low)]);
        self.b.switch_to_block(done);
        result
    }

    pub(crate) fn bitwise_of_values(&mut self, from: i32, dst: u16, op: Bitwise, a: Operand, c: Operand, leave: Block) {
        let (a, c) = (self.numeric(a), self.numeric(c));
        // Of two values nothing is known of, which may be BigInts.
        if !matches!((a, c), (Side::Boxed(_), Side::Boxed(_))) {
            let (x, y) = (self.low(a, leave), self.low(c, leave));
            let side = self.bits_of(op, x, y, Kind::Other, leave);
            return self.set(dst, side);
        }
        let (others, done) = (self.b.create_block(), self.b.create_block());
        self.cold(others);
        let result = self.b.append_block_param(done, I64);
        let (x, y) = (self.low(a, others), self.low(c, others));
        let side = self.bits_of(op, x, y, Kind::Other, others);
        let value = self.boxed(side);
        self.b.ins().jump(done, &[BlockArg::Value(value)]);
        self.b.switch_to_block(others);
        let value = self.operate(from, dst, helpers::BITWISE + op as u64, a, c, leave);
        self.b.ins().jump(done, &[BlockArg::Value(value)]);
        self.b.switch_to_block(done);
        self.set(dst, Side::Boxed(result));
    }

    /// `target[key]`.
    pub(crate) fn element(&mut self, dst: u16, target: u16, key: u16, leave: Block) {
        let (slow, done) = (self.b.create_block(), self.b.create_block());
        self.cold(slow);
        let result = self.b.append_block_param(done, I64);
        let (value, at) = (self.value(target), self.value(key));
        let record = self.record_of(value, false, slow);
        // A quotient is a float even when it is whole, as `a[n / 2]` is.
        let index = match self.get(key) {
            side @ Side::Float(_) => self.whole(side, slow),
            _ => self.int(Side::Boxed(at), slow),
        };
        let index = self.b.ins().uextend(I64, index);
        let len = self.field(record, layout::ARRAY_LEN);
        let has = self.b.ins().icmp(IntCC::UnsignedLessThan, index, len);
        self.go_on_if(has, slow);
        let start = self.field(record, layout::ARRAY_START);
        let place = self.value_at(start, index);
        let found = self.load(place, 0);
        let hole = self.is(found, bits::HOLE);
        self.b.ins().brif(hole, slow, &[], done, &[BlockArg::Value(found)]);
        self.b.switch_to_block(slow);
        // A typed array's is read by a stub, which asks the runtime for all else.
        let found = self.ask(Stub::TypedRead, value, at, at);
        let none = self.is(found, bits::HOLE);
        self.b.ins().brif(none, leave, &[], done, &[BlockArg::Value(found)]);
        self.b.switch_to_block(done);
        self.set(dst, Side::Boxed(result));
    }

    pub(crate) fn put_element(&mut self, target: u16, key: u16, src: u16, leave: Block) {
        let (object, at, value) = (self.value(target), self.value(key), self.value(src));
        // An object may be a typed array, which a stub writes without the runtime.
        let (objects, others, done) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let put = self.b.append_block_param(done, I64);
        let top = self.b.ins().ushr_imm_u(object, bits::OBJECT_SHIFT);
        let is_object = self.b.ins().icmp_imm_u(IntCC::Equal, top, bits::OBJECT_TOP as i64);
        self.b.ins().brif(is_object, objects, &[], others, &[]);
        for (block, stub) in [(objects, Stub::TypedWrite), (others, Stub::SetElement)] {
            self.b.switch_to_block(block);
            let wrote = self.ask(stub, object, at, value);
            self.b.ins().jump(done, &[BlockArg::Value(wrote)]);
        }
        self.b.switch_to_block(done);
        self.go_on_if(put, leave);
    }

    /// Puts the `count` values listed from `args` on above the frame, where there is always room
    /// for as many ([vela_vm::tier::ABOVE]).
    fn put_above(&mut self, (args, count): (usize, usize)) -> Value {
        let slots = self.own().function.slots;
        let region = self.own().region;
        for (at, &slot) in region.lists[args..args + count].iter().enumerate() {
            let value = self.get(slot);
            let value = self.stored(value);
            self.b.ins().store(MemFlagsData::trusted(), value, self.frame, (slots as usize + at) as i32 * 8);
        }
        self.b.ins().iadd_imm_s(self.frame, i64::from(slots) * 8)
    }

    /// Collects before the instruction at `next`, with all of the one before done, when that is due.
    fn collects(&mut self, next: i32) {
        let due = self.load(self.given, offset_of!(Context, due));
        if !everywhere() {
            let leave = self.leaves_as(next, left::DUE);
            let next = self.b.create_block();
            self.b.ins().brif(due, leave, &[], next, &[]);
            self.b.switch_to_block(next);
            return;
        }
        let (is_due, on) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(is_due);
        self.b.ins().brif(due, is_due, &[], on, &[]);
        self.b.switch_to_block(is_due);
        self.collects_now(next, on);
        self.b.switch_to_block(on);
    }

    /// Has a collection made before the instruction at `next`, which `on` goes on with, or leaves
    /// for it.
    fn collects_now(&mut self, next: i32, on: Block) {
        let at = self.instruction(next);
        let leaves = self.ask(Stub::Collect, at, self.frame, at);
        let leave = self.leaves_as(next, left::DUE);
        self.b.ins().brif(leaves, leave, &[], on, &[]);
    }

    fn make(&mut self, from: i32, dst: u16, what: Make, args: (usize, usize)) {
        let leave = self.planned(from);
        let above = self.put_above(args);
        let made = what;
        let what = match (what, what.words()) {
            (Make::Closure(at), (kind, _)) => {
                let func = self.given_value(at);
                let func = self.b.ins().ishl_imm_u(func, 32);
                self.b.ins().bor_imm_u(func, i64::from(kind))
            }
            (_, (kind, _)) => self.bits(kind.into()),
        };
        let count = self.bits(args.1 as u64);
        let stub = if matches!(args, (_, 0)) && matches!(made, Make::Object) { Stub::Empty } else { Stub::Make };
        self.answer(dst, stub, what, above, count, leave);
        self.collects(from + 1);
    }

    /// `new`: a constructor that only stores is done by the runtime, any other is entered.
    fn new_object(&mut self, from: i32, op: Op) {
        let Op::New { dst, proto, callee, result, made, args, count } = op else { return };
        let args = (args as usize, usize::from(count));
        let leave = self.planned(from);
        let (proto, class) = (self.value(proto), self.value(callee));
        let above = self.put_above(args);
        let all = self.b.ins().bor_imm_u(above, (args.1 as i64) << 48);
        let object = self.ask(Stub::New, proto, class, all);
        let none = self.is(object, bits::HOLE);
        let next = self.b.create_block();
        self.b.ins().brif(none, leave, &[], next, &[]);
        self.b.switch_to_block(next);
        self.store(object, self.frame, usize::from(dst) * 8);
        let constructor = self.load(self.given, offset_of!(Context, constructor));
        let undefined = self.bits(bits::UNDEFINED);
        let built = self.b.ins().icmp(IntCC::Equal, constructor, undefined);
        let (all_done, enters) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(built, all_done, &[], enters, &[]);
        self.b.switch_to_block(all_done);
        self.store(undefined, self.frame, usize::from(result) * 8);
        self.store(object, self.frame, usize::from(made) * 8);
        self.collects(from + 3);
        let next = self.blocks[&(from + 3)];
        self.b.ins().jump(next, &[]);
        self.b.switch_to_block(enters);
        self.call(from, from + 2, result, constructor, object, Count::Known(args.1));
    }

    /// The getter that `site` finds for `object`. Where it is a property like any other, that is read
    /// and it goes on after.
    fn getter(&mut self, from: i32, dst: u16, object: Value, site: u32) -> Value {
        let leave = self.planned(from);
        let place = self.site(site);
        let getter = self.ask(Stub::Getter, object, place, place);
        let none = self.is(getter, bits::HOLE);
        let (plain, gets) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(none, plain, &[], gets, &[]);
        self.b.switch_to_block(plain);
        let value = self.find(object, site, Stub::Property, leave);
        self.store(value, self.frame, usize::from(dst) * 8);
        let next = self.blocks[&(from + 1)];
        self.b.ins().jump(next, &[]);
        self.b.switch_to_block(gets);
        getter
    }

    /// The constructor of `class` to call on `this` for `super(...)`. One that only stores is done
    /// by the runtime, and it goes on after.
    fn construct_super(&mut self, from: i32, dst: u16, class: Value, this: Value, args: (usize, usize)) -> Value {
        let leave = self.planned(from);
        let above = self.put_above(args);
        let all = self.b.ins().bor_imm_u(above, (args.1 as i64) << 48);
        let constructor = self.ask(Stub::ConstructSuper, class, this, all);
        let none = self.is(constructor, bits::HOLE);
        let next = self.b.create_block();
        self.b.ins().brif(none, leave, &[], next, &[]);
        self.b.switch_to_block(next);
        let done = self.is(constructor, bits::UNDEFINED);
        let (built, enters) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(done, built, &[], enters, &[]);
        self.b.switch_to_block(built);
        self.store(constructor, self.frame, usize::from(dst) * 8);
        self.collects(from + 2);
        let next = self.blocks[&(from + 2)];
        self.b.ins().jump(next, &[]);
        self.b.switch_to_block(enters);
        constructor
    }

    /// Calls `callee` on `this` with the `count` arguments above the frame, for the instruction at
    /// `from`, and goes on at `to` with the result in `dst`. A function of the runtime's only for a
    /// call, which goes on at the next.
    ///
    /// The frame's record is the interpreter's, and the code is called as code is: a return goes
    /// where the processor expects it. When what is called leaves, so does this.
    fn call(&mut self, from: i32, to: i32, dst: u16, callee: Value, this: Value, count: Count) {
        let given = self.given;
        let slots = self.own().function.slots as u16;
        let (count, more) = match count {
            Count::Known(count) => (count as u16, None),
            Count::Found(count) => (0, Some(count)),
        };
        let call = Called { dst, count, slots, runtimes: to == from + 1 };
        let mut call = self.bits(call.word());
        if let Some(more) = more {
            let more = self.b.ins().ishl_imm_u(more, Called::COUNT);
            call = self.b.ins().bor(call, more);
        }
        let back = self.instruction(to);
        let enter = self.stub_code(Stub::Enter);
        let signature = self.own().enters;
        let found = self.b.ins().call_indirect(signature, enter, &[given, self.frame, back, callee, this, call]);
        let &[code, constants, entry, callee, this] = self.b.inst_results(found) else { unreachable!("it gives five") };
        let (goes, stays) = (self.b.create_block(), self.b.create_block());
        self.cold(stays);
        self.b.ins().brif(code, goes, &[], stays, &[]);

        // It made none: why is where the constants would be.
        self.b.switch_to_block(stays);
        let next = self.blocks[&to];
        let others = match self.own().not_entered {
            Some(block) => block,
            None => {
                let block = self.b.create_block();
                self.cold(block);
                for _ in 0..3 {
                    self.b.append_block_param(block, I64);
                }
                *self.own().not_entered.insert(block)
            }
        };
        let is_done = self.b.ins().icmp_imm_u(IntCC::Equal, constants, entered::DONE as i64);
        let places = self.b.ins().iconst(I64, (i64::from(to) << 32) | i64::from(from as u32));
        let others_of = |why| [BlockArg::Value(why), BlockArg::Value(places), BlockArg::Value(entry)];
        if everywhere() {
            // A collection that is due is made here, and the code goes on.
            let (rest, due, left) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
            self.cold(rest);
            self.cold(due);
            self.b.ins().brif(is_done, next, &[], rest, &[]);
            self.b.switch_to_block(rest);
            let is_due = self.b.ins().icmp_imm_u(IntCC::Equal, constants, entered::DUE as i64);
            self.b.ins().brif(is_due, due, &[], left, &[]);
            self.b.switch_to_block(due);
            self.collects_now(to, next);
            self.b.switch_to_block(left);
            self.b.ins().jump(others, &others_of(constants));
        } else {
            self.b.ins().brif(is_done, next, &[], others, &others_of(constants));
        }

        self.b.switch_to_block(goes);
        let top = self.b.ins().iadd_imm_s(self.frame, i64::from(slots) * 8);
        let called = self.b.ins().iconst(I64, ways::CALL as i64);
        let signature = self.own().codes;
        let call = self.b.ins().call_indirect(signature, code, &[given, top, entry, constants, called, callee, this]);
        let &[how, value] = self.b.inst_results(call) else { unreachable!("it gives two") };
        // It left, and the frames are the interpreter's.
        let (left, back) = (self.b.create_block(), self.b.create_block());
        self.cold(left);
        self.b.ins().brif(how, left, &[], back, &[]);
        self.b.switch_to_block(left);
        self.returns(how, how);
        self.b.switch_to_block(back);
        let depth = self.load(given, offset_of!(Context, depth));
        let depth = self.b.ins().iadd_imm_s(depth, -1);
        self.store(depth, given, offset_of!(Context, depth));
        self.store(value, self.frame, usize::from(dst) * 8);
        self.b.ins().jump(next, &[]);
    }

    /// Does a call of `callee` here, and goes on at `to`, when it is the built-in `like` and its
    /// arguments are what that takes. Code goes on after for all else, which the call does.
    fn built_in(&mut self, to: i32, dst: u16, like: Like, callee: Value, this: Value, (args, count): (usize, u16)) {
        if like.rounds() && !self.rounds {
            return;
        }
        let (other, known) = (self.b.create_block(), self.own().known.clone());
        let likes = self.field_of_context(offset_of!(Context, likes));
        let it = self.load(likes, like.code() * 8);
        let is_it = self.b.ins().icmp(IntCC::Equal, callee, it);
        self.go_on_if(is_it, other);
        // The call spends a step, as any does.
        let steps = self.load(self.given, offset_of!(Context, steps));
        self.go_on_if(steps, other);
        let region = self.own().region;
        let given = &region.lists[args..args + usize::from(count)];
        // A `DataView`'s and a string's arguments are as they are; `Math`'s are numbers.
        let first = match (given.first(), like.of_view() || like.of_string() || like == Like::IsArray) {
            (Some(&slot), true) => self.get(slot),
            (Some(&slot), false) => self.numeric(Operand::Slot(slot)),
            // `pop`'s, which has none.
            (None, _) => Side::Boxed(self.bits(bits::UNDEFINED)),
        };
        let side = match (like, first) {
            (Like::Get(_), offset) => {
                let little = given.get(1).map(|&slot| self.get(slot));
                self.view_access(like, this, offset, None, little, other)
            }
            (Like::Set(_), offset) => {
                let stored = self.get(given[1]);
                let little = given.get(2).map(|&slot| self.get(slot));
                self.view_access(like, this, offset, Some(stored), little, other)
            }
            (Like::CharCodeAt | Like::CodePointAt, at) => {
                // None: no string, no index or out of bounds, which the call answers.
                let (at, point) = (self.boxed(at), self.b.ins().iconst(I64, i64::from(like == Like::CodePointAt)));
                let unit = self.ask(Stub::Unit, this, at, point);
                let none = self.is(unit, bits::HOLE);
                let next = self.b.create_block();
                self.b.ins().brif(none, other, &[], next, &[]);
                self.b.switch_to_block(next);
                Side::Int(self.b.ins().ireduce(I32, unit))
            }
            (Like::Pop, _) => {
                let value = self.ask(Stub::Pop, this, this, this);
                let none = self.is(value, bits::HOLE);
                let next = self.b.create_block();
                self.b.ins().brif(none, other, &[], next, &[]);
                self.b.switch_to_block(next);
                Side::Boxed(value)
            }
            (Like::Push, _) => {
                let value = self.boxed(first);
                let length = self.ask(Stub::Push, this, value, value);
                let none = self.is(length, bits::HOLE);
                let next = self.b.create_block();
                self.b.ins().brif(none, other, &[], next, &[]);
                self.b.switch_to_block(next);
                Side::Boxed(length)
            }
            _ => {
                let second = match given.get(1) {
                    Some(&slot) => self.numeric(Operand::Slot(slot)),
                    None => first,
                };
                match self.built_in_of(like, first, second, other) {
                    // Mostly an index, or a count.
                    Side::Float(number) if like.whole_result() => Side::Boxed(self.compact(number)),
                    side => side,
                }
            }
        };
        // Taken here and not before: the step is the call's only when this did it.
        let steps = self.load(self.given, offset_of!(Context, steps));
        let steps = self.b.ins().iadd_imm_s(steps, -1);
        self.store(steps, self.given, offset_of!(Context, steps));
        self.set(dst, side);
        let next = self.blocks[&to];
        self.b.ins().jump(next, &[]);
        self.b.switch_to_block(other);
        self.own().known = known;
    }

    /// What only functions have.
    pub(crate) fn step_of_function(&mut self, from: i32, op: Op) {
        match op {
            Op::Leave => {
                let leave = self.planned(from);
                self.b.ins().jump(leave, &[]);
            }
            Op::Runtime { what, dst, args } => {
                let args = self.given_value(args);
                let at = self.instruction(from);
                let at = self.b.ins().bor_imm_u(at, i64::from(dst) << 32);
                let stub = match what {
                    Runtime::Native => Stub::Native,
                    Runtime::Host => Stub::Host,
                    Runtime::CopyProperties => Stub::CopyProperties,
                };
                let odd = self.ask(stub, args, at, self.frame);
                let (next, other, rest) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
                self.cold(other);
                self.cold(rest);
                self.b.ins().brif(odd, other, &[], next, &[]);
                self.b.switch_to_block(other);
                let (failed, leave) = (self.leaves_as(from, left::FAILED), self.planned(from));
                // JavaScript may have run for the host's, and this code be told of things that moved.
                let collects_here = everywhere() && !matches!(what, Runtime::Host);
                let due = if collects_here { self.b.create_block() } else { self.leaves_as(from + 1, left::DUE) };
                let is_it = self.b.ins().icmp_imm_u(IntCC::Equal, odd, helpers::DUE as i64);
                self.b.ins().brif(is_it, due, &[], rest, &[]);
                if collects_here {
                    self.b.set_cold_block(due);
                    self.b.switch_to_block(due);
                    self.collects_now(from + 1, next);
                }
                self.b.switch_to_block(rest);
                let is_it = self.b.ins().icmp_imm_u(IntCC::Equal, odd, helpers::FAILED as i64);
                self.b.ins().brif(is_it, failed, &[], leave, &[]);
                self.b.switch_to_block(next);
                self.own().known.remove(&dst);
            }
            Op::Cross { .. } | Op::Throw => {
                let leave = self.leaves_as(from, left::CROSSES);
                self.b.ins().jump(leave, &[]);
            }
            Op::StepInto { iterator, next, value, item, done } => self.step_into(from, iterator, next, value, item, done),
            Op::Yield { dst, src } => {
                let value = self.value(src);
                let visiting = self.field_of_context(offset_of!(Context, visiting));
                let back = self.b.create_block();
                let leave = self.leaves_as(from, left::CROSSES);
                self.b.ins().brif(visiting, back, &[], leave, &[]);
                self.b.switch_to_block(back);
                let at = self.instruction(from + 1);
                let dst = self.b.ins().iconst(I64, i64::from(dst));
                self.ask(Stub::StepBack, at, dst, dst);
                let yielded = self.b.ins().iconst(I64, left::YIELDED as i64);
                self.returns(yielded, value);
            }
            Op::This { dst } | Op::Callee { dst } | Op::Mode { dst } => {
                let at = match op {
                    Op::This { .. } => offset_of!(Context, this),
                    Op::Mode { .. } => offset_of!(Context, mode),
                    _ => offset_of!(Context, callee),
                };
                let place = self.field_of_context(at);
                let value = self.load(place, 0);
                self.set(dst, Side::Boxed(value));
            }
            Op::UnitAt { point, dst, text, at } => {
                let (text, at) = (self.value(text), self.value(at));
                let point = self.b.ins().iconst(I64, i64::from(point));
                let leave = self.exit(leaves(from));
                let unit = self.ask(Stub::Unit, text, at, point);
                let none = self.is(unit, bits::HOLE);
                let next = self.b.create_block();
                self.b.ins().brif(none, leave, &[], next, &[]);
                self.b.switch_to_block(next);
                let low = self.b.ins().ireduce(I32, unit);
                self.set(dst, Side::Int(low));
            }
            Op::JumpTest { src, test, yes, no } => {
                let (yes, no) = (self.target(from, yes), self.target(from, no));
                let value = self.value(src);
                self.type_test(value, test, yes, no);
            }
            Op::Switch { src, table } => {
                let region = self.own().region;
                let Cases { cases, default } = &region.switches[table as usize];
                let default = self.target(from, *default);
                let side = self.get(src);
                let value = match side {
                    Side::Int(value) => value,
                    side => {
                        let value = self.boxed(side);
                        let (ints, others) = (self.b.create_block(), self.b.create_block());
                        let int = self.b.append_block_param(ints, I32);
                        let is_int = self.is_int(value);
                        let low = self.b.ins().ireduce(I32, value);
                        self.b.ins().brif(is_int, ints, &[BlockArg::Value(low)], others, &[]);
                        // A whole number may be a float, and is the case that it equals.
                        self.b.switch_to_block(others);
                        let number = self.float(Side::Boxed(value), default);
                        let low = self.b.ins().fcvt_to_sint_sat(I32, number);
                        let back = self.b.ins().fcvt_from_sint(F64, low);
                        let whole = self.b.ins().fcmp(FloatCC::Equal, back, number);
                        self.b.ins().brif(whole, ints, &[BlockArg::Value(low)], default, &[]);
                        self.b.switch_to_block(ints);
                        int
                    }
                };
                let mut switch = Switch::new();
                for &(value, to) in cases {
                    let to = self.target(from, to);
                    switch.set_entry(u128::from(value as u32), to);
                }
                switch.emit(&mut self.b, value, default);
            }
            Op::Call { dst, callee, args, count, spread } => {
                let takes = callee.takes();
                let undefined = self.bits(bits::UNDEFINED);
                let (callee, this) = match callee {
                    Callee::Known(at) => (self.given_value(at), undefined),
                    Callee::Slot(slot) => (self.value(slot), undefined),
                    Callee::On { callee, this, like } => {
                        let leave = self.planned(from);
                        let constructing = self.field_of_context(offset_of!(Context, constructing));
                        let plain = self.b.ins().icmp_imm_u(IntCC::Equal, constructing, 0);
                        self.go_on_if(plain, leave);
                        let (callee, this) = (self.value(callee), self.value(this));
                        // Not `push`, which is done on what it is called on, and by the name.
                        if let Some(like) = like.filter(|&like| like != Like::Push && like.takes(count.into()) && !spread) {
                            self.built_in(from + takes, dst, like, callee, this, (args as usize, count));
                        }
                        (callee, this)
                    }
                    Callee::Getter { object, site } => {
                        let object = self.value(object);
                        (self.getter(from, dst, object, site), object)
                    }
                    Callee::Super { class, this } => {
                        let (class, this) = (self.value(class), self.value(this));
                        (self.construct_super(from, dst, class, this, (args as usize, count.into())), this)
                    }
                    Callee::Method { object, site, like } => {
                        let leave = self.planned(from);
                        let object = self.value(object);
                        let callee = self.find(object, site, Stub::Method, leave);
                        if let Some(like) = like.filter(|like| like.takes(count.into()) && !spread) {
                            self.built_in(from + takes, dst, like, callee, object, (args as usize, count));
                        }
                        (callee, object)
                    }
                };
                let above = self.put_above((args as usize, count.into()));
                let mut given = Count::Known(count.into());
                if spread {
                    let leave = self.planned(from);
                    let count = self.b.ins().iconst(I64, i64::from(count));
                    let count = self.ask(Stub::Spread, above, count, count);
                    let none = self.is(count, bits::HOLE);
                    let next = self.b.create_block();
                    self.b.ins().brif(none, leave, &[], next, &[]);
                    self.b.switch_to_block(next);
                    given = Count::Found(count);
                }
                self.call(from, from + takes, dst, callee, this, given);
            }
            Op::Given { dst, at } => {
                let value = self.given_value(at);
                self.set(dst, Side::Boxed(value));
            }
            Op::Length { dst, object, site } => {
                let leave = self.exit(leaves(from));
                self.length(dst, object, Some(site), leave);
            }
            Op::Free { dst, site } => {
                let site = self.site(site);
                let leave = self.planned(from);
                self.answer(dst, Stub::Free, site, site, site, leave);
            }
            Op::New { .. } => self.new_object(from, op),
            Op::Constructed { dst, value, object } => {
                let (value, object) = (self.value(value), self.value(object));
                let new = self.ask(Stub::Constructed, value, object, object);
                self.set(dst, Side::Boxed(new));
            }
            Op::Ask { what, dst, a, b, c } => {
                let [a, b, c] = [a, b, c].map(|slot| self.value(slot));
                let leave = self.planned(from);
                let answer = self.ask_at(offset_of!(Context, helpers), offset_of!(Helpers, asks) + what as usize * 8, a, b, c);
                let none = self.is(answer, bits::HOLE);
                let next = self.b.create_block();
                self.b.ins().brif(none, leave, &[], next, &[]);
                self.b.switch_to_block(next);
                if !what.writes() {
                    self.set(dst, Side::Boxed(answer));
                }
                if matches!(what, Ask::ArrayPush | Ask::ArrayExtend | Ask::PrivateAdd | Ask::AsyncStart | Ask::AsyncAwait | Ask::AsyncResolve | Ask::LastResult | Ask::NewGenerator | Ask::Join) {
                    self.collects(from + 1);
                }
            }
            Op::DefineProperty { object, site, src } => {
                let leave = self.planned(from);
                self.put(object, site, src, Stub::Define, leave);
            }
            Op::SwitchText { src, table, words } => {
                let region = self.own().region;
                let Cases { cases, default } = &region.switches[table as usize];
                let default = self.target(from, *default);
                let value = self.value(src);
                let words = self.given_value(words);
                let far = self.ask(Stub::FindCase, value, words, words);
                let far = self.b.ins().ireduce(I32, far);
                let mut switch = Switch::new();
                for &(offset, to) in cases {
                    let to = self.target(from, to);
                    switch.set_entry(u128::from(offset as u32), to);
                }
                switch.emit(&mut self.b, far, default);
            }
            Op::TryEnter { passes, slot, target } => {
                let at = self.instruction(target);
                let more = self.b.ins().iconst(I64, i64::from(slot) << 32 | i64::from(passes) << 48);
                let at = self.b.ins().bor(at, more);
                let slots = i64::from(self.own().function.slots);
                let slots = self.b.ins().iconst(I64, slots);
                self.ask(Stub::TryEnter, at, self.frame, slots);
            }
            Op::TryExit { count } => {
                let count = self.b.ins().iconst(I64, i64::from(count));
                self.ask(Stub::TryExit, count, count, count);
            }
            Op::SuperProperty { dst, home, key } => {
                let (home, key) = (self.value(home), self.value(key));
                let leave = self.planned(from);
                self.answer(dst, Stub::SuperProperty, home, key, key, leave);
            }
            Op::PlainArray { dst, src, strings } => {
                let value = self.value(src);
                let strings = self.b.ins().iconst(I64, i64::from(strings));
                let leave = self.planned(from);
                self.answer(dst, Stub::PlainArray, value, strings, strings, leave);
            }
            Op::Make { dst, what, args, count } => self.make(from, dst, what, (args as usize, count.into())),
            // Whoever called it takes the frame's record away.
            Op::Return { src } => {
                let value = self.value(src);
                self.gives_back(value);
            }
            Op::ReturnIs { bits } => {
                let value = self.bits(bits);
                self.gives_back(value);
            }
            _ => unreachable!("`Lower::step` does the others"),
        }
    }

    /// A step of `for...of`. The code of a generator is called on the generator's own stack, and
    /// returns where it yields.
    fn step_into(&mut self, from: i32, iterator: u16, next: u16, value: u16, item: i32, done: i32) {
        let given = self.given;
        let (iterator, next) = (self.value(iterator), self.value(next));
        let place = self.b.ins().iadd_imm_s(self.frame, i64::from(value) * 8);
        let how = self.ask(Stub::StepInto, iterator, next, place);
        let (is_item, is_done) = (self.target(from, item), self.target(from, done));
        let (goes, other, over, back, left) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.cold(left);
        let is_step = self.b.ins().icmp_imm_u(IntCC::Equal, how, helpers::STEPS as i64);
        self.b.ins().brif(is_step, goes, &[], other, &[]);

        self.b.switch_to_block(goes);
        let [code, frame, at, constants, way] = [0, 1, 2, 3, 4].map(|at| self.load(given, offset_of!(Context, entered) + at * 8));
        let undefined = self.bits(bits::UNDEFINED);
        let signature = self.own().codes;
        let call = self.b.ins().call_indirect(signature, code, &[given, frame, at, constants, way, undefined, undefined]);
        let &[gave, yielded] = self.b.inst_results(call) else { unreachable!("it gives two") };
        let is_back = self.b.ins().icmp_imm_u(IntCC::Equal, gave, left::YIELDED as i64);
        let ended = self.b.create_block();
        self.b.ins().brif(is_back, back, &[], ended, &[]);
        self.b.switch_to_block(back);
        self.store(yielded, self.frame, usize::from(value) * 8);
        self.b.ins().jump(is_item, &[]);
        self.b.switch_to_block(ended);
        self.b.ins().brif(gave, left, &[], over, &[]);
        self.b.switch_to_block(over);
        self.ask(Stub::StepOver, given, given, given);
        self.b.ins().jump(is_done, &[]);
        self.b.switch_to_block(left);
        let at = self.instruction(from);
        let slots = i64::from(self.own().function.slots);
        let slots = self.b.ins().iconst(I64, slots);
        self.ask(Stub::StepLeft, at, self.frame, slots);
        self.returns(gave, gave);

        // One of the runtime's, which is done.
        self.b.switch_to_block(other);
        let ends = self.b.create_block();
        let is_it = self.b.ins().icmp_imm_u(IntCC::Equal, how, helpers::ITEM as i64);
        let has = self.b.create_block();
        self.b.ins().brif(is_it, has, &[], ends, &[]);
        self.b.switch_to_block(has);
        // A pair is a new array.
        self.collects(item);
        self.b.ins().jump(is_item, &[]);
        self.b.switch_to_block(ends);
        let leave = self.leaves_as(from, left::CROSSES);
        let is_it = self.b.ins().icmp_imm_u(IntCC::Equal, how, helpers::OVER as i64);
        self.b.ins().brif(is_it, is_done, &[], leave, &[]);
    }

    pub(crate) fn gives_back(&mut self, value: Value) {
        let returned = self.b.ins().iconst(I64, left::RETURNED as i64);
        self.returns(returned, value);
    }
}
