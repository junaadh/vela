//! What all functions' code shares: the ways of a step that are not the usual one. Code asks a stub
//! something, by the platform's calling convention; most are the runtime's.

use crate::functions::Whole;
use crate::kinds::Kinds;
use crate::lower::{Lower, Side, conditions};
use crate::webs::Webs;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::types::I64;
use cranelift_codegen::ir::{AbiParam, Block, Function, InstBuilder, Signature, Value};
use cranelift_codegen::isa::{CallConv, TargetIsa};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use std::collections::HashMap;
use std::mem::offset_of;
use vela_vm::tier::layout_of_calls as calls;
use vela_vm::tier::orders::{EQUAL, GREATER, LESS};
use vela_vm::tier::{Arith, Context, Frame, Helpers, Region, bits, layout};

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
    // The runtime's, as [Helpers] says:
    LookUp,
    CallOther,
    Getter,
    ConstructSuper,
    UnitAt,
    Length,
    Same,
    Truthy,
    Is,
    Property,
    Method,
    SetProperty,
    Make,
    Add,
    Element,
    SetElement,
    Construct,
    Constructed,
    SuperProperty,
    PlainArray,
}

/// Those that are written here, in order.
pub(crate) const WRITTEN: [Stub; 5] = [Stub::Shim, Stub::Inherited, Stub::Arith, Stub::Order, Stub::Low];

impl Stub {
    /// Where [Helpers] has it, when it is one of the runtime's.
    pub(crate) fn of_runtime(self) -> Option<usize> {
        Some(match self {
            Self::Shim | Self::Inherited | Self::Arith | Self::Order | Self::Low => return None,
            Self::LookUp => offset_of!(Helpers, look_up),
            Self::CallOther => offset_of!(Helpers, call_other),
            Self::Getter => offset_of!(Helpers, getter),
            Self::ConstructSuper => offset_of!(Helpers, construct_super),
            Self::UnitAt => offset_of!(Helpers, unit_at),
            Self::Length => offset_of!(Helpers, length),
            Self::Same => offset_of!(Helpers, same),
            Self::Truthy => offset_of!(Helpers, truthy),
            Self::Is => offset_of!(Helpers, is),
            Self::Property => offset_of!(Helpers, property),
            Self::Method => offset_of!(Helpers, method),
            Self::SetProperty => offset_of!(Helpers, set_property),
            Self::Make => offset_of!(Helpers, make),
            Self::Add => offset_of!(Helpers, add),
            Self::Element => offset_of!(Helpers, element),
            Self::SetElement => offset_of!(Helpers, set_element),
            Self::Construct => offset_of!(Helpers, construct),
            Self::Constructed => offset_of!(Helpers, constructed),
            Self::SuperProperty => offset_of!(Helpers, super_property),
            Self::PlainArray => offset_of!(Helpers, plain_array),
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
