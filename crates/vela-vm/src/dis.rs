//! Prints lowered bytecode as assembly, one function at a time.
//!
//! `r3` is register 3 of the frame, `l2` a local's slot (the same register file, the
//! low end of it), `@7` the instruction at pc 7. A `;` comment shows what the listing
//! can prove about an operand: the constant a register holds, or that a jump goes back.

use std::collections::HashMap;
use std::fmt::Write;
use std::ops::Range;

use crate::{
    Program,
    load::{FuncInfo, Insn, target},
    immediate, switch,
    value::{MAX_SHORT, Str},
};

impl Program {
    /// The bytecode as text: each function's instructions, numbered by pc.
    pub fn disassemble(&self) -> String {
        self.disassemble_functions(&|_| true)
    }

    /// How many functions there are: the prelude's first, then the program's in the order
    /// of its module.
    pub fn function_count(&self) -> usize {
        self.own_funcs
    }

    /// [Program::disassemble], of the functions whose index is `wanted`.
    pub fn disassemble_functions(&self, wanted: &dyn Fn(usize) -> bool) -> String {
        self.read_all();
        let mut out = String::new();
        let funcs = &self.funcs[..self.own_funcs];
        for (i, info) in funcs.iter().map(std::cell::Cell::get).enumerate().filter(|&(i, _)| wanted(i)) {
            let start = info.entry as usize;
            let end = funcs.get(i + 1).map_or(self.own_code, |next| next.get().entry as usize);
            let constants = self.constants(&info, start..end);

            writeln!(
                out,
                "fn {:?}  frame {}, locals {}, params {}",
                self.func_name(i as u32),
                info.frame,
                info.locals,
                info.params
            )
            .unwrap();
            for pc in start..end {
                let mut line = Line {
                    program: self,
                    constants: &constants,
                    pc,
                    notes: Vec::new(),
                };
                let text = line.insn(self.known(pc));
                if line.notes.is_empty() {
                    writeln!(out, "{pc:5}  {text}").unwrap();
                } else {
                    writeln!(out, "{pc:5}  {text:<36} ; {}", line.notes.join(", ")).unwrap();
                }
            }
            out.push('\n');
        }
        out
    }

    /// Registers that hold one constant for the whole function, as printable text:
    /// written by nothing but loads of that constant, and not a local or parameter (those
    /// are written by declarations and by the call itself, which no instruction shows).
    fn constants(&self, info: &FuncInfo, range: Range<usize>) -> HashMap<u32, String> {
        let mut writes: HashMap<u32, u32> = HashMap::new();
        for insn in range.clone().map(|pc| self.known(pc)) {
            if let Some(dst) = insn.dst() {
                *writes.entry(u32::from(dst)).or_default() += 1;
            }
        }
        let first_free = info.locals + info.params;
        let mut constants: HashMap<u32, String> = HashMap::new();
        let mut loads: HashMap<u32, u32> = HashMap::new();
        for insn in range.map(|pc| self.known(pc).plain()) {
            let (dst, text) = match insn {
                Insn::Undef { dst } => (dst, "undefined".to_owned()),
                Insn::Null { dst } => (dst, "null".to_owned()),
                Insn::Bool { dst, value } => (dst, value.to_string()),
                Insn::Num { dst, value } => (dst, self.nums[value as usize].to_string()),
                Insn::Int { dst, value } => (dst, value.to_string()),
                Insn::Str { dst, value } => (dst, self.string(self.strs[value as usize])),
                Insn::ShortStr { units, dst } => (dst, short(units)),
                Insn::Fn { dst, func } => (dst, format!("fn {:?}", self.func_name(func))),
                _ => continue,
            };
            let dst = u32::from(dst);
            if dst >= first_free && *constants.entry(dst).or_insert_with(|| text.clone()) == text {
                *loads.entry(dst).or_default() += 1;
            }
        }
        constants.retain(|dst, _| loads.get(dst) == writes.get(dst));
        constants
    }

    /// A string constant from the pool, quoted and escaped.
    fn string(&self, s: Str) -> String {
        let start = s.start as usize;
        let units = &self.pool[start..start + s.len as usize];
        format!("{:?}", String::from_utf16_lossy(units))
    }

    /// A property name.
    fn atom(&self, atom: u32) -> String {
        String::from_utf16_lossy(self.atoms.get(atom as usize).unwrap_or_default())
    }

