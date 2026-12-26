//! What the source wrote for a value, for error messages (`o.a is not a function`): read
//! back from the code that made it, so it costs nothing until something fails.

use crate::load::{self, Insn};
use crate::native::id;
use crate::value::{Short, Val};
use crate::{Program, Vm};

/// How V8 shows an expression it has no name for.
const UNNAMED: &str = "(intermediate value)";

/// How deep an expression is followed: `a.b.c` is three.
const DEPTH: u32 = 12;

impl Program {
    /// Where the function holding `pc` starts.
    fn entry_of(&self, pc: usize) -> Option<usize> {
        if pc < self.own_code {
            let own = &self.funcs[..self.own_funcs];
            let func = own.partition_point(|info| info.get().entry as usize <= pc);
            return Some(own.get(func.checked_sub(1)?)?.get().entry as usize);
        }
        let frames = self.frames.borrow();
        let func = frames.partition_point(|&(entry, _)| entry as usize <= pc);
        Some(frames.get(func.checked_sub(1)?)?.0 as usize)
    }

    /// How many of the registers of the function holding `pc` are variables.
    fn locals_at(&self, pc: usize) -> Option<u32> {
        let entry = self.entry_of(pc)?;
        self.funcs.iter().map(|info| info.get()).find(|info| info.entry as usize == entry).map(|info| info.locals)
    }

    /// The instruction before `pc`, in its function, that gave `slot` its value.
    fn made_at(&self, pc: usize, slot: u16) -> Option<(usize, Insn)> {
        let start = self.entry_of(pc)?;
        let (at, insn) = (start..pc).rev().find_map(|at| {
            let insn = self.code.get(at)?.get().plain();
            (insn.dst() == Some(slot)).then_some((at, insn))
        })?;
        // A jump past it: one of several values (`(a ? f : g)()`).
        let past = (start..at).any(|from| {
            let to = match self.code[from].get() {
                Insn::Jump { target } => target as usize,
                Insn::JumpIfNotLess { target, .. }
                | Insn::JumpIfNotGreater { target, .. }
                | Insn::JumpIfNotLessNum { target, .. }
                | Insn::JumpIfNotStrictEq { target, .. }
                | Insn::JumpIfStrictEq { target, .. }
                | Insn::JumpIfNotIs { target, .. }
                | Insn::JumpIfIs { target, .. }
                | Insn::JumpIfOrder { target, .. } => load::target(from, target.into()),
                Insn::Branch { on_true, on_false, .. } => load::target(from, on_true.max(on_false).into()),
                _ => return false,
            };
            to > at && to <= pc
        });
        (!past).then_some((at, insn))
    }

    /// Whether `slot` at `pc` is what a pattern took from an iterator, or from an array as
    /// one: the last to set it is a call of a function the program has no name for.
    fn steps_to(&self, pc: usize, slot: u16) -> bool {
        let Some(start) = self.entry_of(pc) else { return false };
        let set = (start..pc).rev().find(|&at| self.code[at].get().plain().dst() == Some(slot));
        let Some(at) = set else { return false };
        let Insn::CallValue { args, .. } = self.code[at].get().plain() else { return false };
        let Some(&callee) = self.operands.get(args as usize) else { return false };
        matches!(self.made_at(at, callee as u16), Some((at, Insn::GetGlobal { cell, .. }))
            if self.global_name(at, cell).is_none_or(|name| name.starts_with('%')))
    }

    /// The source's name of `slot`: `None` for one the compiler made.
    fn named(&self, pc: usize, slot: u16) -> Option<String> {
        self.local_name(pc, slot).filter(|name| !name.starts_with('%'))
    }

    fn function_text(&self, func: u32) -> Option<String> {
        let entry = self.funcs.get(func as usize)?.get().entry as usize;
        Some(self.frame(entry)?.function).filter(|name| name != "<anonymous>")
    }
}

impl Vm {
    fn site(&self, program: &Program, at: u32) -> Option<load::Site> {
        self.sites.get(at as usize).or_else(|| program.sites.get(at as usize)).copied()
    }

    fn atom_text(&self, program: &Program, atom: u32) -> String {
        String::from_utf16_lossy(self.heap.atoms.name(program.pool(), atom))
    }

