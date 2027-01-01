//! What all functions' code shares: the ways of a step that are not the usual one. Code asks a stub
//! something, by the platform's calling convention; most are the runtime's.

use crate::functions::Whole;
use crate::kinds::Kinds;
use crate::lower::{Lower, Side, conditions};
use crate::webs::Webs;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::types::I64;
use cranelift_codegen::ir::{AbiParam, Block, BlockArg, Function, InstBuilder, MemFlagsData, Signature, Value};
use cranelift_codegen::isa::{CallConv, TargetIsa};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use std::collections::HashMap;
use std::mem::offset_of;
use vela_vm::tier::layout_of_calls as calls;
use vela_vm::tier::orders::{EQUAL, GREATER, LESS};
use vela_vm::tier::{Arith, Context, Frame, Helpers, Region, Way, bits, helpers, layout};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Stub {
    // Those written here, each at its place in [Context::stubs]:
    /// [vela_vm::tier::Shim].
    Shim,
    /// The property of an object's prototype that a site's cache finds.
    Inherited,
    /// Arithmetic, and the order, of numbers.
    Arith,
    Order,
    /// ToInt32 of a number.
    Low,
    /// Everything of a call but going there (see [enters]).
    Enter,
    /// The same of a function that was not called lately, or is one of the runtime's.
    EnterOther,
    // The runtime's, as [Helpers] says:
    LookUp,
    CallOther,
    Getter,
    ConstructSuper,
    UnitAt,
    Length,
    Same,
    Alike,
    Free,
    Truthy,
    Is,
    Property,
    Method,
    SetProperty,
    Make,
    Add,
    Rest,
    Element,
    SetElement,
    Construct,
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
}

/// Those that are written here, in order.
pub(crate) const WRITTEN: [Stub; 7] = [Stub::Shim, Stub::Inherited, Stub::Arith, Stub::Order, Stub::Low, Stub::Enter, Stub::EnterOther];

