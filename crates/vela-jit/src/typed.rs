//! Typed arrays, and what else a loop does without leaving: the built-ins of `Math` and the globals
//! they are on. A view says where its elements are ([Context::views]), so reading and writing them
//! is done where it stands, here and in the stubs of whole functions.
//!
//! A loop calls nothing that runs JavaScript or collects. What it found of an array, a callee or a
//! global at a step therefore holds for as long as it runs: each such step keeps the last it saw,
//! and looks further only when that is another.

use crate::lower::{Lower, Side};
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::types::{F32, F64, I8, I16, I32, I64};
use cranelift_codegen::ir::{AbiParam, Block, BlockArg, InstBuilder, MemFlagsData, Signature, Value};
use cranelift_frontend::Variable as Var;
use std::mem::offset_of;
use vela_vm::ElementKind;
use vela_vm::tier::layout::text_at;
use vela_vm::tier::{Callee, Context, Helpers, Like, Op, Operand, bits, layout, orders};

/// What a step saw last: the value, where its elements are, and how many.
#[derive(Clone, Copy)]
pub(crate) struct Cached {
    seen: Var,
    base: Var,
    len: Var,
}

/// No value of a program's has these bits: no object has the last number there is.
pub(crate) const NO_OBJECT: u64 = bits::OBJECT_TOP << bits::OBJECT_SHIFT | 0xffff_ffff;

