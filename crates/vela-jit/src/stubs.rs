//! What all functions' code shares: the ways of a step that are not the usual one. Code asks a stub
//! something, by the platform's calling convention; most are the runtime's.

use vela_vm::ElementKind;
use crate::functions::Whole;
use crate::kinds::Kinds;
use crate::lower::{Lower, Side};
use crate::webs::Webs;
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::types::{F64, I32, I64};
use cranelift_codegen::ir::{AbiParam, Block, BlockArg, Function, InstBuilder, MemFlagsData, Signature, Value};
use cranelift_codegen::isa::{CallConv, TargetIsa};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Switch};
use std::collections::HashMap;
use std::mem::offset_of;
use vela_vm::tier::everywhere;
use vela_vm::tier::layout_of_calls as calls;
use vela_vm::tier::{Context, Frame, Helpers, Region, Way, bits, helpers, layout};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Stub {
    // Those written here, each at its place in [Context::stubs]:
    /// [vela_vm::tier::Shim].
    Shim,
    /// A property that a site's cache finds, or the one that all sites share: an object's own or
    /// its prototype's, and one of an array's or a string's.
    Read,
    /// A write of an object's property that either cache tells how to make; and the definition of
    /// one, of which only the site's tells.
    Write,
    Define,
    /// ToInt32 of a number.
    Low,
    /// Everything of a call but going there (see [enters]).
    Enter,
    /// The same of a function that was not called lately, or is one of the runtime's.
    EnterOther,
    /// `===` of two values, which asks the runtime only where two strings' bits do not tell.
    Same,
    /// An element of a typed array, and of anything else as [Helpers::element] has it.
    TypedRead,
    /// Writes one, and anything else as [Helpers::set_element] does.
    TypedWrite,
    /// One unit of a string, which asks [Helpers::unit_at] for all that is not usual.
    Unit,
    /// `new` of a class that only stores, with a ready object; all else as [Helpers::construct]
    /// has it, and of the same things.
    New,
    /// `{}`, with a ready object; or as [Helpers::make] has it.
    Empty,
    /// `==` of two values, which asks [Helpers::alike] where their bits do not tell.
    Alike,
    /// Whether a value is true, which asks [Helpers::truthy] of what is seldom met.
    Truthy,
    // The runtime's, as [Helpers] says:
    LookUp,
    CallOther,
    Getter,
    ConstructSuper,
    UnitAt,
    Length,
    Free,
    Is,
    Property,
    Method,
    SetProperty,
    Make,
    Operate,
    Compare,
    Rest,
    Element,
    SetElement,
    Constructed,
    SuperProperty,
    DefineProperty,
    FindCase,
    TryEnter,
    TryExit,
    PlainArray,
    Spread,
    StepInto,
    StepOver,
    StepBack,
    StepLeft,
    Native,
    Host,
    CopyProperties,
    Push,
    Pop,
    Body,
    Refuel,
    Collect,
}

/// Those that are written here, in order.
pub(crate) const WRITTEN: [Stub; 15] = [Stub::Shim, Stub::Read, Stub::Write, Stub::Define, Stub::Low, Stub::Enter, Stub::EnterOther, Stub::Same, Stub::TypedRead, Stub::TypedWrite, Stub::Unit, Stub::New, Stub::Empty, Stub::Alike, Stub::Truthy];

impl Stub {
    /// Where [Helpers] has it, when it is one of the runtime's.
    pub(crate) fn of_runtime(self) -> Option<usize> {
        Some(match self {
            Self::Shim | Self::Read | Self::Write | Self::Define | Self::Low | Self::Enter | Self::EnterOther | Self::Same | Self::TypedRead | Self::TypedWrite | Self::Unit | Self::New | Self::Empty | Self::Alike | Self::Truthy => return None,
            Self::LookUp => offset_of!(Helpers, look_up),
            Self::CallOther => offset_of!(Helpers, call_other),
            Self::Getter => offset_of!(Helpers, getter),
            Self::ConstructSuper => offset_of!(Helpers, construct_super),
            Self::UnitAt => offset_of!(Helpers, unit_at),
            Self::Length => offset_of!(Helpers, length),
            Self::Free => offset_of!(Helpers, free),
            Self::Is => offset_of!(Helpers, is),
            Self::Property => offset_of!(Helpers, property),
            Self::Method => offset_of!(Helpers, method),
            Self::SetProperty => offset_of!(Helpers, set_property),
            Self::Make => offset_of!(Helpers, make),
            Self::Operate => offset_of!(Helpers, operate),
            Self::Compare => offset_of!(Helpers, compare),
            Self::Rest => offset_of!(Helpers, rest),
            Self::Element => offset_of!(Helpers, element),
            Self::SetElement => offset_of!(Helpers, set_element),
            Self::Constructed => offset_of!(Helpers, constructed),
            Self::SuperProperty => offset_of!(Helpers, super_property),
            Self::DefineProperty => offset_of!(Helpers, define_property),
            Self::FindCase => offset_of!(Helpers, find_case),
            Self::TryEnter => offset_of!(Helpers, try_enter),
            Self::TryExit => offset_of!(Helpers, try_exit),
            Self::PlainArray => offset_of!(Helpers, plain_array),
            Self::Spread => offset_of!(Helpers, spread),
            Self::StepInto => offset_of!(Helpers, step_into),
            Self::StepOver => offset_of!(Helpers, step_over),
            Self::StepBack => offset_of!(Helpers, step_back),
            Self::StepLeft => offset_of!(Helpers, step_left),
            Self::Native => offset_of!(Helpers, native),
            Self::Host => offset_of!(Helpers, host),
            Self::CopyProperties => offset_of!(Helpers, copy_properties),
            Self::Push => offset_of!(Helpers, push),
            Self::Pop => offset_of!(Helpers, pop),
            Self::Body => offset_of!(Helpers, body),
            Self::Refuel => offset_of!(Helpers, refuel),
            Self::Collect => offset_of!(Helpers, collect),
        })
    }
}

/// Of a function's code: [vela_vm::tier::Shim], but for the code, by a convention of its own. It
/// gives how it left ([vela_vm::tier::left]) and, when it returned, what.
pub(crate) fn code() -> Signature {
    let mut signature = Signature::new(CallConv::Tail);
    signature.params.extend([AbiParam::new(I64); 7]);
    signature.returns.extend([AbiParam::new(I64); 2]);
    signature
}

/// What [Stub::Enter] is told of a call beside its values.
#[derive(Clone, Copy)]
pub(crate) struct Called {
    /// Where the result goes.
    pub dst: u16,
    pub count: u16,
    /// The slots of the caller's frame.
    pub slots: u16,
    /// Whether it may be a function of the runtime's.
    pub runtimes: bool,
}