    /// What the source wrote for the value of `slot` at `pc`. `None` when that has a
    /// name the code does not keep (a module's own variable).
    pub(crate) fn written(&self, program: &Program, pc: usize, slot: u16) -> Option<String> {
        self.written_within(program, pc, slot, DEPTH)
    }

    fn written_within(&self, program: &Program, pc: usize, slot: u16, depth: u32) -> Option<String> {
        if let Some(name) = program.named(pc, slot) {
            return Some(name);
        }
        let Some((at, insn)) = program.made_at(pc, slot).filter(|_| depth > 0) else {
            return Some(UNNAMED.into());
        };
        let of = |slot: u16| self.written_within(program, at, slot, depth - 1);
        let op = |at: u32| program.operands.get(at as usize).copied().unwrap_or(0);
        Some(match insn {
            Insn::Move { src, .. } | Insn::InitLocal { src, .. } | Insn::SetLocal { src, .. } => of(src)?,
            Insn::GetLocal { slot, .. } | Insn::GetCell { slot, .. } => program.named(at, slot)?,
            Insn::GetGlobal { cell, .. } => program.global_name(at, cell).filter(|name| !name.starts_with('%'))?,
            Insn::Str { value, .. } => format!("\"{}\"", self.property_name(program, program.string_constant(value)?)),
            Insn::ShortStr { units, .. } => format!("\"{}\"", self.property_name(program, Val::short(Short::from_padded(units)))),
            Insn::NewArray { items, .. } => {
                let items = (0..op(items)).map(|item| of(op(items + 1 + item) as u16));
                format!("[{}]", items.collect::<Option<Vec<_>>>()?.join(","))
            }
            Insn::NewObject { .. } => {
                let given = (at..pc).filter(|&at| match program.code[at].get() {
                    Insn::DefineProp { site, .. } => self.site(program, site).is_some_and(|site| site.obj == slot),
                    _ => false,
                });
                format!("{{{}}}", UNNAMED.repeat(given.count()))
            }
            Insn::This { .. } => "this".into(),
            Insn::Undef { .. } => "undefined".into(),
            Insn::Null { .. } => "null".into(),
            Insn::Bool { value, .. } => value.to_string(),
            Insn::Int { value, .. } => value.to_string(),
            Insn::GetProp { site, .. } => {
                let site = self.site(program, site)?;
                let name = self.atom_text(program, site.atom);
                if self.holds_names(program, at, site.obj) {
                    return Some(name);
                }
                let object = of(site.obj)?;
                // The global object, for a global's name.
                if object.is_empty() { name } else { format!("{object}.{name}") }
            }
            Insn::GetFree { args, .. } => self.atom_text(program, self.site(program, op(args))?.atom),
            Insn::GetIndex { obj, key, .. } => match of(obj)? {
                object if object == UNNAMED => object,
                object => format!("{object}[{}]", of(key)?),
            },
            Insn::Call { args, .. } => format!("{}(...)", program.function_text(op(args))?),
            Insn::Fn { func, .. } => program.function_text(func).unwrap_or_else(|| UNNAMED.into()),
            // `[callee, len, slots...]`: what gives an `eval` the names it reads, asked for the third's.
            Insn::CallValue { args, .. } if op(args + 1) == 3 && self.holds_names(program, at, op(args) as u16) => {
                of(op(args + 4) as u16)?.trim_matches('"').to_string()
            }
            Insn::CallValue { args, .. } | Insn::CallThis { args, .. } | Insn::CallSpread { args, .. } => {
                format!("{}(...)", of(op(args) as u16)?)
            }
            Insn::CallMethod { args, .. } | Insn::CallMethodSpread { args, .. } => {
                let site = self.site(program, op(args))?;
                format!("{}.{}(...)", of(site.obj)?, self.atom_text(program, site.atom))
            }
            // `[native, len, slots...]`. What `super` is has no name.
            Insn::Native { args, .. } => match op(args) {
                id::SUPER_GET_NAMED | id::SUPER_GET => {
                    let key = of(op(args + 3) as u16)?;
                    match key.strip_prefix('"').and_then(|key| key.strip_suffix('"')) {
                        Some(name) => format!("{UNNAMED}.{name}"),
                        None => format!("{UNNAMED}[{key}]"),
                    }
                }
                id::PROPERTY_KEY => of(op(args + 2) as u16)?,
                _ => UNNAMED.into(),
            },
            _ => UNNAMED.into(),
        })
    }