impl Stub {
    /// Where [Helpers] has it, when it is one of the runtime's.
    pub(crate) fn of_runtime(self) -> Option<usize> {
        Some(match self {
            Self::Shim | Self::Inherited | Self::Arith | Self::Order | Self::Low | Self::Enter | Self::EnterOther => return None,
            Self::LookUp => offset_of!(Helpers, look_up),
            Self::CallOther => offset_of!(Helpers, call_other),
            Self::Getter => offset_of!(Helpers, getter),
            Self::ConstructSuper => offset_of!(Helpers, construct_super),
            Self::UnitAt => offset_of!(Helpers, unit_at),
            Self::Length => offset_of!(Helpers, length),
            Self::Same => offset_of!(Helpers, same),
            Self::Alike => offset_of!(Helpers, alike),
            Self::Free => offset_of!(Helpers, free),
            Self::Truthy => offset_of!(Helpers, truthy),
            Self::Is => offset_of!(Helpers, is),
            Self::Property => offset_of!(Helpers, property),
            Self::Method => offset_of!(Helpers, method),
            Self::SetProperty => offset_of!(Helpers, set_property),
            Self::Make => offset_of!(Helpers, make),
            Self::Add => offset_of!(Helpers, add),
            Self::Rest => offset_of!(Helpers, rest),
            Self::Element => offset_of!(Helpers, element),
            Self::SetElement => offset_of!(Helpers, set_element),
            Self::Construct => offset_of!(Helpers, construct),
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
        Stub::Inherited => lower.stub_inherited(&args),
        Stub::Arith => lower.stub_arith(&args),
        Stub::Order => lower.stub_order(&args),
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
        self.go_on_if(steps, leave);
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
        let frames = self.field_of_context(offset_of!(Context, frames));
        let record = self.item(frames, depth, calls::FRAME);
        let identity = self.load(target, calls::TARGET_IDENTITY);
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
        let dst = self.b.ins().band_imm_u(call, 0xffff);
        self.store_low(dst, record, calls::FRAME_DST);
        let depth = self.b.ins().iadd_imm_s(depth, 1);
        self.store(depth, given, offset_of!(Context, depth));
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

    fn goes_to(&mut self, stub: Stub, args: &[Value]) {
        let code = self.stub_code(stub);
        let signature = self.own().enters;
        self.b.ins().return_call_indirect(signature, code, args);
    }

    fn stub_enter_other(&mut self, args: &[Value]) {
        let &[given, frame, back, callee, this, call] = args else { return };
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
        let [found, again, left, nothing, failed] = [(); 5].map(|()| self.b.create_block());
        for (bits, to) in [(helpers::FOUND, found), (helpers::AGAIN, again), (helpers::LEFT, left), (bits::UNINIT, nothing), (bits::HOLE, failed)] {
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

    fn stub_inherited(&mut self, args: &[Value]) {
        let &[_, target, site, _] = args else { return };
        let none = self.b.create_block();
        let record = self.record_of(target, true, none);
        let shape = self.field(record, layout::OBJECT_SHAPE);
        let known = self.field(site, layout::SITE_SHAPE);
        let same = self.b.ins().icmp(IntCC::Equal, shape, known);
        self.go_on_if(same, none);
        let holder = self.field(site, layout::SITE_HOLDER);
        let chain = self.field(site, layout::SITE_CHAIN);
        let chains = self.field_of_context(offset_of!(Context, chains));
        let chain = self.item(chains, chain, calls::CHAIN);
        let now = self.field(chain, calls::CHAIN_COUNT);
        let then = self.field(site, layout::SITE_COUNT);
        let same = self.b.ins().icmp(IntCC::Equal, now, then);
        self.go_on_if(same, none);
        let (absent, has) = (self.b.create_block(), self.b.create_block());
        let is_absent = self.b.ins().icmp_imm_u(IntCC::Equal, holder, i64::from(layout::ABSENT));
        self.b.ins().brif(is_absent, absent, &[], has, &[]);
        self.b.switch_to_block(absent);
        let undefined = self.bits(bits::UNDEFINED);
        self.gives(undefined);
        self.b.switch_to_block(has);
        let objects = self.field_of_context(offset_of!(Context, objects));
        let holder = self.item(objects, holder, layout::OBJECT);
        let start = self.field(holder, layout::OBJECT_START);
        let slot = self.field(site, layout::SITE_SLOT);
        let place = self.value_at(start, slot);
        let value = self.load(place, 0);
        self.gives(value);
        self.nothing(none);
    }

    /// Goes to a block of its own for each of `all` that `which` is, one after another.
    fn each<T: Copy>(&mut self, which: Value, all: &[(T, i64)], none: Block, mut write: impl FnMut(&mut Self, T)) {
        for &(item, number) in all {
            let (is, next) = (self.b.create_block(), self.b.create_block());
            let holds = self.b.ins().icmp_imm_u(IntCC::Equal, which, number);
            self.b.ins().brif(holds, is, &[], next, &[]);
            self.b.switch_to_block(is);
            write(self, item);
            self.b.switch_to_block(next);
        }
        self.b.ins().jump(none, &[]);
    }

    fn stub_arith(&mut self, args: &[Value]) {
        let &[_, a, c, op] = args else { return };
        let none = self.b.create_block();
        let (x, y) = (self.float(Side::Boxed(a), none), self.float(Side::Boxed(c), none));
        let all = [Arith::Add, Arith::Step, Arith::Sub, Arith::Mul, Arith::Div].map(|op| (op, op as i64));
        self.each(op, &all, none, |lower, op| {
            let number = lower.float_arith(op, Side::Float(x), Side::Float(y), none);
            // Whole numbers are quicker in the other form, for whoever reads it.
            let value = lower.compact(number);
            lower.gives(value);
        });
        self.nothing(none);
    }

    fn stub_order(&mut self, args: &[Value]) {
        let &[_, a, c, orders] = args else { return };
        let none = self.b.create_block();
        let (x, y) = (self.float(Side::Boxed(a), none), self.float(Side::Boxed(c), none));
        let all = [LESS, LESS | EQUAL, GREATER, GREATER | EQUAL, EQUAL, LESS | GREATER].map(|orders| (orders, i64::from(orders)));
        self.each(orders, &all, none, |lower, orders| {
            let holds = lower.b.ins().fcmp(conditions(orders).1, x, y);
            let holds = lower.b.ins().uextend(I64, holds);
            lower.gives(holds);
        });
        self.nothing(none);
    }
}