impl Called {
    pub(crate) const COUNT: i64 = 16;
    const SLOTS: i64 = 32;
    const RUNTIMES: i64 = 48;

    pub(crate) fn word(self) -> u64 {
        u64::from(self.dst) | u64::from(self.count) << Self::COUNT | u64::from(self.slots) << Self::SLOTS | u64::from(self.runtimes) << Self::RUNTIMES
    }
}

/// What the record of a call is made of: the caller's frame and its slots, the function's
/// identity, the instruction to go on at, and where the result goes.
pub(crate) struct Record {
    pub frame: Value,
    pub identity: Value,
    pub back: Value,
    pub slots: Value,
    pub dst: Value,
}

/// Why [Stub::Enter] entered nothing.
pub(crate) mod entered {
    /// The call is the interpreter's.
    pub const NOT: u64 = 0;
    /// It is done; and a collection is due.
    pub const DONE: u64 = 1;
    pub const DUE: u64 = 2;
    pub const FAILED: u64 = 3;
    /// It was done by code that left: how is where the function's first instruction would be.
    pub const LEFT: u64 = 4;
}

/// Of [Stub::Enter]: the context, the frame, the instruction to go on at, the function, what it is
/// called on, and a [Called]. The arguments are above the frame. It makes the record of the call
/// and gives the code to call, which the caller does itself: the processor tells calls apart by
/// where they are. With that the constants, the function's first instruction, the function and what
/// it is called on; or no code, and [entered] for the constants.
pub(crate) fn enters() -> Signature {
    let mut signature = Signature::new(CallConv::Tail);
    signature.params.extend([AbiParam::new(I64); 6]);
    signature.returns.extend([AbiParam::new(I64); 5]);
    signature
}

/// Of a stub, which is that of the runtime's: [vela_vm::tier::Helper].
pub(crate) fn asked(isa: &dyn TargetIsa) -> Signature {
    let mut signature = Signature::new(isa.default_call_conv());
    signature.params.extend([AbiParam::new(I64); 4]);
    signature.returns.push(AbiParam::new(I64));
    signature
}

/// Writes `stub`, one of [WRITTEN].
pub(crate) fn write(stub: Stub, isa: &dyn TargetIsa, func: &mut Function, context: &mut FunctionBuilderContext) {
    func.signature = match stub {
        Stub::Shim => {
            let mut signature = code();
            signature.call_conv = isa.default_call_conv();
            signature.params.push(AbiParam::new(I64));
            signature
        }
        Stub::Enter | Stub::EnterOther => enters(),
        _ => asked(isa),
    };
    let region = Region::default();
    let (webs, kinds) = (Webs::none(&region), Kinds::none());
    let mut b = FunctionBuilder::new(func, context);
    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    let args = b.block_params(entry).to_vec();
    let function = Frame { params: 0, captures: 0, cleared: 0, slots: 0, counting: false };
    let whole = Whole::new(&region, function, args[0], isa, &mut b);
    let mut lower = Lower::whole_function(b, &webs, &kinds, args[0], args[1], whole, HashMap::new());
    match stub {
        Stub::Shim => {
            let signature = lower.own().codes;
            let call = lower.b.ins().call_indirect(signature, args[7], &args[..7]);
            let gives = lower.b.inst_results(call).to_vec();
            lower.b.ins().return_(&gives);
        }
        Stub::Enter => lower.stub_enter(&args),
        Stub::EnterOther => lower.stub_enter_other(&args),
        Stub::Read => lower.stub_read(&args),
        Stub::Write => lower.stub_write(&args, false),
        Stub::Define => lower.stub_write(&args, true),
        Stub::Same => lower.stub_same(&args),
        Stub::Alike => lower.stub_alike(&args),
        Stub::Truthy => lower.stub_truthy(&args),
        Stub::TypedRead => lower.stub_typed_read(&args),
        Stub::TypedWrite => lower.stub_typed_write(&args),
        Stub::Unit => lower.stub_unit(&args),
        Stub::New => lower.stub_new(&args),
        Stub::Empty => lower.stub_empty(&args),
        Stub::Low => {
            let none = lower.b.create_block();
            let low = lower.to_int32(Side::Boxed(args[1]), none);
            let low = lower.b.ins().uextend(I64, low);
            lower.gives(low);
            lower.nothing(none);
        }
        _ => unreachable!("the runtime has it"),
    }
    lower.b.seal_all_blocks();
    lower.b.finalize(isa.frontend_config());
}