    /// Whether `slot` has an object of the compiler's whose properties are the program's names:
    /// those an `eval` is given.
    fn holds_names(&self, program: &Program, pc: usize, slot: u16) -> bool {
        let name = program.local_name(pc, slot).or_else(|| match program.made_at(pc, slot)? {
            (at, Insn::GetGlobal { cell, .. }) => program.global_name(at, cell),
            (at, Insn::GetLocal { slot, .. } | Insn::GetCell { slot, .. }) => program.local_name(at, slot),
            _ => None,
        });
        name.is_some_and(|name| name.starts_with('%'))
    }

    /// The method a `CallMethod` whose operands are at `args` calls, as written.
    pub(crate) fn written_method(&self, program: &Program, pc: usize, args: u32) -> Option<String> {
        let site = self.site(program, program.operands.get(args as usize).copied()?)?;
        let object = self.written(program, pc, site.obj);
        Some(format!("{}.{}", object.as_deref().unwrap_or(UNNAMED), self.atom_text(program, site.atom)))
    }

    /// What a pattern (`const { x } = o.a`) takes apart when the read at `pc` of a
    /// property of `slot` is its own: the text, or `""` for a parameter's. `None` for a
    /// read the source wrote, or one of a pattern inside another.
    pub(crate) fn taken_apart(&self, program: &Program, pc: usize, slot: u16) -> Option<String> {
        // A variable the compiler made: a pattern's.
        let made_up = |pc: usize, slot: u16| Some(program.named(pc, slot).is_none() && u32::from(slot) < program.locals_at(pc)?);
        if !made_up(pc, slot)? {
            return None;
        }
        let Some((mut at, mut insn)) = program.made_at(pc, slot) else {
            return Some(String::new());
        };
        if let Insn::InitLocal { src, .. } | Insn::Move { src, .. } = insn
            && program.named(at, src).is_none()
        {
            let Some(made) = program.made_at(at, src) else {
                return (!program.steps_to(at, src)).then(String::new);
            };
            (at, insn) = made;
        }
        match insn {
            Insn::GetProp { site, .. } if made_up(at, self.site(program, site)?.obj)? => None,
            // A parameter, out of those given; an array pattern's list has a name of its own.
            Insn::GetIndex { obj, .. } if program.made_at(at, obj).is_none() && self.taken_apart(program, at, obj).is_some() => Some(String::new()),
            Insn::GetIndex { obj, .. } if made_up(at, obj)? => None,
            _ => self.written(program, pc, slot),
        }
    }

    /// What the program wrote for the value a built-in function was given to go through:
    /// the first argument of the call in the program's code that led here, when that is one
    /// the compiler makes (`for (const x of o.f)`). V8 names a pattern's only when `value`
    /// is `undefined` or `null`.
    pub(crate) fn iterated(&self, program: &Program, value: Val) -> Option<String> {
        let calls = self.call_sites(program, 0).skip(1).map(|site| (site.program, site.pc as usize));
        let (program, pc) = { calls }.find(|(program, pc)| program.frame(*pc).is_some())?;
        let Insn::CallValue { args, .. } = program.code.get(pc)?.get() else {
            return None;
        };
        let op = |at: u32| program.operands.get(at as usize).copied();
        let made = program.made_at(pc, op(args)? as u16)?.1;
        if !matches!(made, Insn::GetGlobal { .. }) || op(args + 1)? > 1 && !matches!(value.unpack(), crate::value::V::Undefined | crate::value::V::Null) {
            return None;
        }
        self.written(program, pc, op(args + 2)? as u16).filter(|text| text != UNNAMED)
    }

    /// `value` as V8 shows one it has no text for: `number 1`, `object null`.
    pub(crate) fn kind_and_value(&self, program: &Program, value: Val) -> String {
        let shown = self.describe(program, value);
        match value.unpack() {
            crate::value::V::Undefined | crate::value::V::Uninit => shown,
            crate::value::V::Null => "object null".into(),
            crate::value::V::Num(_) => format!("number {shown}"),
            crate::value::V::Bool(_) => format!("boolean {shown}"),
            crate::value::V::Str(_) => format!("string {shown}"),
            _ => self.object_text(program, value),
        }
    }
}