    /// A function's name, or its index if it has none (closures).
    fn func_name(&self, func: u32) -> String {
        self.names
            .iter()
            .find(|&(_, i)| i == func)
            .map_or_else(|| format!("#{func}"), |(name, _)| name.to_string())
    }
}

/// One instruction being printed, collecting notes for its `;` comment.
#[cfg(all(feature = "pairs", feature = "threaded"))]
impl Program {
    pub(crate) fn line(&self, constants: &HashMap<u32, String>, pc: usize) -> String {
        let insn = self.known(pc);
        // Strings of code loaded at runtime are on the heap: only their place is known here.
        if let Insn::Str { dst, value } = insn && value as usize >= self.strs.len() {
            return format!("str r{dst}, #{value}");
        }
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Line { program: self, constants, pc, notes: Vec::new() }.insn(insn))).unwrap_or_else(|_| format!("{insn:?}"))
    }
}

struct Line<'p> {
    program: &'p Program,
    constants: &'p HashMap<u32, String>,
    pc: usize,
    notes: Vec<String>,
}

impl Line<'_> {
    /// One instruction as assembly. No `_` arm: a new `Insn` variant fails the build
    /// here until it can be printed.
    fn insn(&mut self, insn: Insn) -> String {
        use Insn::*;
        let p = self.program;
        match insn {
            Undecoded {} => op("undecoded", String::new()),
            // Its number: a listing shows what it stands for.
            Loop { at } => op("loop", at.to_string()),
            EachNext { kind } => op("each.next", format!("{kind}")),
            PromiseDone { caught } => op("promise.done", format!("{caught}")),
            // dst only
            Undef { dst } => op("undef", format!("r{dst}")),
            Null { dst } => op("null", format!("r{dst}")),

            // dst and a constant
            Bool { dst, value } => op("bool", format!("r{dst}, {value}")),
            Num { dst, value } => op("num", format!("r{dst}, {}", p.nums[value as usize])),
            Int { dst, value } | IntIndex { dst, value } => op("int", format!("r{dst}, {value}")),
            IntTest { dst, imm, .. } | IntJump { dst, imm, .. } => op("int", format!("r{dst}, {imm}")),
            AddImm { dst, a, imm, .. } => op("add.imm", format!("r{dst}, r{a}, {imm}")),
            SubImm { dst, a, imm, .. } => op("sub.imm", format!("r{dst}, r{a}, {imm}")),
            MulImm { dst, a, imm, .. } => op("mul.imm", format!("r{dst}, r{a}, {imm}")),
            RemImm { dst, a, imm, .. } => op("rem.imm", format!("r{dst}, r{a}, {imm}")),
            UnitAt { point, dst, text, at } => self.bin(if point { "point.at" } else { "unit.at" }, dst, text, at),
            StrictEqImm { dst, a, imm } => op("eq.imm", format!("r{dst}, r{a}, {imm}")),
            Str { dst, value } => op(
                "str",
                format!("r{dst}, {}", p.string(p.strs[value as usize])),
            ),
            ShortStr { units, dst } => op("str", format!("r{dst}, {}", short(units))),
            Fn { dst, func } => op("fn", format!("r{dst}, fn {:?}", p.func_name(func))),

            // dst and one source
            Move { dst, src } => self.un("move", dst, src),
            NegNum { dst, src } => self.un("neg.num", dst, src),
            Neg { dst, src } => self.un("neg", dst, src),
            Truthy { dst, src } => self.un("truthy", dst, src),
            Not { dst, src } => self.un("not", dst, src),
            TypeOf { dst, src } => self.un("typeof", dst, src),
            BitNot { dst, src } => self.un("bit.not", dst, src),
            ToNumber { dst, src } => self.un("to.number", dst, src),
            ToNumeric { dst, src } => self.un("to.numeric", dst, src),
            Inc { dst, src } => self.un("inc", dst, src),
            Dec { dst, src } => self.un("dec", dst, src),
            BigInt { dst, value } => op("bigint", format!("r{dst}, {}n", p.bigints[value as usize])),
            Pow { dst, a, b } => self.bin("pow", dst, a, b),
            BitAnd { dst, a, b } => self.bin("bit.and", dst, a, b),
            BitOr { dst, a, b } => self.bin("bit.or", dst, a, b),
            BitXor { dst, a, b } => self.bin("bit.xor", dst, a, b),
            Shl { dst, a, b } => self.bin("shl", dst, a, b),
            Shr { dst, a, b } => self.bin("shr", dst, a, b),
            UShr { dst, a, b } => self.bin("ushr", dst, a, b),

            // dst and two sources
            Add { dst, a, b } => self.bin("add", dst, a, b),
            AddNum { dst, a, b } => self.bin("add.num", dst, a, b),
            AddStr { dst, a, b } => self.bin("add.str", dst, a, b),
            Sub { dst, a, b } => self.bin("sub", dst, a, b),
            SubNum { dst, a, b } => self.bin("sub.num", dst, a, b),
            Mul { dst, a, b } => self.bin("mul", dst, a, b),
            MulNum { dst, a, b } => self.bin("mul.num", dst, a, b),
            Div { dst, a, b } => self.bin("div", dst, a, b),
            DivNum { dst, a, b } => self.bin("div.num", dst, a, b),
            Less { dst, a, b } => self.bin("less", dst, a, b),
            Greater { dst, a, b } => self.bin("greater", dst, a, b),
            LessNum { dst, a, b } => self.bin("less.num", dst, a, b),
            LessEq { dst, a, b } => self.bin("lte", dst, a, b),
            GreaterEq { dst, a, b } => self.bin("gte", dst, a, b),
            LessEqNum { dst, a, b } => self.bin("lte.num", dst, a, b),
            Rem { dst, a, b } => self.bin("rem", dst, a, b),
            RemNum { dst, a, b } => self.bin("rem.num", dst, a, b),
            StrictEq { dst, a, b } => self.bin("strict_eq", dst, a, b),
            LooseEq { dst, a, b } => self.bin("loose_eq", dst, a, b),

            // objects
            NewObject { dst } => op("new.object", format!("r{dst}")),
            GetProp { dst, site } | GetPropGet { dst, site } | GetPropBranch { dst, site } => {
                let site = p.sites[site as usize];
                let name = if site.new_prototype { "new.prototype" } else { "get.prop" };
                op(name, format!("r{dst}, r{}.{}", site.obj, p.atom(site.atom)))
            }
            SetProp { src, site } => {
                let site = p.sites[site as usize];
                op("set.prop", format!("r{}.{}, {}", site.obj, p.atom(site.atom), self.r(u32::from(src))))
            }
            DefineProp { src, site } => {
                let site = p.sites[site as usize];
                op("define.prop", format!("r{}.{}, {}", site.obj, p.atom(site.atom), self.r(u32::from(src))))
            }
            GetIndex { dst, obj, key } => op("get.index", format!("r{dst}, r{obj}[r{key}]")),
            SetIndex { obj, key, src } => op("set.index", format!("r{obj}[r{key}], r{src}")),
            PrivateGet { dst, obj, key } => op("private.get", format!("r{dst}, r{obj}.#[r{key}]")),
            PrivateSet { obj, key, src } => op("private.set", format!("r{obj}.#[r{key}], r{src}")),
            PrivateAdd { obj, key, src } => op("private.add", format!("r{obj}.#[r{key}], r{src}")),
            NewGenerator { dst, callee } => op("new.generator", format!("r{dst}, r{callee}")),
            StepNext { iterator, next } => op("step.next", format!("r{iterator}, r{next}")),
            StepResult { result } => op("step.result", format!("r{result}")),
            LastResult { dst, src } => op("last.result", format!("r{dst}, r{src}")),
            ForInStill { dst, args } => {
                let ops = &p.operands[args as usize..];
                op("for_in.still", format!("r{dst}, r{}, r{}, r{}", ops[0], ops[1], ops[2]))
            }
            IteratorMethod { dst, src } => op("iter.method", format!("r{dst}, r{src}")),
            WalkNext { dst, store, at } => op("walk.next", format!("r{dst}, r{store}, r{at}")),
            WalkItem { dst, args } => {
                let ops = &p.operands[args as usize..];
                op("walk.item", format!("r{dst}, r{}, r{}, r{}", ops[0], ops[1], ops[2]))
            }
            WithHas { dst, site } => {
                let site = p.sites[site as usize];
                op("with.has", format!("r{dst}, r{}.{}", site.obj, p.atom(site.atom)))
            }
            HasProp { dst, key, obj } => op("in", format!("r{dst}, r{key}, r{obj}")),
            NewArray { dst, items } => op("new.array", format!("r{dst}, {}", self.list(items, "r"))),
            ArrayNext { dst, obj, key } => op("array.next", format!("r{dst}, r{obj}[r{key}++]")),
            IterLen { dst, src } => op("iter.len", format!("r{dst}, r{src}")),
            This { dst, .. } => op("this", format!("r{dst}")),
            Callee { dst } => op("callee", format!("r{dst}")),
            Suspend { dst, src } => op("suspend", format!("r{dst}, r{src}")),
            Yield { dst, src } => op("yield", format!("r{dst}, r{src}")),
            ResumeMode { dst } => op("resume.mode", format!("r{dst}")),
            Resume { dst, args } => {
                let ops = &self.program.operands[args as usize..];
                op("resume", format!("r{dst}, r{}, r{}, r{}", ops[0], ops[1], ops[2]))
            }
            Stack { dst } => op("stack", format!("r{dst}")),
            AsyncStep { dst, args } => {
                let step = vela_ir::AsyncOp::ALL[self.program.operands[args as usize] as usize].1;
                op("async.step", format!("r{dst}, {step}, {}", self.list(args + 1, "r")))
            }
            Native { dst, args } | ArrayIs { dst, args } => {
                let name = crate::native::NATIVES
                    .get(self.program.operands[args as usize] as usize)
                    .copied()
                    .unwrap_or("?");
                op("native", format!("r{dst}, {name}, {}", self.list(args + 1, "r")))
            }
            CopyProps { dst, args } => {
                let target = self.r(p.operands[args as usize]);
                let src = self.r(p.operands[args as usize + 1]);
                let excluded = self.list(args + 2, "a");
                op("copy.props", format!("r{dst}, {target} from {src} except {excluded}"))
            }
            ArrayPush { dst, array, value } => op("array.push", format!("r{dst}, r{array}, r{value}")),
            ArrayExtend { dst, array, src } => {
                op("array.extend", format!("r{dst}, r{array}, ...r{src}"))
            }
            Intrinsics { dst, args } => op("intrinsics", format!("r{dst}, {}", self.list(args, "r"))),
            CallMethodSpread { dst, args } => {
                let site = p.sites[p.operands[args as usize] as usize];
                let array = self.r(p.operands[args as usize + 1]);
                op("call.method", format!("r{dst}, r{}.{} (...{array})", site.obj, p.atom(site.atom)))
            }
            CallForward { dst, args } => {
                let [callee, this, given] = [0, 1, 2].map(|at| self.r(p.operands[args as usize + at]));
                op("call.forward", format!("r{dst}, {callee} this {this} (its {given} arguments)"))
            }
            CallSpread { dst, args } => {
                let callee = self.r(p.operands[args as usize]);
                let this = self.r(p.operands[args as usize + 1]);
                let array = self.r(p.operands[args as usize + 2]);
                if p.operands[args as usize + 3] == 0 {
                    op("call.spread", format!("r{dst}, {callee} this {this} (...{array})"))
                } else {
                    let lead = self.list(args + 3, "r");
                    op("call.spread", format!("r{dst}, {callee} this {this} {lead} (...{array})"))
                }
            }
            NewObjectProto { dst, proto, callee, .. } if callee == crate::load::NO_CALLEE => {
                op("new.object", format!("r{dst}, proto r{proto}"))
            }
            NewObjectProto { dst, proto, callee, .. } => {
                op("new.instance", format!("r{dst}, r{callee}, proto r{proto}"))
            }
            MakeClass { dst, ctor } => op("class", format!("r{dst}, r{ctor}")),
            ConstructResult { dst, value, obj } => {
                op("construct", format!("r{dst}, r{value} or r{obj}"))
            }
            InstanceOf { dst, value, class } => {
                op("instanceof", format!("r{dst}, r{value}, r{class}"))
            }
            CallThis { dst, args } => {
                let callee = self.r(p.operands[args as usize]);
                let this = self.r(p.operands[args as usize + 1]);
                let list = self.list(args + 2, "r");
                op("call.this", format!("r{dst}, {callee} this {this} {list}"))
            }
            CallMethod { dst, args } => {
                let site = p.sites[p.operands[args as usize] as usize];
                let list = self.list(args + 1, "r");
                op("call.method", format!("r{dst}, r{}.{} {list}", site.obj, p.atom(site.atom)))
            }

            GetFree { dst, args } | SetFree { dst, args } => {
                let site = p.sites[p.operands[args as usize] as usize];
                let (callee, list) = (self.r(p.operands[args as usize + 1]), self.list(args + 2, "r"));
                let name = if matches!(insn, GetFree { .. }) { "get.free" } else { "set.free" };
                op(name, format!("r{dst}, {} else {callee} {list}", p.atom(site.atom)))
            }

            // local slots and cells
            Clear { slot } => op("clear", format!("l{slot}")),
            NewCell { slot } => op("new.cell", format!("l{slot}")),
            InitLocal { slot, src } => op("init.local", format!("l{slot}, {}", self.r(u32::from(src)))),
            SetLocal { slot, src } => op("set.local", format!("l{slot}, {}", self.r(u32::from(src)))),
            GetLocal { dst, slot } => op("get.local", format!("r{dst}, l{slot}")),
            InitCell { slot, src } => op("init.cell", format!("l{slot}, {}", self.r(u32::from(src)))),
            SetCell { slot, src } => op("set.cell", format!("l{slot}, {}", self.r(u32::from(src)))),
            GetCell { dst, slot } | GetCellGet { dst, slot } | GetCellInc { dst, slot } => op("get.cell", format!("r{dst}, l{slot}")),
            InitGlobal { src, cell } => op("init.global", format!("g{cell}, r{src}")),
            SetGlobal { src, cell } => op("set.global", format!("g{cell}, r{src}")),
            GetGlobal { dst, cell } | GetGlobalIndex { dst, cell } | GetGlobalProp { dst, cell } => op("get.global", format!("r{dst}, g{cell}")),

            // calls: an operand list
            // Each list leads with what it calls: `[head, len, items...]`.
            Closure { dst, caps } => {
                let func = p.operands[caps as usize];
                let caps = self.list(caps + 1, "l");
                op(
                    "closure",
                    format!("r{dst}, fn {:?} {caps}", p.func_name(func)),
                )
            }
            Call { dst, args } => {
                let func = p.operands[args as usize];
                let args = self.list(args + 1, "r");
                op("call", format!("r{dst}, fn {:?} {args}", p.func_name(func)))
            }
            CallValue { dst, args } => {
                let callee = self.r(p.operands[args as usize]);
                let args = self.list(args + 1, "r");
                op("call.value", format!("r{dst}, {callee} {args}"))
            }
            HostCall { dst, args } => {
                let (module, name) = &p.imports[p.operands[args as usize] as usize];
                let args = self.list(args + 1, "r");
                op(
                    "call.host",
                    format!("r{dst}, host \"{module}.{name}\" {args}"),
                )
            }

            // control flow
            TryEnter { passes: _, slot, target } => {
                let target = self.at_pc(target as usize);
                op("try", format!("r{slot}, {target}"))
            }
            ArmSuper {} => op("arm.super", String::new()),
            TryExit { count } => op("try.exit", format!("{count}")),
            Throw { src } => op("throw", self.r(u32::from(src))),
            Jump { target } => {
                let target = self.at_pc(target as usize);
                op("jump", target)
            }
            Branch {
                cond,
                on_true,
                on_false,
            } => {
                let cond = self.r(u32::from(cond));
                let (t, f) = (self.at(on_true), self.at(on_false));
                op("br", format!("{cond} ? {t} : {f}"))
            }
            JumpIfNotLess { a, b, target } => self.jnl("jnl", a, b, target),
            JumpIfNotGreater { a, b, target } => self.jnl("jng", a, b, target),
            JumpIfNotLessNum { a, b, target } => self.jnl("jnl.num", a, b, target),
            AddLoop { reg, limit, step, body } => {
                let line = self.jnl("loop", reg, limit, body);
                line.replacen(", ", &format!(" += {step}, < "), 1)
            }
            IncLoop { reg, limit, body, .. } => {
                let line = self.jnl("loop.inc", reg, limit, body);
                line.replacen(", ", " ++, < ", 1)
            }
            JumpIfNotStrictEq { a, b, target } => self.jnl("jne", a, b, target),
            JumpIfStrictEq { a, b, target } => self.jnl("jeq", a, b, target),
            JumpIfNotIs { value, test, target } => self.jump_is("jisnt", value, test, target),
            JumpIfIs { value, test, target } => self.jump_is("jis", value, test, target),
            JumpIfOrder { test, a, imm, target } => {
                use crate::load::order;
                let is = match test & 7 {
                    order::LESS => "<",
                    order::EQUAL => "==",
                    order::GREATER => ">",
                    3 => "<=",
                    6 => ">=",
                    _ => "?",
                };
                let name = if test & order::FAILS == 0 { "jord" } else { "jnord" };
                let a = self.r(u32::from(a));
                let target = self.at(target);
                op(name, format!("{a} {is} {}, {target}", order::constant(test, imm)))
            }
            Switch { src, table } => {
                let src = self.r(u32::from(src));
                let table = &p.operands[table as usize..];
                let mut cases: Vec<(usize, String)> = switch::string_slots(table)
                    .map(|at| (at, p.string(p.strs[table[at + 1] as usize])))
                    .chain(switch::number_slots(table).map(|at| {
                        let bits = u64::from(table[at]) | u64::from(table[at + 1]) << 32;
                        (at, f64::from_bits(bits).to_string())
                    }))
                    .collect();
                // In the order of the cases' code, not of the table.
                cases.sort_by_key(|&(at, _)| table[at + switch::OFFSET] as i32);
                let mut text = format!("{src} ?");
                for (at, case) in cases {
                    let to = self.at(table[at + switch::OFFSET] as i32);
                    text += &format!(" {case}: {to},");
                }
                let default = self.at(table[switch::DEFAULT] as i32);
                op("switch", format!("{text} else {default}"))
            }
            GuardOne {
                ty,
                val,
                on_match,
                on_other,
            } => {
                let val = self.r(u32::from(val));
                let (m, o) = (self.at(on_match), self.at(on_other));
                op("guard", format!("{ty:?} {val} ? {m} : {o}"))
            }
            ReturnIs { value } => op("return", format!("{value:?}")),
            Return { src } => {
                let src = self.r(u32::from(src));
                op("return", src)
            }
        }
    }

    /// A source register; notes its value when it is a known constant.
    fn r(&mut self, r: u32) -> String {
        if let Some(value) = self.constants.get(&r) {
            self.notes.push(format!("r{r} = {value}"));
        }
        format!("r{r}")
    }

    /// A jump target, given as an offset from this instruction; notes when it goes
    /// back, which is how loops show up.
    fn at(&mut self, offset: impl Into<i32>) -> String {
        self.at_pc(target(self.pc, offset.into()))
    }

    /// A jump target given as a pc.
    fn at_pc(&mut self, target: usize) -> String {
        if target <= self.pc {
            self.notes.push(format!("back to @{target}"));
        }
        format!("@{target}")
    }

    /// An operand list, stored as [count, reg, reg, ...] starting at `at`.
    fn list(&mut self, at: u32, prefix: &str) -> String {
        let ops = &self.program.operands;
        let at = at as usize;
        let count = ops[at] as usize;
        let regs: Vec<u32> = ops[at + 1..at + 1 + count].to_vec();
        let items: Vec<String> = regs
            .into_iter()
            .map(|r| {
                if prefix == "r" {
                    self.r(r)
                } else {
                    format!("{prefix}{r}")
                }
            })
            .collect();
        format!("({})", items.join(", "))
    }

    fn un(&mut self, name: &str, dst: u16, src: u16) -> String {
        let src = self.r(u32::from(src));
        op(name, format!("r{dst}, {src}"))
    }

    fn bin(&mut self, name: &str, dst: u16, a: u16, b: u16) -> String {
        let (a, b) = (self.r(u32::from(a)), self.r(u32::from(b)));
        op(name, format!("r{dst}, {a}, {b}"))
    }

    fn jump_is(&mut self, name: &str, value: u16, test: u16, target: i16) -> String {
        let value = self.r(u32::from(value));
        let target = self.at(target);
        op(name, format!("{}, {target}", immediate::text(test, &value)))
    }

    fn jnl(&mut self, name: &str, a: u16, b: u16, target: i16) -> String {
        let (a, b) = (self.r(u32::from(a)), self.r(u32::from(b)));
        let target = self.at(target);
        op(name, format!("{a}, {b}, {target}"))
    }
}

/// An `Insn::ShortStr`'s string, quoted and escaped.
fn short(units: [u8; MAX_SHORT]) -> String {
    let text: String = units.into_iter().filter(|&unit| unit != 0).map(char::from).collect();
    format!("{text:?}")
}

/// The mnemonic, padded to a column, then the operands.
fn op(name: &str, operands: impl AsRef<str>) -> String {
    format!("{name:<11}{}", operands.as_ref())
}