impl Lower<'_> {
    /// Answers with `value`.
    fn gives(&mut self, value: Value) {
        self.b.ins().return_(&[value]);
    }

    /// Answers with nothing, in `block`.
    fn nothing(&mut self, block: Block) {
        self.b.switch_to_block(block);
        let hole = self.bits(bits::HOLE);
        self.gives(hole);
    }

    fn part(&mut self, word: Value, from: i64) -> Value {
        let part = self.b.ins().ushr_imm_u(word, from);
        self.b.ins().band_imm_u(part, 0xffff)
    }

    /// Enters nothing, for this.
    fn enters_not(&mut self, why: u64) {
        let (none, why) = (self.bits(0), self.bits(why));
        self.b.ins().return_(&[none, why, none, none, none]);
    }

    fn stub_enter(&mut self, args: &[Value]) {
        let &[given, frame, back, callee, this, call] = args else { return };
        let (leave, other) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(leave);
        self.b.set_cold_block(other);
        // Nothing is done before all is known to be there: a step, a function called lately, its
        // code, and room for its frame and the record.
        let steps = self.load(given, offset_of!(Context, steps));
        // With no step left, the other stub asks for more where code stays for that.
        self.go_on_if(steps, if everywhere() { other } else { leave });
        let targets = self.field_of_context(offset_of!(Context, targets));
        let index = self.b.ins().band_imm_u(callee, calls::TARGETS as i64 - 1);
        let target = self.item(targets, index, calls::TARGET);
        let known = self.load(target, calls::TARGET_CALLEE);
        let same = self.b.ins().icmp(IntCC::Equal, known, callee);
        self.go_on_if(same, other);
        let entry = self.field(target, calls::TARGET_ENTRY);
        let all = self.field_of_context(offset_of!(Context, ways));
        let way = self.item(all, entry, size_of::<Way>());
        let code = self.load(way, offset_of!(Way, code));
        self.go_on_if(code, leave);
        let depth = self.load(given, offset_of!(Context, depth));
        let deepest = self.field_of_context(offset_of!(Context, deepest));
        let room = self.b.ins().icmp(IntCC::UnsignedLessThan, depth, deepest);
        self.go_on_if(room, leave);
        // And on the thread's own stack.
        let here = self.b.ins().get_stack_pointer(I64);
        let lowest = self.field_of_context(offset_of!(Context, lowest));
        let room = self.b.ins().icmp(IntCC::UnsignedGreaterThan, here, lowest);
        self.go_on_if(room, leave);
        let slots = self.part(call, Called::SLOTS);
        let size = self.b.ins().uload16(I64, MemFlagsData::trusted(), target, calls::TARGET_FRAME as i32);
        let top = self.item(frame, slots, 8);
        let end = self.item(top, size, 8);
        // Less what has to be above it.
        let last = self.field_of_context(offset_of!(Context, last_top));
        let room = self.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, end, last);
        self.go_on_if(room, leave);

        let steps = self.b.ins().iadd_imm_s(steps, -1);
        self.store(steps, given, offset_of!(Context, steps));
        let identity = self.load(target, calls::TARGET_IDENTITY);
        let dst = self.b.ins().band_imm_u(call, 0xffff);
        self.makes_record(depth, Record { frame, identity, back, slots, dst });
        let captures = self.field(target, calls::TARGET_CAPTURES);
        let captures = self.b.ins().ishl_imm_u(captures, 32);
        let count = self.part(call, Called::COUNT);
        let called_with = self.b.ins().bor(captures, count);
        self.store(called_with, given, offset_of!(Context, called_with));
        let constants = self.load(way, offset_of!(Way, constants));
        self.b.ins().return_(&[code, constants, entry, callee, this]);

        // By a tail call, so that the usual way saves no registers.
        self.b.switch_to_block(other);
        self.goes_to(Stub::EnterOther, args);
        self.b.switch_to_block(leave);
        self.enters_not(entered::NOT);
    }

    /// Writes the record of a call at `depth`, which is one more then. The caller has looked that
    /// there is room for it.
    pub(crate) fn makes_record(&mut self, depth: Value, call: Record) {
        let Record { frame, identity, back, slots, dst } = call;
        let given = self.given;
        let frames = self.field_of_context(offset_of!(Context, frames));
        let record = self.item(frames, depth, calls::FRAME);
        self.store(identity, record, calls::FRAME_CLOSURE);
        let undefined = self.bits(bits::UNDEFINED);
        self.store(undefined, record, calls::FRAME_REALM);
        self.store_low(back, record, calls::FRAME_RETURN);
        let regs = self.field_of_context(offset_of!(Context, regs));
        let base = self.b.ins().isub(frame, regs);
        let base = self.b.ins().ushr_imm_u(base, 3);
        self.store_low(base, record, calls::FRAME_BASE);
        let above = self.b.ins().iadd(base, slots);
        self.store_low(above, record, calls::FRAME_TOP);
        self.store_low(dst, record, calls::FRAME_DST);
        let depth = self.b.ins().iadd_imm_s(depth, 1);
        self.store(depth, given, offset_of!(Context, depth));
    }

    fn goes_to(&mut self, stub: Stub, args: &[Value]) {
        let code = self.stub_code(stub);
        let signature = self.own().enters;
        self.b.ins().return_call_indirect(signature, code, args);
    }

    fn stub_enter_other(&mut self, args: &[Value]) {
        let &[given, frame, back, callee, this, call] = args else { return };
        // With no step left, the call's is the first of the new ones.
        if everywhere() {
            let (begins, empty, never) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
            self.b.set_cold_block(empty);
            self.b.set_cold_block(never);
            let steps = self.load(given, offset_of!(Context, steps));
            self.b.ins().brif(steps, begins, &[], empty, &[]);
            self.b.switch_to_block(empty);
            let unspent = self.bits(1);
            let more = self.ask(Stub::Refuel, unspent, unspent, unspent);
            self.b.ins().brif(more, begins, &[], never, &[]);
            self.b.switch_to_block(never);
            self.enters_not(entered::NOT);
            self.b.switch_to_block(begins);
        }
        let slots = self.part(call, Called::SLOTS);
        let count = self.part(call, Called::COUNT);
        let above = self.item(frame, slots, 8);
        let count = self.b.ins().ishl_imm_u(count, 48);
        let above = self.b.ins().bor(above, count);
        let runtimes = self.part(call, Called::RUNTIMES);
        let (any, own, asked) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let value = self.b.append_block_param(asked, I64);
        self.b.ins().brif(runtimes, any, &[], own, &[]);
        for (block, stub) in [(any, Stub::CallOther), (own, Stub::LookUp)] {
            self.b.switch_to_block(block);
            let value = self.ask(stub, callee, this, above);
            self.b.ins().jump(asked, &[BlockArg::Value(value)]);
        }
        self.b.switch_to_block(asked);
        let [found, again, left, native, nothing, failed] = [(); 6].map(|()| self.b.create_block());
        for (bits, to) in [(helpers::FOUND, found), (helpers::AGAIN, again), (helpers::LEFT, left), (helpers::BODY, native), (bits::UNINIT, nothing), (bits::HOLE, failed)] {
            let is_it = self.is(value, bits);
            let next = self.b.create_block();
            self.b.ins().brif(is_it, to, &[], next, &[]);
            self.b.switch_to_block(next);
        }
        let dst = self.b.ins().band_imm_u(call, 0xffff);
        let place = self.item(frame, dst, 8);
        self.store(value, place, 0);
        let due = self.load(given, offset_of!(Context, due));
        let (is_due, done) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(due, is_due, &[], done, &[]);
        for (block, why) in [(done, entered::DONE), (is_due, entered::DUE), (nothing, entered::NOT), (failed, entered::FAILED)] {
            self.b.switch_to_block(block);
            self.enters_not(why);
        }
        // A native body, which the runtime calls from here, with the arguments where they are.
        self.b.switch_to_block(native);
        let dst = self.b.ins().band_imm_u(call, 0xffff);
        let dst = self.b.ins().ishl_imm_u(dst, 32);
        let into = self.b.ins().bor(slots, dst);
        let odd = self.ask(Stub::Body, back, frame, into);
        let other = self.b.create_block();
        self.b.ins().brif(odd, other, &[], done, &[]);
        self.b.switch_to_block(other);
        for (answer, to) in [(helpers::DUE, is_due), (helpers::FAILED, failed)] {
            let is_it = self.b.ins().icmp_imm_u(IntCC::Equal, odd, answer as i64);
            let next = self.b.create_block();
            self.b.ins().brif(is_it, to, &[], next, &[]);
            self.b.switch_to_block(next);
        }
        self.b.ins().jump(nothing, &[]);
        self.b.switch_to_block(left);
        // As [vela_vm::tier::Helpers::step_left] has it: the slots, and where the result goes.
        let dst = self.b.ins().band_imm_u(call, 0xffff);
        let dst = self.b.ins().ishl_imm_u(dst, 32);
        let more = self.b.ins().bor(slots, dst);
        self.ask(Stub::StepLeft, back, frame, more);
        let how = self.load(given, offset_of!(Context, entered));
        let (none, why) = (self.bits(0), self.bits(entered::LEFT));
        self.b.ins().return_(&[none, why, how, none, none]);
        self.b.switch_to_block(found);
        self.goes_to(Stub::Enter, args);
        self.b.switch_to_block(again);
        let [callee, this, count] = [0, 1, 2].map(|at| self.load(given, offset_of!(Context, again) + at * 8));
        let rest = self.bits(!(0xffff << Called::COUNT));
        let call = self.b.ins().band(call, rest);
        let count = self.b.ins().ishl_imm_u(count, Called::COUNT);
        let call = self.b.ins().bor(call, count);
        self.goes_to(Stub::Enter, &[given, frame, back, callee, this, call]);
    }

    /// The cache that `table`, one that all sites share, has for structure `shape` and the name
    /// of `site`, which is for that structure; goes to `none` without one.
    fn shared(&mut self, table: usize, shape: Value, site: Value, none: Block) -> Value {
        let table = self.field_of_context(table);
        let atom = self.field(site, layout::SITE_ATOM);
        let by = |lower: &mut Self, value: Value, factor: u32| {
            let value = lower.b.ins().ireduce(I32, value);
            lower.b.ins().imul_imm_u(value, i64::from(factor))
        };
        let (of, name) = (by(self, shape, layout::HASH_SHAPE), by(self, atom, layout::HASH_ATOM));
        let mixed = self.b.ins().bxor(of, name);
        let mixed = self.b.ins().uextend(I64, mixed);
        let shift = self.field(table, layout::SHARED_SHIFT);
        let place = self.b.ins().ushr(mixed, shift);
        let at = self.load(table, layout::SHARED_AT);
        let entry = self.item(at, place, layout::ENTRY);
        let of = self.field(entry, layout::ENTRY_SHAPE);
        let name = self.field(entry, layout::ENTRY_ATOM);
        let of = self.b.ins().icmp(IntCC::Equal, of, shape);
        let name = self.b.ins().icmp(IntCC::Equal, name, atom);
        let both = self.b.ins().band(of, name);
        self.go_on_if(both, none);
        let ic = self.b.ins().iadd_imm_s(entry, layout::ENTRY_IC as i64);
        // A getter's has another `shape`.
        let known = self.field(ic, layout::IC_SHAPE);
        let same = self.b.ins().icmp(IntCC::Equal, shape, known);
        self.go_on_if(same, none);
        // The site has what was found last, which the code looks at first.
        let site_ic = self.b.ins().iadd_imm_s(site, layout::SITE_IC as i64);
        for at in (0..layout::ENTRY - layout::ENTRY_IC).step_by(8) {
            let word = self.load(ic, at);
            self.store(word, site_ic, at);
        }
        ic
    }

    /// Goes to `none` when the prototypes that cache `ic` assumes things of have changed.
    fn holds(&mut self, ic: Value, none: Block) {
        let chain = self.field(ic, layout::IC_CHAIN);
        let chains = self.field_of_context(offset_of!(Context, chains));
        let chain = self.item(chains, chain, calls::CHAIN);
        let now = self.field(chain, calls::CHAIN_COUNT);
        let then = self.field(ic, layout::IC_COUNT);
        let same = self.b.ins().icmp(IntCC::Equal, now, then);
        self.go_on_if(same, none);
    }

    /// Of [Stub::New]: the context, the `prototype`, the class, and where the arguments are with
    /// how many in the high 16 bits. All that may refuse is asked before anything is taken.
    fn stub_new(&mut self, args: &[Value]) {
        let &[given, proto, class, all] = args else { return };
        let none = self.b.create_block();
        self.b.set_cold_block(none);

        let ready = self.field_of_context(offset_of!(Context, ready));
        let count = self.field(ready, 0);
        let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, count, 0);
        self.go_on_if(some, none);
        let high = self.b.ins().ushr_imm_u(class, 32);
        let hash = self.b.ins().bxor(class, high);
        let place = self.b.ins().band_imm_u(hash, layout::stored::COUNT as i64 - 1);
        let quick = self.field_of_context(offset_of!(Context, stored));
        let quick = self.item(quick, place, layout::stored::SIZE);
        let asked = self.load(quick, layout::stored::CLASS);
        let same = self.b.ins().icmp(IntCC::Equal, asked, class);
        self.go_on_if(same, none);
        let asked = self.load(quick, layout::stored::PROTO);
        let same = self.b.ins().icmp(IntCC::Equal, asked, proto);
        self.go_on_if(same, none);
        let fields = self.field(quick, layout::stored::FIELDS);
        let planned = self.b.ins().icmp_imm_u(IntCC::NotEqual, fields, 0);
        self.go_on_if(planned, none);
        // A constructor that stores nothing asks nothing of the prototypes: its chain holds.
        let chain = self.field(quick, layout::stored::CHAIN_ID);
        let chains = self.field_of_context(offset_of!(Context, chains));
        let chain = self.item(chains, chain, calls::CHAIN);
        let now = self.field(chain, calls::CHAIN_COUNT);
        let then = self.field(quick, layout::stored::CHAIN_COUNT);
        let same = self.b.ins().icmp(IntCC::Equal, now, then);
        self.go_on_if(same, none);

        let shape = self.field(quick, layout::stored::SHAPE);
        let func = self.field(quick, layout::stored::FUNC);
        let (index, record) = self.take_ready(ready, count, shape, func);

        // The values, all of which are written before anything can collect.
        let start = self.field(record, layout::OBJECT_START);
        let eight = self.b.ins().ishl_imm_u(start, 3);
        let values = self.field_of_context(offset_of!(Context, values));
        let values = self.b.ins().iadd(values, eight);
        let arguments = self.field(quick, layout::stored::ARGUMENTS);
        let above = self.b.ins().band_imm_u(all, (1 << 48) - 1);
        let count = self.b.ins().ushr_imm_u(all, 48);
        let done = self.b.create_block();
        for field in 0..layout::stored::VALUES_COUNT {
            let more = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThan, fields, field as i64 + 1);
            self.go_on_if(more, done);
            let known = self.load(quick, layout::stored::VALUES + field * 8);
            let bit = self.b.ins().band_imm_u(arguments, 1 << field);
            let (argument, constant, store) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
            let value = self.b.append_block_param(store, I64);
            self.b.ins().brif(bit, argument, &[], constant, &[]);
            self.b.switch_to_block(constant);
            self.b.ins().jump(store, &[BlockArg::Value(known)]);
            self.b.switch_to_block(argument);
            let (given_one, missing) = (self.b.create_block(), self.b.create_block());
            let has = self.b.ins().icmp(IntCC::UnsignedLessThan, known, count);
            self.b.ins().brif(has, given_one, &[], missing, &[]);
            self.b.switch_to_block(given_one);
            let at = self.item(above, known, 8);
            let passed = self.load(at, 0);
            self.b.ins().jump(store, &[BlockArg::Value(passed)]);
            self.b.switch_to_block(missing);
            let undefined = self.bits(bits::UNDEFINED);
            self.b.ins().jump(store, &[BlockArg::Value(undefined)]);
            self.b.switch_to_block(store);
            self.store(value, values, field * 8);
        }
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);

        let undefined = self.bits(bits::UNDEFINED);
        self.store(undefined, given, offset_of!(Context, constructor));
        self.taken(given, index);

        self.b.switch_to_block(none);
        let made = self.ask_at(offset_of!(Context, helpers), offset_of!(Helpers, construct), proto, class, all);
        self.gives(made);
    }

    /// Of [Stub::Empty]: as [Helpers::make] of an object, which has no values.
    fn stub_empty(&mut self, args: &[Value]) {
        let &[given, what, from, count] = args else { return };
        let none = self.b.create_block();
        self.b.set_cold_block(none);
        let ready = self.field_of_context(offset_of!(Context, ready));
        let left = self.field(ready, 0);
        let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, left, 0);
        self.go_on_if(some, none);
        let heap = self.load(given, offset_of!(Context, heap));
        let shape = self.field(heap, layout::taken::ROOT);
        let func = self.bits(layout::taken::NO_MADE_FUNC.into());
        let (index, _) = self.take_ready(ready, left, shape, func);
        self.taken(given, index);
        self.b.switch_to_block(none);
        let made = self.ask_at(offset_of!(Context, helpers), offset_of!(Helpers, make), what, from, count);
        self.gives(made);
    }

    /// Takes the next of the `count` ready objects, which is more than none: its number and its
    /// record. It is live, with `shape` and `func`; [Self::taken] has to follow, with no way out
    /// in between.
    fn take_ready(&mut self, ready: Value, count: Value, shape: Value, func: Value) -> (Value, Value) {
        let trusted = MemFlagsData::trusted();
        let four = self.b.ins().ishl_imm_u(count, 2);
        let last = self.b.ins().iadd(ready, four);
        let index = self.field(last, 0);
        let rest = self.b.ins().iadd_imm_s(count, -1);
        self.b.ins().istore32(trusted, rest, ready, 0);
        let objects = self.field_of_context(offset_of!(Context, objects));
        let record = self.item(objects, index, layout::OBJECT);
        self.b.ins().istore32(trusted, shape, record, layout::OBJECT_SHAPE as i32);
        self.b.ins().istore32(trusted, func, record, layout::OBJECT_MADE_FUNC as i32);
        let states = self.field_of_context(offset_of!(Context, states));
        let state = self.b.ins().iadd(states, index);
        let live = self.bits(layout::taken::STATE.into());
        self.b.ins().istore8(trusted, live, state, 0);
        (index, record)
    }

    /// Counts object `index`, just taken, and answers with it.
    fn taken(&mut self, given: Value, index: Value) {
        let trusted = MemFlagsData::trusted();
        // As [vela_vm::tier::Context::due] has it after the runtime made one.
        let heap = self.load(given, offset_of!(Context, heap));
        let allocated = self.load(heap, layout::taken::ALLOCATED);
        let allocated = self.b.ins().iadd_imm_s(allocated, layout::taken::BYTES as i64);
        self.store(allocated, heap, layout::taken::ALLOCATED);
        let trigger = self.load(heap, layout::taken::TRIGGER);
        let over = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, allocated, trigger);
        let over = self.b.ins().uextend(I64, over);
        let stress = self.b.ins().uload8(I64, trusted, heap, layout::taken::STRESS as i32);
        let due = self.b.ins().bor(over, stress);
        self.store(due, given, offset_of!(Context, due));
        let top = self.bits(bits::OBJECT_TOP << bits::OBJECT_SHIFT);
        let object = self.b.ins().bor(top, index);
        self.gives(object);
    }

    /// Of [Stub::Read]: the context, the value, and the site.
    fn stub_read(&mut self, args: &[Value]) {
        let &[_, target, site, _] = args else { return };
        let none = self.b.create_block();
        let site_ic = self.b.ins().iadd_imm_s(site, layout::SITE_IC as i64);
        // With the cache; and the record of the object that has the property, and the cache.
        let found = self.b.create_block();
        let ic = self.b.append_block_param(found, I64);
        let own = self.b.append_block_param(found, I64);
        let has = self.b.create_block();
        let record = self.b.append_block_param(has, I64);
        let of = self.b.append_block_param(has, I64);
        // With the cache and no record: what the prototypes have.
        let above = self.b.create_block();
        let upper = self.b.append_block_param(above, I64);

        let other = self.b.create_block();
        let object = self.record_of(target, true, other);
        let shape = self.field(object, layout::OBJECT_SHAPE);
        let known = self.field(site_ic, layout::IC_SHAPE);
        let same = self.b.ins().icmp(IntCC::Equal, shape, known);
        let more = self.b.create_block();
        self.b.ins().brif(same, found, &[BlockArg::Value(site_ic), BlockArg::Value(object)], more, &[]);
        self.b.switch_to_block(more);
        let shared = self.shared(offset_of!(Context, shared), shape, site, none);
        self.b.ins().jump(found, &[BlockArg::Value(shared), BlockArg::Value(object)]);

        self.b.switch_to_block(found);
        let holder = self.field(ic, layout::IC_HOLDER);
        let is_own = self.b.ins().icmp_imm_u(IntCC::Equal, holder, i64::from(layout::OWN));
        let inherited = self.b.create_block();
        self.b.ins().brif(is_own, has, &[BlockArg::Value(own), BlockArg::Value(ic)], inherited, &[]);
        self.b.switch_to_block(inherited);
        self.b.ins().jump(above, &[BlockArg::Value(ic)]);

        // An array or a string, which only the site has a cache for.
        self.b.switch_to_block(other);
        let (array, text, kind) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let expected = self.b.append_block_param(kind, I64);
        let top = self.b.ins().ushr_imm_u(target, bits::OBJECT_SHIFT);
        let is_array = self.b.ins().icmp_imm_u(IntCC::Equal, top, bits::ARRAY_TOP as i64);
        self.b.ins().brif(is_array, array, &[], text, &[]);
        self.b.switch_to_block(array);
        let record_at = self.record_at(target, offset_of!(Context, arrays), layout::ARRAY);
        let props = self.field(record_at, layout::ARRAY_PROPS);
        let plain = self.b.ins().icmp_imm_u(IntCC::Equal, props, i64::from(layout::NO_OBJECT));
        self.go_on_if(plain, none);
        let arrays = self.bits(u64::from(layout::ARRAYS));
        self.b.ins().jump(kind, &[BlockArg::Value(arrays)]);
        self.b.switch_to_block(text);
        let top = self.b.ins().ushr_imm_u(target, bits::STR_SHIFT);
        let short = self.b.ins().icmp_imm_u(IntCC::Equal, top, bits::STR_TOP as i64);
        let long = self.b.ins().icmp_imm_u(IntCC::Equal, top, bits::HEAP_STR_TOP as i64);
        let string = self.b.ins().bor(short, long);
        self.go_on_if(string, none);
        let strings = self.bits(u64::from(layout::STRINGS));
        self.b.ins().jump(kind, &[BlockArg::Value(strings)]);
        self.b.switch_to_block(kind);
        let known = self.field(site_ic, layout::IC_SHAPE);
        let same = self.b.ins().icmp(IntCC::Equal, known, expected);
        self.go_on_if(same, none);
        self.b.ins().jump(above, &[BlockArg::Value(site_ic)]);

        self.b.switch_to_block(above);
        self.holds(upper, none);
        let holder = self.field(upper, layout::IC_HOLDER);
        let (absent, there) = (self.b.create_block(), self.b.create_block());
        let is_absent = self.b.ins().icmp_imm_u(IntCC::Equal, holder, i64::from(layout::ABSENT));
        self.b.ins().brif(is_absent, absent, &[], there, &[]);
        self.b.switch_to_block(absent);
        let undefined = self.bits(bits::UNDEFINED);
        self.gives(undefined);
        self.b.switch_to_block(there);
        let objects = self.field_of_context(offset_of!(Context, objects));
        let holder = self.item(objects, holder, layout::OBJECT);
        self.b.ins().jump(has, &[BlockArg::Value(holder), BlockArg::Value(upper)]);

        self.b.switch_to_block(has);
        let start = self.field(record, layout::OBJECT_START);
        let slot = self.field(of, layout::IC_SLOT);
        let place = self.value_at(start, slot);
        let value = self.load(place, 0);
        self.gives(value);
        self.nothing(none);
    }

    /// Of [Stub::Write] and [Stub::Define]: the context, the value written to, the site, and the value. It gives 1
    /// when it wrote, and 0.
    fn stub_write(&mut self, args: &[Value], defines: bool) {
        let &[_, target, site, value] = args else { return };
        let none = self.b.create_block();
        let site_ic = self.b.ins().iadd_imm_s(site, layout::SITE_IC as i64);
        let found = self.b.create_block();
        let ic = self.b.append_block_param(found, I64);
        let record = self.record_of(target, true, none);
        let shape = self.field(record, layout::OBJECT_SHAPE);
        let known = self.field(site_ic, layout::IC_SHAPE);
        let same = self.b.ins().icmp(IntCC::Equal, shape, known);
        let more = self.b.create_block();
        self.b.ins().brif(same, found, &[BlockArg::Value(site_ic)], more, &[]);
        self.b.switch_to_block(more);
        if defines {
            self.b.ins().jump(none, &[]);
        } else {
            let shared = self.shared(offset_of!(Context, written), shape, site, none);
            self.b.ins().jump(found, &[BlockArg::Value(shared)]);
        }

        self.b.switch_to_block(found);
        let slot = self.field(ic, layout::IC_SLOT);
        let capacity = self.field(record, layout::OBJECT_CAPACITY);
        let room = self.b.ins().icmp(IntCC::UnsignedLessThan, slot, capacity);
        self.go_on_if(room, none);
        let next = self.field(ic, layout::IC_NEXT);
        let stays = self.b.ins().icmp(IntCC::Equal, next, shape);
        let (adds, write) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(stays, write, &[], adds, &[]);
        // Adding it: no setter may take it, and no cache assume the object lacks it.
        self.b.switch_to_block(adds);
        let watched = self.b.ins().uload8(I64, MemFlagsData::trusted(), record, layout::OBJECT_WATCHED as i32);
        let unwatched = self.b.ins().icmp_imm_u(IntCC::Equal, watched, 0);
        self.go_on_if(unwatched, none);
        self.holds(ic, none);
        self.b.ins().jump(write, &[]);
        self.b.switch_to_block(write);
        let start = self.field(record, layout::OBJECT_START);
        let place = self.value_at(start, slot);
        self.store(value, place, 0);
        self.store_low(next, record, layout::OBJECT_SHAPE);
        let done = self.bits(1);
        self.gives(done);
        // What else there is only the runtime can tell.
        self.b.switch_to_block(none);
        let wrote = self.ask(if defines { Stub::DefineProperty } else { Stub::SetProperty }, target, site, value);
        self.gives(wrote);
    }


    /// The kinds of typed array whose elements are numbers that a stub reads and writes.
    const NUMBERS: [ElementKind; 9] = [
        ElementKind::Int8,
        ElementKind::Uint8,
        ElementKind::Uint8Clamped,
        ElementKind::Int16,
        ElementKind::Uint16,
        ElementKind::Int32,
        ElementKind::Uint32,
        ElementKind::Float32,
        ElementKind::Float64,
    ];

    /// Where the typed array `target` has its elements, its kind, and `key`, when that is an
    /// index: goes on at `other` for all else.
    fn typed_at(&mut self, target: Value, key: Value, other: Block) -> (Value, Value, Value, Value) {
        let entry = self.view_of(target, other);
        let index = self.whole(Side::Boxed(key), other);
        let index = self.b.ins().uextend(I64, index);
        let kind = self.field(entry, layout::VIEW_KIND);
        let kind = self.b.ins().ireduce(I32, kind);
        let len = self.field(entry, layout::VIEW_LEN);
        let base = self.load(entry, layout::VIEW_BASE);
        (base, index, len, kind)
    }

    /// Goes to a block for each of [Self::NUMBERS] by `kind`, and for others to `other`.
    fn by_kind(&mut self, kind: Value, other: Block) -> [(ElementKind, Block); 9] {
        let blocks = Self::NUMBERS.map(|of| (of, self.b.create_block()));
        let mut switch = Switch::new();
        for (of, block) in blocks {
            switch.set_entry(of as u128, block);
        }
        switch.emit(&mut self.b, kind, other);
        blocks
    }

    /// Of [Stub::TypedRead]: the context, the value, and the key.
    fn stub_typed_read(&mut self, args: &[Value]) {
        let &[_, target, key, _] = args else { return };
        let other = self.b.create_block();
        let (base, index, len, kind) = self.typed_at(target, key, other);
        let has = self.b.ins().icmp(IntCC::UnsignedLessThan, index, len);
        self.go_on_if(has, other);
        for (kind, block) in self.by_kind(kind, other) {
            self.b.switch_to_block(block);
            let place = self.item(base, index, kind.size());
            let element = self.load_element(kind, place);
            let element = self.boxed(element);
            self.gives(element);
        }
        // One unit of a string, where that is a byte's.
        self.b.switch_to_block(other);
        let asks = self.b.create_block();
        let index = self.whole(Side::Boxed(key), asks);
        let index = self.b.ins().uextend(I64, index);
        let text = self.one_unit_string(target, index, asks);
        self.gives(text);
        self.b.switch_to_block(asks);
        let element = self.ask(Stub::Element, target, key, key);
        self.gives(element);
    }

    /// Of [Stub::Unit]: the context, the value, the index, and 1 for `codePointAt`.
    fn stub_unit(&mut self, args: &[Value]) {
        let &[_, text, at, point] = args else { return };
        let other = self.b.create_block();
        self.b.set_cold_block(other);
        self.unit_method_is_plain(point, other);
        let index = self.whole(Side::Boxed(at), other);
        let index = self.b.ins().uextend(I64, index);
        let unit = self.unit_of_string(text, index, other);
        self.gives_unit(unit, point, other);
        self.b.switch_to_block(other);
        let unit = self.ask(Stub::UnitAt, text, at, point);
        self.gives(unit);
    }

    /// Answers with the number `unit`, but for the first half of a pair with `point`, which is
    /// read with the second.
    fn gives_unit(&mut self, unit: Value, point: Value, other: Block) {
        let half = self.b.ins().band_imm_u(unit, 0xfc00);
        let first = self.b.ins().icmp_imm_u(IntCC::Equal, half, 0xd800);
        let wanted = self.b.ins().icmp_imm_u(IntCC::NotEqual, point, 0);
        let pair = self.b.ins().band(first, wanted);
        let whole = self.b.ins().icmp_imm_u(IntCC::Equal, pair, 0);
        self.go_on_if(whole, other);
        let top = self.bits(bits::INT_TOP << bits::INT_SHIFT);
        let number = self.b.ins().bor(unit, top);
        self.gives(number);
    }

    /// Of [Stub::TypedWrite]: the context, the value written to, the key, and the value.
    fn stub_typed_write(&mut self, args: &[Value]) {
        let &[_, target, key, value] = args else { return };
        let other = self.b.create_block();
        let done = self.b.create_block();
        let (base, index, len, kind) = self.typed_at(target, key, other);
        for (kind, block) in self.by_kind(kind, other) {
            self.b.switch_to_block(block);
            let element = self.element_of(kind, Side::Boxed(value), other);
            // Past the end nothing is written.
            let there = self.b.create_block();
            let has = self.b.ins().icmp(IntCC::UnsignedLessThan, index, len);
            self.b.ins().brif(has, there, &[], done, &[]);
            self.b.switch_to_block(there);
            let place = self.item(base, index, kind.size());
            self.store_element(kind, element, place);
            self.b.ins().jump(done, &[]);
        }
        self.b.switch_to_block(done);
        let wrote = self.bits(1);
        self.gives(wrote);
        self.b.switch_to_block(other);
        let wrote = self.ask(Stub::SetElement, target, key, value);
        self.gives(wrote);
    }

    /// [left::HOLE](bits::HOLE) when the runtime cannot tell without running JavaScript.
    fn stub_alike(&mut self, args: &[Value]) {
        let &[_, a, c, orders] = args else { return };
        let [yes, no, ask, equal, differ, number] = [(); 6].map(|()| self.b.create_block());
        let bits_equal = self.b.ins().icmp(IntCC::Equal, a, c);
        self.b.ins().brif(bits_equal, equal, &[], differ, &[]);

        // The same bits are the same value, but for NaN.
        self.b.switch_to_block(equal);
        let float = self.is_float(a);
        self.b.ins().brif(float, number, &[], yes, &[]);
        self.b.switch_to_block(number);
        let x = self.b.ins().bitcast(F64, MemFlagsData::new(), a);
        let holds = self.b.ins().fcmp(FloatCC::Equal, x, x);
        self.b.ins().brif(holds, yes, &[], no, &[]);

        // Two short strings are equal exactly when their bits are.
        self.b.switch_to_block(differ);
        for value in [a, c] {
            let tag = self.b.ins().ushr_imm_u(value, bits::STR_SHIFT);
            let string = self.b.ins().icmp_imm_u(IntCC::Equal, tag, bits::STR_TOP as i64);
            self.go_on_if(string, ask);
        }
        let both = self.b.ins().band(a, c);
        let short = self.b.ins().band_imm_u(both, bits::SHORT_BIT as i64);
        let short = self.b.ins().icmp_imm_u(IntCC::NotEqual, short, 0);
        self.b.ins().brif(short, no, &[], ask, &[]);

        self.b.switch_to_block(ask);
        let holds = self.ask_at(offset_of!(Context, helpers), offset_of!(Helpers, alike), a, c, orders);
        self.gives(holds);
        for (block, holds) in [(yes, 1), (no, 0)] {
            self.b.switch_to_block(block);
            let holds = self.b.ins().iconst(I64, holds);
            self.gives(holds);
        }
    }

    fn stub_truthy(&mut self, args: &[Value]) {
        let value = args[1];
        let [yes, ask, float, other, int, whole, text, constant, heap, rest] = [(); 10].map(|()| self.b.create_block());
        let is_float = self.is_float(value);
        self.b.ins().brif(is_float, float, &[], other, &[]);
        self.b.switch_to_block(float);
        let number = self.b.ins().bitcast(F64, MemFlagsData::new(), value);
        let zero = self.b.ins().f64const(0.0);
        // Neither 0 nor NaN.
        let holds = self.b.ins().fcmp(FloatCC::OrderedNotEqual, number, zero);
        let holds = self.b.ins().uextend(I64, holds);
        self.gives(holds);

        self.b.switch_to_block(other);
        let is_int = self.is_int(value);
        self.b.ins().brif(is_int, int, &[], whole, &[]);
        self.b.switch_to_block(int);
        let low = self.b.ins().ireduce(I32, value);
        let holds = self.b.ins().icmp_imm_u(IntCC::NotEqual, low, 0);
        let holds = self.b.ins().uextend(I64, holds);
        self.gives(holds);

        self.b.switch_to_block(whole);
        let tag = self.b.ins().ushr_imm_u(value, bits::STR_SHIFT);
        let is_heap = self.b.ins().icmp_imm_u(IntCC::Equal, tag, bits::HEAP_STR_TOP as i64);
        self.b.ins().brif(is_heap, heap, &[], text, &[]);
        self.b.switch_to_block(heap);
        let units = self.b.ins().band_imm_u(value, bits::HEAP_LEN as i64);
        let holds = self.b.ins().icmp_imm_u(IntCC::NotEqual, units, 0);
        let holds = self.b.ins().uextend(I64, holds);
        self.gives(holds);

        self.b.switch_to_block(text);
        let is_text = self.b.ins().icmp_imm_u(IntCC::Equal, tag, bits::STR_TOP as i64);
        self.b.ins().brif(is_text, constant, &[], rest, &[]);
        self.b.switch_to_block(constant);
        let empty = self.b.ins().icmp_imm_u(IntCC::NotEqual, value, bits::EMPTY_STRING as i64);
        let holds = self.b.ins().uextend(I64, empty);
        self.gives(holds);

        self.b.switch_to_block(rest);
        let function = self.b.ins().iadd_imm_s(tag, -(bits::FN_TOP as i64));
        let function = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThanOrEqual, function, (bits::CLOSURE_TOP - bits::FN_TOP) as i64);
        self.b.ins().brif(function, yes, &[], ask, &[]);
        self.b.switch_to_block(yes);
        let holds = self.b.ins().iconst(I64, 1);
        self.gives(holds);
        self.b.switch_to_block(ask);
        let holds = self.ask_at(offset_of!(Context, helpers), offset_of!(Helpers, truthy), value, value, value);
        self.gives(holds);
    }

    fn stub_same(&mut self, args: &[Value]) {
        let &[_, a, c, _] = args else { return };
        let [yes, no, ask, equal, differ, numbers, others, strings] = [(); 8].map(|()| self.b.create_block());
        let bits_equal = self.b.ins().icmp(IntCC::Equal, a, c);
        self.b.ins().brif(bits_equal, equal, &[], differ, &[]);

        // The same bits are the same value, but for NaN.
        self.b.switch_to_block(equal);
        let float = self.is_float(a);
        let number = self.b.create_block();
        self.b.ins().brif(float, number, &[], yes, &[]);
        self.b.switch_to_block(number);
        let x = self.b.ins().bitcast(F64, MemFlagsData::new(), a);
        let holds = self.b.ins().fcmp(FloatCC::Equal, x, x);
        self.b.ins().brif(holds, yes, &[], no, &[]);

        // Numbers have two forms and two zeros; strings are many; all else is what its bits are.
        self.b.switch_to_block(differ);
        let float = self.is_float(a);
        let int = self.is_int(a);
        let is_number = self.b.ins().bor(float, int);
        self.b.ins().brif(is_number, numbers, &[], others, &[]);
        self.b.switch_to_block(numbers);
        let (x, y) = (self.float(Side::Boxed(a), no), self.float(Side::Boxed(c), no));
        let holds = self.b.ins().fcmp(FloatCC::Equal, x, y);
        self.b.ins().brif(holds, yes, &[], no, &[]);

        self.b.switch_to_block(others);
        let (first, heap_a) = self.string_tag(a);
        self.go_on_if(first, no);
        let (second, heap_c) = self.string_tag(c);
        self.b.ins().brif(second, strings, &[], no, &[]);
        self.b.switch_to_block(strings);
        let (len_a, len_c) = (self.string_len(a, heap_a), self.string_len(c, heap_c));
        let same_len = self.b.ins().icmp(IntCC::Equal, len_a, len_c);
        self.go_on_if(same_len, no);
        // Two short ones are equal exactly when their bits are.
        let both = self.b.ins().band(a, c);
        let short = self.b.ins().band_imm_u(both, bits::SHORT_BIT as i64);
        let short = self.b.ins().icmp_imm_u(IntCC::NotEqual, short, 0);
        let heap = self.b.ins().bor(heap_a, heap_c);
        let heap = self.b.ins().uextend(I64, heap);
        let not_heap = self.b.ins().icmp_imm_u(IntCC::Equal, heap, 0);
        let short = self.b.ins().band(short, not_heap);
        self.b.ins().brif(short, no, &[], ask, &[]);

        self.b.switch_to_block(ask);
        let holds = self.ask_at(offset_of!(Context, helpers), offset_of!(Helpers, same), a, c, c);
        self.gives(holds);
        for (block, holds) in [(yes, 1), (no, 0)] {
            self.b.switch_to_block(block);
            let holds = self.bits(holds);
            self.gives(holds);
        }
    }

    /// Whether `value` is a string, and whether one of the heap's.
    pub(crate) fn string_tag(&mut self, value: Value) -> (Value, Value) {
        let tag = self.b.ins().ushr_imm_u(value, bits::STR_SHIFT);
        let constant = self.b.ins().icmp_imm_u(IntCC::Equal, tag, bits::STR_TOP as i64);
        let heap = self.b.ins().icmp_imm_u(IntCC::Equal, tag, bits::HEAP_STR_TOP as i64);
        (self.b.ins().bor(constant, heap), heap)
    }

    /// The length of the string `value`, which is one of the heap's when `heap`; the longest
    /// are all [bits::LONG_STR].
    pub(crate) fn string_len(&mut self, value: Value, heap: Value) -> Value {
        let [of_heap, other, short, constant, done] = [(); 5].map(|()| self.b.create_block());
        let len = self.b.append_block_param(done, I64);
        self.b.ins().brif(heap, of_heap, &[], other, &[]);
        self.b.switch_to_block(of_heap);
        let units = self.b.ins().band_imm_u(value, bits::HEAP_LEN as i64);
        self.b.ins().jump(done, &[BlockArg::Value(units)]);
        self.b.switch_to_block(other);
        let holds = self.b.ins().band_imm_u(value, bits::SHORT_BIT as i64);
        self.b.ins().brif(holds, short, &[], constant, &[]);
        self.b.switch_to_block(short);
        let units = self.b.ins().ushr_imm_u(value, bits::SHORT_LEN);
        let units = self.b.ins().band_imm_u(units, 0x7f);
        self.b.ins().jump(done, &[BlockArg::Value(units)]);
        self.b.switch_to_block(constant);
        // A constant's length is not in its bits.
        let strs = self.field_of_context(offset_of!(Context, strs));
        let id = self.b.ins().band_imm_u(value, 0xffff_ffff);
        let str = self.item(strs, id, layout::STR);
        let units = self.field(str, layout::STR_LEN);
        let most = self.bits(bits::LONG_STR);
        let units = self.b.ins().umin(units, most);
        self.b.ins().jump(done, &[BlockArg::Value(units)]);
        self.b.switch_to_block(done);
        len
    }
}