impl Lower<'_> {
    /// Has the variables of the steps that keep what they saw, which is nothing yet.
    /// Variables for what a step saw last, which is nothing yet.
    pub(crate) fn new_cached(&mut self, none: u64) -> Cached {
        let cached = Cached { seen: self.b.declare_var(I64), base: self.b.declare_var(I64), len: self.b.declare_var(I64) };
        let zero = self.bits(0);
        self.b.def_var(cached.base, zero);
        self.b.def_var(cached.len, zero);
        self.forget(cached, none);
        cached
    }

    pub(crate) fn forget(&mut self, cached: Cached, none: u64) {
        let none = self.bits(none);
        self.b.def_var(cached.seen, none);
    }

    pub(crate) fn keep_seen(&mut self) {
        for (at, step) in self.webs.region.steps.iter().enumerate() {
            let none = match step.op {
                Op::Element { .. } | Op::SetElement { .. } | Op::Within { .. } | Op::ArrayLength { .. } if self.kinds.typed(at).is_some() => NO_OBJECT,
                Op::Math { .. } | Op::Property { .. } => NO_OBJECT,
                Op::Free { .. } => bits::HOLE,
                _ => continue,
            };
            let cached = self.new_cached(none);
            self.cached.insert(at, cached);
        }
    }

    /// What the helper at `at` of [Helpers] says of `value`, which it only looks at.
    fn looked(&mut self, at: usize, value: Value) -> Value {
        self.looked_with(at, value, value)
    }

    /// The same of `value` and `other`.
    fn looked_with(&mut self, at: usize, value: Value, other: Value) -> Value {
        let table = self.field_of_context(offset_of!(Context, helpers));
        let code = self.b.ins().load(I64, MemFlagsData::trusted().with_readonly(true), table, at as i32);
        let signature = self.looks.expect("a loop's code");
        let call = self.b.ins().call_indirect(signature, code, &[self.given, value, other, other]);
        self.b.inst_results(call)[0]
    }

    /// A property that a loop reads: the object's own where the cache of `site` finds it, and
    /// one it inherits, as a method mostly is, as the runtime finds it.
    pub(crate) fn loop_property(&mut self, dst: u16, object: u16, site: u32, leave: Block) {
        let value = self.get(object);
        let value = self.boxed(value);
        let (asks, done) = (self.b.create_block(), self.b.create_block());
        let found = self.b.append_block_param(done, I64);
        let record = self.record_of(value, true, leave);
        let site = self.site(site);
        let shape = self.field(record, layout::OBJECT_SHAPE);
        let known = self.field(site, layout::SITE_SHAPE);
        let same = self.b.ins().icmp(IntCC::Equal, shape, known);
        self.go_on_if(same, asks);
        let holder = self.field(site, layout::SITE_HOLDER);
        let own = self.b.ins().icmp_imm_u(IntCC::Equal, holder, i64::from(layout::OWN));
        self.go_on_if(own, asks);
        let at = self.field(site, layout::SITE_SLOT);
        let start = self.field(record, layout::OBJECT_START);
        let place = self.value_at(start, at);
        let property = self.load(place, 0);
        self.b.ins().jump(done, &[BlockArg::Value(property)]);
        self.b.switch_to_block(asks);
        // Asked once for each receiver: the loop forgets it when it writes a property.
        let cached = self.last_seen(value, |this, cached| {
            let property = this.looked_with(offset_of!(Helpers, property), value, site);
            this.b.def_var(cached.len, property);
        });
        let property = self.b.use_var(cached.len);
        self.b.ins().jump(done, &[BlockArg::Value(property)]);
        self.b.switch_to_block(done);
        // A hole is what either has for none.
        let none = self.is(found, bits::HOLE);
        let next = self.b.create_block();
        self.b.ins().brif(none, leave, &[], next, &[]);
        self.b.switch_to_block(next);
        let found = self.open(found, self.kinds.get(dst), leave);
        self.set(dst, found);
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
            // A NaN keeps its sign and payload, as the interpreter's store does and Node's: every
            // number held is one the interpreter could hold.
            ElementKind::Float64 => self.float_of(side, other),
            ElementKind::Float32 => {
                let number = self.float_of(side, other);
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
        // The second compiler keeps the element as what it is, and leaves past the end.
        let tight = self.tight.is_some();
        if tight || self.kinds.get(dst) != vela_vm::tier::Kind::Other {
            self.go_on_if(has, leave);
            let place = self.element_place(kind, base, index);
            let element = self.load_element(kind, place);
            return if tight { self.define(dst, element) } else { self.set(dst, element) };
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
        match self.tight.is_some() {
            true => self.define(dst, Side::Int(len)),
            false => self.set(dst, Side::Int(len)),
        }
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

    /// A property was written, which may be a global's, or a method that a step calls.
    pub(crate) fn forget_globals(&mut self) {
        let kept = |op| matches!(op, Op::Free { .. } | Op::Property { .. }) || matches!(op, Op::Math { like, .. } if like.of_view());
        let forgotten: Vec<Var> = self.cached.iter().filter(|&(&at, _)| kept(self.webs.region.steps[at].op)).map(|(_, cached)| cached.seen).collect();
        for seen in forgotten {
            let none = self.bits(bits::HOLE);
            self.b.def_var(seen, none);
        }
    }

    /// [Op::Math].
    pub(crate) fn math(&mut self, like: Like, dst: u16, callee: Callee, [a, b]: [u16; 2], c: Option<u16>, leave: Block) {
        if let (true, Callee::Method { object, .. }) = (like.of_view(), callee) {
            return self.view_call(like, dst, object, [a, b], c, leave);
        }
        let spelled = callee;
        let callee = match callee {
            Callee::Method { object, site, .. } => {
                let place = self.property(object, site, false, leave);
                self.load(place, 0)
            }
            Callee::Slot(slot) | Callee::On { callee: slot, .. } => {
                let value = self.get(slot);
                self.boxed(value)
            }
            _ => unreachable!("a loop's is one of these"),
        };
        self.last_seen(callee, |this, _| {
            let found = this.looked(offset_of!(Helpers, like_of), callee);
            let right = this.b.ins().icmp_imm_u(IntCC::Equal, found, like.code() as i64);
            this.go_on_if(right, leave);
        });
        if let Callee::On { this, .. } = spelled {
            return self.view_called(like, dst, this, [a, b], c, leave);
        }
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

    /// Goes to `other` unless `charCodeAt`, or with `point` (0 or 1) `codePointAt`, of strings is
    /// the built-in method, as the heap last saw it ([Helpers::unit_at] looks again).
    pub(crate) fn unit_method_is_plain(&mut self, point: Value, other: Block) {
        let heap = self.field_of_context(offset_of!(Context, heap));
        let proto = self.load(heap, text_at::PROTO);
        let record = self.record_at(proto, offset_of!(Context, objects), layout::OBJECT);
        let shape = self.field(record, layout::OBJECT_SHAPE);
        let known = self.field(heap, text_at::SHAPE);
        let same = self.b.ins().icmp(IntCC::Equal, shape, known);
        self.go_on_if(same, other);
        let at = self.item(heap, point, size_of::<u32>());
        let slot = self.field(at, text_at::SLOTS);
        let start = self.field(record, layout::OBJECT_START);
        let place = self.value_at(start, slot);
        let method = self.load(place, 0);
        let at = self.item(heap, point, size_of::<u64>());
        let expected = self.load(at, text_at::METHODS);
        let same = self.b.ins().icmp(IntCC::Equal, method, expected);
        self.go_on_if(same, other);
    }

    /// The unit at `index` (64 bits; a negative one is past every end) of the string `text`: from
    /// a short one's own bits, or from the block of the heap's, where it has a byte or two. Goes
    /// to `other` for all else: a constant, out of range, or no string.
    pub(crate) fn unit_of_string(&mut self, text: Value, index: Value, other: Block) -> Value {
        let [heap, short, wide, narrow, done] = [(); 5].map(|()| self.b.create_block());
        let unit = self.b.append_block_param(done, I64);
        let tag = self.b.ins().ushr_imm_u(text, bits::STR_SHIFT);
        let is_heap = self.b.ins().icmp_imm_u(IntCC::Equal, tag, bits::HEAP_STR_TOP as i64);
        self.b.ins().brif(is_heap, heap, &[], short, &[]);

        self.b.switch_to_block(short);
        // The tag and `SHORT_BIT` below it.
        let top = self.b.ins().ushr_imm_u(text, bits::STR_SHIFT - 1);
        let is_short = self.b.ins().icmp_imm_u(IntCC::Equal, top, (bits::STR_TOP << 1 | 1) as i64);
        self.go_on_if(is_short, other);
        let len = self.b.ins().ushr_imm_u(text, bits::SHORT_LEN);
        let len = self.b.ins().band_imm_u(len, 0x7f);
        let has = self.b.ins().icmp(IntCC::UnsignedLessThan, index, len);
        self.go_on_if(has, other);
        let shift = self.b.ins().ishl_imm_u(index, 3);
        let found = self.b.ins().ushr(text, shift);
        let found = self.b.ins().band_imm_u(found, 0xff);
        self.b.ins().jump(done, &[BlockArg::Value(found)]);

        // The longest say `LONG_STR`, which has no more than they have.
        self.b.switch_to_block(heap);
        let len = self.b.ins().band_imm_u(text, bits::HEAP_LEN as i64);
        let has = self.b.ins().icmp(IntCC::UnsignedLessThan, index, len);
        self.go_on_if(has, other);
        let block = self.b.ins().ushr_imm_u(text, bits::HEAP_BLOCK);
        let block = self.b.ins().band_imm_u(block, bits::HEAP_LEN as i64);
        let heap = self.field_of_context(offset_of!(Context, heap));
        let blocks = self.load(heap, text_at::BLOCKS);
        let record = self.item(blocks, block, text_at::BLOCK);
        let start = self.field(record, text_at::BLOCK_START);
        let at = self.b.ins().iadd(start, index);
        let size = self.field(record, text_at::BLOCK_SIZE);
        let two = self.b.ins().ushr_imm_u(size, 31);
        self.b.ins().brif(two, wide, &[], narrow, &[]);
        self.b.switch_to_block(wide);
        let units = self.load(heap, text_at::UNITS);
        let place = self.item(units, at, size_of::<u16>());
        let found = self.b.ins().uload16(I64, MemFlagsData::trusted(), place, 0);
        self.b.ins().jump(done, &[BlockArg::Value(found)]);
        self.b.switch_to_block(narrow);
        let bytes = self.load(heap, text_at::BYTES);
        let place = self.b.ins().iadd(bytes, at);
        let found = self.b.ins().uload8(I64, MemFlagsData::trusted(), place, 0);
        self.b.ins().jump(done, &[BlockArg::Value(found)]);
        self.b.switch_to_block(done);
        unit
    }

    /// The string of the unit at `index` of `text`, as [Self::unit_of_string] reads it, where that
    /// is a byte's: such a string is its own bits.
    pub(crate) fn one_unit_string(&mut self, text: Value, index: Value, other: Block) -> Value {
        let unit = self.unit_of_string(text, index, other);
        let narrow = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThan, unit, 256);
        self.go_on_if(narrow, other);
        let one = self.bits(bits::STR_TOP << bits::STR_SHIFT | bits::SHORT_BIT | 1 << bits::SHORT_LEN);
        self.b.ins().bor(unit, one)
    }

    /// [Op::UnitAt] of a loop. What these steps do not read the runtime says: none when the
    /// method is not the built-in one, or there is none there, which the interpreter then sees.
    pub(crate) fn loop_unit_at(&mut self, point: bool, dst: u16, text: u16, at: u16, leave: Block) {
        let text = self.get(text);
        let text = self.boxed(text);
        let at = self.get(at);
        let (asks, done) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(asks);
        let unit = self.b.append_block_param(done, I64);
        let which = self.bits(point.into());
        self.unit_method_is_plain(which, asks);
        let index = self.whole(at, asks);
        let index = self.b.ins().uextend(I64, index);
        let found = self.unit_of_string(text, index, asks);
        if point {
            let half = self.b.ins().band_imm_u(found, 0xfc00);
            let whole = self.b.ins().icmp_imm_u(IntCC::NotEqual, half, 0xd800);
            self.go_on_if(whole, asks);
        }
        self.b.ins().jump(done, &[BlockArg::Value(found)]);
        self.b.switch_to_block(asks);
        let at = self.boxed(at);
        let table = self.field_of_context(offset_of!(Context, helpers));
        let code = self.b.ins().load(I64, MemFlagsData::trusted().with_readonly(true), table, offset_of!(Helpers, unit_at) as i32);
        let signature = self.looks.expect("a loop's code");
        let call = self.b.ins().call_indirect(signature, code, &[self.given, text, at, which]);
        let asked = self.b.inst_results(call)[0];
        let asked = self.or_leave(asked, leave);
        self.b.ins().jump(done, &[BlockArg::Value(asked)]);
        self.b.switch_to_block(done);
        let unit = self.b.ins().ireduce(I32, unit);
        self.set(dst, Side::Int(unit));
    }

    /// What a loop reads as `value[key]` of what is no array: one unit of a string.
    pub(crate) fn loop_char(&mut self, dst: u16, value: Value, key: u16, leave: Block) {
        let index = self.index(key, leave);
        let (asks, done) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(asks);
        let found = self.b.append_block_param(done, I64);
        let text = self.one_unit_string(value, index, asks);
        self.b.ins().jump(done, &[BlockArg::Value(text)]);
        self.b.switch_to_block(asks);
        let asked = self.looked_with(offset_of!(Helpers, char_of), value, index);
        let asked = self.or_leave(asked, leave);
        self.b.ins().jump(done, &[BlockArg::Value(asked)]);
        self.b.switch_to_block(done);
        let found = self.open(found, self.kinds.get(dst), leave);
        self.set(dst, found);
    }

    /// The `length` of a string, which its bits or its constant say. Goes on at `other` for what
    /// is no string, and for the longest, whose bits do not hold it.
    pub(crate) fn text_length(&mut self, value: Value, other: Block) -> Value {
        let (is_string, heap) = self.string_tag(value);
        self.go_on_if(is_string, other);
        let len = self.string_len(value, heap);
        let short = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThan, len, bits::LONG_STR as i64);
        self.go_on_if(short, other);
        self.b.ins().ireduce(I32, len)
    }

    /// The `length` a loop reads of what is no array, as a string's is.
    pub(crate) fn loop_text_length(&mut self, dst: u16, value: Value, leave: Block) {
        let (asks, done) = (self.b.create_block(), self.b.create_block());
        let len = self.text_length(value, asks);
        self.set(dst, Side::Int(len));
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(asks);
        let none = self.bits(0);
        let len = self.looked_with(offset_of!(Helpers, length), value, none);
        let len = self.or_leave(len, leave);
        let len = self.int(Side::Boxed(len), leave);
        self.set(dst, Side::Int(len));
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);
    }

    /// `value` of a helper, which leaves for [bits::HOLE].
    fn or_leave(&mut self, value: Value, leave: Block) -> Value {
        let none = self.is(value, bits::HOLE);
        let next = self.b.create_block();
        self.b.ins().brif(none, leave, &[], next, &[]);
        self.b.switch_to_block(next);
        value
    }

    /// Goes to `yes` or `no` when `x` and `y` are strings short enough to be their own bits, as
    /// one unit of a string is, and to `other` when not: equal when their bits are, and of two of
    /// one unit each the less has the less unit.
    pub(crate) fn order_of_short(&mut self, orders: u8, x: Value, y: Value, other: Block, yes: Block, no: Block) {
        let short = bits::STR_TOP << bits::STR_SHIFT | bits::SHORT_BIT;
        let top = self.bits(!0 << (bits::STR_SHIFT - 1));
        for value in [x, y] {
            let kind = self.b.ins().band(value, top);
            let is_short = self.b.ins().icmp_imm_u(IntCC::Equal, kind, short as i64);
            self.go_on_if(is_short, other);
        }
        let holds = if orders == orders::EQUAL {
            self.b.ins().icmp(IntCC::Equal, x, y)
        } else {
            let mut units = [x, y];
            for value in &mut units {
                let len = self.b.ins().ushr_imm_u(*value, bits::SHORT_LEN);
                let len = self.b.ins().band_imm_u(len, 0x7f);
                let one = self.b.ins().icmp_imm_u(IntCC::Equal, len, 1);
                self.go_on_if(one, other);
                *value = self.b.ins().band_imm_u(*value, 0xff);
            }
            self.b.ins().icmp(crate::lower::conditions(orders).0, units[0], units[1])
        };
        self.b.ins().brif(holds, yes, &[], no, &[]);
    }

    /// `view[like](a, b, c)` of a loop, on what has the method: that it is the built-in the
    /// runtime looks, once for each receiver.
    fn view_call(&mut self, like: Like, dst: u16, object: u16, args: [u16; 2], c: Option<u16>, leave: Block) {
        let value = self.get(object);
        let value = self.boxed(value);
        self.last_seen(value, |this, _| {
            let code = this.bits(like.code() as u64);
            let found = this.looked_with(offset_of!(Helpers, view_method), value, code);
            let none = this.is(found, bits::HOLE);
            let next = this.b.create_block();
            this.b.ins().brif(none, leave, &[], next, &[]);
            this.b.switch_to_block(next);
        });
        self.view_called(like, dst, object, args, c, leave);
    }

    /// The call itself, once the method is known to be the built-in.
    fn view_called(&mut self, like: Like, dst: u16, object: u16, [a, b]: [u16; 2], c: Option<u16>, leave: Block) {
        // A call spends a step, as any does.
        let left = self.b.use_var(self.steps);
        self.go_on_if(left, leave);
        let value = self.get(object);
        let value = self.boxed(value);
        let offset = self.get(a);
        let stored = matches!(like, Like::Set(_)).then(|| self.get(b));
        let little = c.map(|c| self.get(c));
        let result = self.view_access(like, value, offset, stored, little, leave);
        let left = self.b.use_var(self.steps);
        let left = self.b.ins().iadd_imm_s(left, -1);
        self.b.def_var(self.steps, left);
        self.set(dst, result);
    }

    /// `view.getInt16(offset, little)` and the like, of a `DataView` that `like` was found to be
    /// the method of; `stored` for a set. Goes on at `other`, with nothing done, for what takes
    /// more: another receiver, an offset that is no index or out of bounds, as every one of a
    /// detached view is, a value that is no number and a byte order that is no boolean.
    pub(crate) fn view_access(&mut self, like: Like, view: Value, offset: Side, stored: Option<Side>, little: Option<Side>, other: Block) -> Side {
        let (Like::Get(kind) | Like::Set(kind)) = like else { unreachable!("a `DataView`'s") };
        let entry = self.view_of(view, other);
        let found = self.field(entry, layout::VIEW_KIND);
        let data = self.b.ins().icmp_imm_u(IntCC::Equal, found, i64::from(layout::DATA_VIEW));
        self.go_on_if(data, other);
        let index = self.whole(offset, other);
        let index = self.b.ins().uextend(I64, index);
        // Neither can be near the end of 64 bits; a negative offset is past every length.
        let end = self.b.ins().iadd_imm_u(index, kind.size() as i64);
        let len = self.field(entry, layout::VIEW_LEN);
        let within = self.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, end, len);
        self.go_on_if(within, other);
        let stored = stored.map(|side| self.element_of(kind, side, other));
        let little = match little {
            None => self.b.ins().iconst(I8, 0),
            Some(Side::Bool(holds)) => holds,
            Some(side) => {
                let value = self.boxed(side);
                let yes = self.b.ins().icmp_imm_u(IntCC::Equal, value, bits::TRUE as i64);
                let no = self.b.ins().icmp_imm_u(IntCC::Equal, value, bits::FALSE as i64);
                let either = self.b.ins().bor(yes, no);
                self.go_on_if(either, other);
                yes
            }
        };
        let base = self.load(entry, layout::VIEW_BASE);
        let place = self.b.ins().iadd(base, index);
        // A `DataView`'s may start anywhere, so nothing is said of how they are aligned. The
        // machines there is code for are little-endian.
        let flags = MemFlagsData::new();
        let raw = match kind.size() {
            1 => I8,
            2 => I16,
            4 => I32,
            _ => I64,
        };
        match stored {
            Some(value) => {
                let value = match kind {
                    ElementKind::Float32 => self.b.ins().bitcast(I32, MemFlagsData::new(), value),
                    ElementKind::Float64 => self.b.ins().bitcast(I64, MemFlagsData::new(), value),
                    _ if raw == I32 => value,
                    _ => self.b.ins().ireduce(raw, value),
                };
                let value = self.ordered(value, little);
                self.b.ins().store(flags, value, place, 0);
                Side::Boxed(self.bits(bits::UNDEFINED))
            }
            None => {
                let value = self.b.ins().load(raw, flags, place, 0);
                let value = self.ordered(value, little);
                match kind {
                    ElementKind::Int8 | ElementKind::Int16 => Side::Int(self.b.ins().sextend(I32, value)),
                    ElementKind::Uint8 | ElementKind::Uint16 => Side::Int(self.b.ins().uextend(I32, value)),
                    ElementKind::Int32 => Side::Int(value),
                    ElementKind::Uint32 => Side::Float(self.b.ins().fcvt_from_uint(F64, value)),
                    ElementKind::Float32 => {
                        let number = self.b.ins().bitcast(F32, MemFlagsData::new(), value);
                        let number = self.b.ins().fpromote(F64, number);
                        Side::Float(self.canonical(number))
                    }
                    _ => {
                        let number = self.b.ins().bitcast(F64, MemFlagsData::new(), value);
                        Side::Float(self.canonical(number))
                    }
                }
            }
        }
    }

    /// `value`, whose bytes are as they are in memory, in the order that `little` says.
    fn ordered(&mut self, value: Value, little: Value) -> Value {
        if self.b.func.dfg.value_type(value) == I8 {
            return value;
        }
        let swapped = self.b.ins().bswap(value);
        self.b.ins().select(little, value, swapped)
    }

    /// What the function at `at` of [Helpers::math] gives for these.
    pub(crate) fn math_called(&mut self, at: u8, x: Value, y: Value) -> Value {
        let table = self.field_of_context(offset_of!(Context, helpers));
        let place = offset_of!(Helpers, math) + usize::from(at) * 8;
        let code = self.b.ins().load(I64, MemFlagsData::trusted().with_readonly(true).with_can_move(true), table, place as i32);
        // The system's convention, which is that of the function being made but for its own calls.
        let mut signature = Signature::new(self.system);
        signature.params.extend([AbiParam::new(F64), AbiParam::new(F64)]);
        signature.returns.push(AbiParam::new(F64));
        let signature = self.b.import_signature(signature);
        let call = self.b.ins().call_indirect(signature, code, &[x, y]);
        self.b.inst_results(call)[0]
    }

    /// What built-in `like` of `Math` gives; `second` only for one that takes two. Goes on at
    /// `other` for arguments it takes more for.
    pub(crate) fn built_in_of(&mut self, like: Like, first: Side, second: Side, other: Block) -> Side {
        if like.rounds() && !self.rounds {
            self.b.ins().jump(other, &[]);
            let never = self.b.create_block();
            self.b.switch_to_block(never);
            return first;
        }
        match (like, first, second) {
            // An object may be a proxy, or `Array.prototype`: the call says.
            (Like::IsArray, value, _) => {
                let value = self.boxed(value);
                let top = self.b.ins().ushr_imm_u(value, bits::OBJECT_SHIFT);
                let object = self.b.ins().icmp_imm_u(IntCC::Equal, top, bits::OBJECT_TOP as i64);
                let plain = self.b.ins().bxor_imm_u(object, 1);
                self.go_on_if(plain, other);
                let is = self.b.ins().icmp_imm_u(IntCC::Equal, top, bits::ARRAY_TOP as i64);
                let is = self.b.ins().uextend(I64, is);
                Side::Boxed(self.b.ins().iadd_imm_s(is, bits::FALSE as i64))
            }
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
            // Their bits are what the interpreter's are, so a NaN stays as it came.
            (Like::Math(at), ..) => {
                let x = self.real(first, other);
                let y = match like.takes(2) {
                    true => self.real(second, other),
                    false => x,
                };
                Side::Float(self.math_called(at, x, y))
            }
            (Like::Round, ..) => {
                let x = self.real(first, other);
                // Halves go up, and the sign of zero stays.
                let floor = self.b.ins().floor(x);
                let part = self.b.ins().fsub(x, floor);
                let half = self.b.ins().f64const(0.5);
                let up = self.b.ins().fcmp(FloatCC::GreaterThanOrEqual, part, half);
                let one = self.b.ins().f64const(1.0);
                let above = self.b.ins().fadd(floor, one);
                let near = self.b.ins().select(up, above, floor);
                let zero = self.b.ins().f64const(0.0);
                let none = self.b.ins().fcmp(FloatCC::Equal, near, zero);
                let below = self.b.ins().fcmp(FloatCC::LessThan, x, zero);
                let minus = self.b.ins().band(none, below);
                let negative = self.b.ins().f64const(-0.0);
                let near = self.b.ins().select(minus, negative, near);
                let number = self.b.ins().fcmp(FloatCC::Equal, x, x);
                Side::Float(self.b.ins().select(number, near, x))
            }
            (Like::Sign, ..) => {
                let x = self.real(first, other);
                let zero = self.b.ins().f64const(0.0);
                let (one, less) = (self.b.ins().f64const(1.0), self.b.ins().f64const(-1.0));
                let above = self.b.ins().fcmp(FloatCC::GreaterThan, x, zero);
                let below = self.b.ins().fcmp(FloatCC::LessThan, x, zero);
                let rest = self.b.ins().select(above, one, x);
                Side::Float(self.b.ins().select(below, less, rest))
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
                    Like::Round | Like::Sign | Like::Math(_) | Like::Imul | Like::Clz32 | Like::Push | Like::Get(_) | Like::Set(_) | Like::CharCodeAt | Like::CodePointAt | Like::IsArray | Like::Pop => unreachable!("done above, and by their own"),
                };
                Side::Float(self.canonical(number))
            }
        }
    }
}
