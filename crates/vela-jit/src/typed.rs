//! Typed arrays, and what else a loop does without leaving: the built-ins of `Math` and the globals
//! they are on. A view says where its elements are ([Context::views]), so reading and writing them
//! is done where it stands, here and in the stubs of whole functions.
//!
//! A loop calls nothing that runs JavaScript or collects. What it found of an array, a callee or a
//! global at a step therefore holds for as long as it runs: each such step keeps the last it saw,
//! and looks further only when that is another.

use crate::lower::{Lower, Side};
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::types::{F32, F64, I32, I64};
use cranelift_codegen::ir::{Block, BlockArg, InstBuilder, MemFlagsData, Value};
use cranelift_frontend::Variable as Var;
use std::mem::offset_of;
use vela_vm::ElementKind;
use vela_vm::tier::{Callee, Context, Helpers, Like, Op, Operand, bits, layout};

/// What a step saw last: the value, where its elements are, and how many.
#[derive(Clone, Copy)]
pub(crate) struct Cached {
    seen: Var,
    base: Var,
    len: Var,
}

/// No value of a program's has these bits: no object has the last number there is.
const NO_OBJECT: u64 = bits::OBJECT_TOP << bits::OBJECT_SHIFT | 0xffff_ffff;

impl Lower<'_> {
    /// Has the variables of the steps that keep what they saw, which is nothing yet.
    pub(crate) fn keep_seen(&mut self) {
        for (at, step) in self.webs.region.steps.iter().enumerate() {
            let none = match step.op {
                Op::Element { .. } | Op::SetElement { .. } | Op::Within { .. } | Op::ArrayLength { .. } if self.kinds.typed(at).is_some() => NO_OBJECT,
                Op::Math { .. } => NO_OBJECT,
                Op::Free { .. } => bits::HOLE,
                _ => continue,
            };
            let cached = Cached { seen: self.b.declare_var(I64), base: self.b.declare_var(I64), len: self.b.declare_var(I64) };
            let none = self.bits(none);
            let zero = self.bits(0);
            self.b.def_var(cached.seen, none);
            self.b.def_var(cached.base, zero);
            self.b.def_var(cached.len, zero);
            self.cached.insert(at, cached);
        }
    }

    /// What the helper at `at` of [Helpers] says of `value`, which it only looks at.
    fn looked(&mut self, at: usize, value: Value) -> Value {
        let table = self.field_of_context(offset_of!(Context, helpers));
        let code = self.b.ins().load(I64, MemFlagsData::trusted().with_readonly(true), table, at as i32);
        let signature = self.looks.expect("a loop's code");
        let call = self.b.ins().call_indirect(signature, code, &[self.given, value, value, value]);
        self.b.inst_results(call)[0]
    }

    /// Goes on with `value` as what the step saw last; when it was another, `look` says first what
    /// there is to keep of it.
    fn last_seen(&mut self, value: Value, look: impl FnOnce(&mut Self, Cached)) -> Cached {
        let cached = self.cached[&self.at];
        let seen = self.b.use_var(cached.seen);
        let same = self.b.ins().icmp(IntCC::Equal, value, seen);
        let (other, on) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(other);
        self.b.ins().brif(same, on, &[], other, &[]);
        self.b.switch_to_block(other);
        look(self, cached);
        self.b.def_var(cached.seen, value);
        self.b.ins().jump(on, &[]);
        self.b.switch_to_block(on);
        cached
    }

    /// The entry in [Context::views] of `value`, when it is a view and nothing else of the host's;
    /// goes on at `other` when it is not.
    pub(crate) fn view_of(&mut self, value: Value, other: Block) -> Value {
        let record = self.record_of(value, true, other);
        let kinds = self.b.ins().uload8(I64, MemFlagsData::trusted(), record, layout::OBJECT_KINDS as i32);
        let host = self.b.ins().icmp_imm_u(IntCC::Equal, kinds, i64::from(layout::HOST_ONLY));
        self.go_on_if(host, other);
        let link = self.field(record, layout::OBJECT_LINK);
        let top = self.b.ins().ushr_imm_u(link, layout::VIEW_SHIFT);
        let is_view = self.b.ins().icmp_imm_u(IntCC::Equal, top, layout::VIEW_TOP as i64);
        self.go_on_if(is_view, other);
        let number = self.b.ins().band_imm_u(link, (1i64 << layout::VIEW_SHIFT) - 1);
        let offset = self.b.ins().imul_imm_u(number, layout::VIEW as i64);
        let views = self.field_of_context(offset_of!(Context, views));
        self.b.ins().iadd(views, offset)
    }

    /// Where the elements of the typed array of `kind` in slot `array` are, and how many; leaves
    /// when it is something else.
    fn viewed(&mut self, array: u16, kind: ElementKind, leave: Block) -> (Value, Value) {
        let value = self.get(array);
        let value = self.boxed(value);
        let cached = self.last_seen(value, |this, cached| {
            let entry = this.view_of(value, leave);
            let found = this.field(entry, layout::VIEW_KIND);
            let right = this.b.ins().icmp_imm_u(IntCC::Equal, found, kind as i64);
            this.go_on_if(right, leave);
            let base = this.load(entry, layout::VIEW_BASE);
            let len = this.field(entry, layout::VIEW_LEN);
            this.b.def_var(cached.base, base);
            this.b.def_var(cached.len, len);
        });
        (self.b.use_var(cached.base), self.b.use_var(cached.len))
    }

    fn element_place(&mut self, kind: ElementKind, base: Value, index: Value) -> Value {
        self.item(base, index, kind.size())
    }

    /// A float that is a number's: the one NaN for any other.
    pub(crate) fn canonical(&mut self, number: Value) -> Value {
        let ordered = self.b.ins().fcmp(FloatCC::Equal, number, number);
        let nan = self.b.ins().f64const(f64::from_bits(bits::NAN));
        self.b.ins().select(ordered, number, nan)
    }

    /// The element of `kind` at `place`. One of 32 bits without a sign is a float, as it may be
    /// more than an `i32` has.
    pub(crate) fn load_element(&mut self, kind: ElementKind, place: Value) -> Side {
        let flags = MemFlagsData::trusted();
        match kind {
            ElementKind::Int8 => Side::Int(self.b.ins().sload8(I32, flags, place, 0)),
            ElementKind::Uint8 | ElementKind::Uint8Clamped => Side::Int(self.b.ins().uload8(I32, flags, place, 0)),
            ElementKind::Int16 => Side::Int(self.b.ins().sload16(I32, flags, place, 0)),
            ElementKind::Uint16 => Side::Int(self.b.ins().uload16(I32, flags, place, 0)),
            ElementKind::Int32 => Side::Int(self.b.ins().load(I32, flags, place, 0)),
            ElementKind::Uint32 => {
                let number = self.b.ins().load(I32, flags, place, 0);
                Side::Float(self.b.ins().fcvt_from_uint(F64, number))
            }
            ElementKind::Float32 => {
                let number = self.b.ins().load(F32, flags, place, 0);
                let number = self.b.ins().fpromote(F64, number);
                Side::Float(self.canonical(number))
            }
            ElementKind::Float64 => {
                let number = self.b.ins().load(F64, flags, place, 0);
                Side::Float(self.canonical(number))
            }
            ElementKind::Float16 | ElementKind::BigInt64 | ElementKind::BigUint64 => unreachable!("the runtime's"),
        }
    }

    /// ToInt32 of the operand, which is 0 for NaN; goes on at `other` for what is no number or
    /// boolean, and for one too large to be just cut.
    pub(crate) fn int32_of(&mut self, side: Side, other: Block) -> Value {
        match side {
            Side::Int(int) => int,
            Side::Wide(whole) => self.b.ins().ireduce(I32, whole),
            Side::Bool(holds) => self.b.ins().uextend(I32, holds),
            side => self.number(side, I32, other, |_, low| low, |this, number| {
                let size = this.b.ins().fabs(number);
                let most = this.b.ins().f64const(9_223_372_036_854_775_808.0);
                let cut = this.b.ins().fcmp(FloatCC::UnorderedOrLessThan, size, most);
                this.go_on_if(cut, other);
                let whole = this.b.ins().fcvt_to_sint_sat(I64, number);
                this.b.ins().ireduce(I32, whole)
            }),
        }
    }

    fn float_of(&mut self, side: Side, other: Block) -> Value {
        match side {
            Side::Bool(holds) => {
                let int = self.b.ins().uextend(I32, holds);
                self.b.ins().fcvt_from_uint(F64, int)
            }
            side => self.float(side, other),
        }
    }

    /// What an element of `kind` is given for `side`; goes on at `other` when that takes more than
    /// these steps.
    pub(crate) fn element_of(&mut self, kind: ElementKind, side: Side, other: Block) -> Value {
        match kind {
            ElementKind::Float64 => {
                let number = self.float_of(side, other);
                self.canonical(number)
            }
            ElementKind::Float32 => {
                let number = self.float_of(side, other);
                let number = self.canonical(number);
                self.b.ins().fdemote(F32, number)
            }
            // The nearest of 0 to 255, the even one of two as near; 0 for NaN.
            ElementKind::Uint8Clamped => {
                let int = match side {
                    Side::Int(int) => int,
                    side => {
                        let number = self.float_of(side, other);
                        if !self.rounds {
                            self.b.ins().jump(other, &[]);
                            let never = self.b.create_block();
                            self.b.switch_to_block(never);
                        }
                        let near = if self.rounds { self.b.ins().nearest(number) } else { number };
                        self.b.ins().fcvt_to_sint_sat(I32, near)
                    }
                };
                let zero = self.b.ins().iconst(I32, 0);
                let most = self.b.ins().iconst(I32, 255);
                let int = self.b.ins().smax(int, zero);
                self.b.ins().smin(int, most)
            }
            _ => self.int32_of(side, other),
        }
    }

    pub(crate) fn store_element(&mut self, kind: ElementKind, value: Value, place: Value) {
        let flags = MemFlagsData::trusted();
        match kind.size() {
            1 => self.b.ins().istore8(flags, value, place, 0),
            2 => self.b.ins().istore16(flags, value, place, 0),
            _ => self.b.ins().store(flags, value, place, 0),
        };
    }

    pub(crate) fn typed_element(&mut self, dst: u16, array: u16, key: u16, kind: ElementKind, leave: Block) {
        let (base, len) = self.viewed(array, kind, leave);
        let index = self.index(key, leave);
        let has = self.b.ins().icmp(IntCC::UnsignedLessThan, index, len);
        if self.kinds.get(dst) != vela_vm::tier::Kind::Other {
            self.go_on_if(has, leave);
            let place = self.element_place(kind, base, index);
            let element = self.load_element(kind, place);
            return self.set(dst, element);
        }
        // Past the end it is `undefined`, which this slot can be.
        let done = self.b.create_block();
        let result = self.b.append_block_param(done, I64);
        let (there, past) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(has, there, &[], past, &[]);
        self.b.switch_to_block(past);
        let undefined = self.bits(bits::UNDEFINED);
        self.b.ins().jump(done, &[BlockArg::Value(undefined)]);
        self.b.switch_to_block(there);
        let place = self.element_place(kind, base, index);
        let element = self.load_element(kind, place);
        let element = self.boxed(element);
        self.b.ins().jump(done, &[BlockArg::Value(element)]);
        self.b.switch_to_block(done);
        self.set(dst, Side::Boxed(result));
    }

    pub(crate) fn typed_set_element(&mut self, array: u16, key: u16, src: u16, kind: ElementKind, leave: Block) {
        let (base, len) = self.viewed(array, kind, leave);
        let index = self.index(key, leave);
        let value = self.get(src);
        let value = self.element_of(kind, value, leave);
        // Past the end nothing is written.
        let (there, done) = (self.b.create_block(), self.b.create_block());
        let has = self.b.ins().icmp(IntCC::UnsignedLessThan, index, len);
        self.b.ins().brif(has, there, &[], done, &[]);
        self.b.switch_to_block(there);
        let place = self.element_place(kind, base, index);
        self.store_element(kind, value, place);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);
    }

    /// [Op::Within] of a typed array. One with no elements may be detached, which the interpreter
    /// throws for.
    pub(crate) fn typed_within(&mut self, array: u16, key: u16, end: Block, kind: ElementKind, leave: Block) {
        let (_, len) = self.viewed(array, kind, leave);
        let index = self.index(key, leave);
        let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, len, 0);
        self.go_on_if(some, leave);
        let past = self.b.create_block();
        let has = self.b.ins().icmp(IntCC::UnsignedLessThan, index, len);
        self.go_on_if(has, past);
        let on = self.b.current_block().expect("code is being written");
        self.b.switch_to_block(past);
        let place = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThanOrEqual, index, i64::from(i32::MAX));
        self.b.ins().brif(place, end, &[], leave, &[]);
        self.b.switch_to_block(on);
    }

    /// The length of a typed array, which is a getter's to say: that it is the built-in's, the
    /// runtime looks. As [Self::typed_within], it leaves one with no elements to the interpreter.
    pub(crate) fn typed_array_length(&mut self, dst: u16, array: u16, leave: Block) {
        let value = self.get(array);
        let value = self.boxed(value);
        let cached = self.last_seen(value, |this, cached| {
            let len = this.looked(offset_of!(Helpers, typed_length), value);
            let none = this.is(len, bits::HOLE);
            let next = this.b.create_block();
            this.b.ins().brif(none, leave, &[], next, &[]);
            this.b.switch_to_block(next);
            this.b.def_var(cached.len, len);
        });
        let len = self.b.use_var(cached.len);
        let less = self.b.ins().iadd_imm_s(len, -1);
        let usual = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThan, less, i64::from(i32::MAX));
        self.go_on_if(usual, leave);
        let len = self.b.ins().ireduce(I32, len);
        self.set(dst, Side::Int(len));
    }

    /// A global of the language, as the step found it the first time this run.
    pub(crate) fn global(&mut self, dst: u16, site: u32, leave: Block) {
        let cached = self.cached[&self.at];
        let (missing, on) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(missing);
        let seen = self.b.use_var(cached.seen);
        let none = self.is(seen, bits::HOLE);
        self.b.ins().brif(none, missing, &[], on, &[]);
        self.b.switch_to_block(missing);
        let site = self.site(site);
        let found = self.looked(offset_of!(Helpers, global), site);
        let none = self.is(found, bits::HOLE);
        let next = self.b.create_block();
        self.b.ins().brif(none, leave, &[], next, &[]);
        self.b.switch_to_block(next);
        self.b.def_var(cached.seen, found);
        self.b.ins().jump(on, &[]);
        self.b.switch_to_block(on);
        let value = self.b.use_var(cached.seen);
        self.set(dst, Side::Boxed(value));
    }

    /// A property was written, which may be a global's.
    pub(crate) fn forget_globals(&mut self) {
        let globals: Vec<Var> = self.cached.iter().filter(|&(&at, _)| matches!(self.webs.region.steps[at].op, Op::Free { .. })).map(|(_, cached)| cached.seen).collect();
        for seen in globals {
            let none = self.bits(bits::HOLE);
            self.b.def_var(seen, none);
        }
    }

    /// [Op::Math].
    pub(crate) fn math(&mut self, like: Like, dst: u16, callee: Callee, [a, b]: [u16; 2], leave: Block) {
        let callee = match callee {
            Callee::Method { object, site, .. } => {
                let place = self.property(object, site, false, leave);
                self.load(place, 0)
            }
            Callee::Slot(slot) => {
                let value = self.get(slot);
                self.boxed(value)
            }
            _ => unreachable!("a loop's is one of these"),
        };
        self.last_seen(callee, |this, _| {
            let found = this.looked(offset_of!(Helpers, like_of), callee);
            let right = this.b.ins().icmp_imm_u(IntCC::Equal, found, like as i64);
            this.go_on_if(right, leave);
        });
        // A call spends a step, as any does.
        let left = self.b.use_var(self.steps);
        self.go_on_if(left, leave);
        let first = self.numeric(Operand::Slot(a));
        let second = self.numeric(Operand::Slot(b));
        let result = self.built_in_of(like, first, second, leave);
        let left = self.b.use_var(self.steps);
        let left = self.b.ins().iadd_imm_s(left, -1);
        self.b.def_var(self.steps, left);
        self.set(dst, result);
    }

    /// What built-in `like` of `Math` gives; `second` only for one that takes two. Goes on at
    /// `other` for arguments it takes more for.
    pub(crate) fn built_in_of(&mut self, like: Like, first: Side, second: Side, other: Block) -> Side {
        if matches!(like, Like::Floor | Like::Ceil | Like::Trunc) && !self.rounds {
            self.b.ins().jump(other, &[]);
            let never = self.b.create_block();
            self.b.switch_to_block(never);
            return first;
        }
        match (like, first, second) {
            (Like::Floor | Like::Ceil | Like::Trunc, Side::Int(int), _) => Side::Int(int),
            (Like::Min, Side::Int(x), Side::Int(y)) => Side::Int(self.b.ins().smin(x, y)),
            (Like::Max, Side::Int(x), Side::Int(y)) => Side::Int(self.b.ins().smax(x, y)),
            (Like::Imul, ..) => {
                let (x, y) = (self.int32_of(first, other), self.int32_of(second, other));
                Side::Int(self.b.ins().imul(x, y))
            }
            (Like::Clz32, ..) => {
                let x = self.int32_of(first, other);
                Side::Int(self.b.ins().clz(x))
            }
            _ => {
                let x = self.real(first, other);
                let number = match like {
                    Like::Sqrt => self.b.ins().sqrt(x),
                    Like::Abs => self.b.ins().fabs(x),
                    Like::Floor => self.b.ins().floor(x),
                    Like::Ceil => self.b.ins().ceil(x),
                    Like::Trunc => self.b.ins().trunc(x),
                    Like::Fround => {
                        let short = self.b.ins().fdemote(F32, x);
                        self.b.ins().fpromote(F64, short)
                    }
                    // As `Math`'s: NaN with one, and `-0` is less than `0`.
                    Like::Min | Like::Max => {
                        let y = self.real(second, other);
                        if like == Like::Min { self.b.ins().fmin(x, y) } else { self.b.ins().fmax(x, y) }
                    }
                    Like::Imul | Like::Clz32 | Like::Push => unreachable!("done above, and by its own"),
                };
                Side::Float(self.canonical(number))
            }
        }
    }
}
