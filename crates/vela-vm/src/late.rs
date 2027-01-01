//! Code loaded at runtime, and the functions of it compiled when they are first called.
//!
//! The compiler gives most functions of a large file as stubs ([FunctionSource]). A stub
//! has its id, its captures and what JavaScript sees of it as a value, so closures of it
//! are made as usual. Calling one compiles it, before its frame is made: how large that
//! is is known only then.

use crate::{
    Fault, Added, FastMap, Host, NATIVE_LINK, NATIVE_MODULE, Program, RunError, V, Val, Vm, api,
    heap,
    load::{self, FuncInfo, Insn},
    value,
};
use crate::names::Names;
use vela_ir::{Function, FunctionSource, Module, Shares};

/// The functions a program left for later ([Program::link_waiting]).
pub struct Waiting {
    /// The id of the first. The others' follow.
    first: u32,
    functions: Vec<Option<Function>>,
    /// Has the code of those that are stubs.
    source: Option<Box<dyn FunctionSource>>,
}

impl Waiting {
    pub(crate) fn new(first: u32, functions: Vec<Function>, source: Option<Box<dyn FunctionSource>>) -> Self {
        Self { first, functions: functions.into_iter().map(Some).collect(), source }
    }

    fn take(&mut self, func: u32) -> Option<Function> {
        self.functions.get_mut(func.checked_sub(self.first)? as usize)?.take()
    }
}

/// What is left of the files loaded so far.
#[derive(Default)]
pub(crate) struct Late {
    /// The main program's.
    main: Option<Waiting>,
    files: Vec<File>,
    /// Per stub, by id: its file, and its name there.
    stubs: FastMap<u32, (u32, String)>,
    /// Stubs whose program was full when they were compiled: the function in another
    /// program that has the code.
    moved: FastMap<u32, u32>,
    /// What the files loaded so far share ([vela_ir::Shares]): functions' ids by name, and
    /// globals' cells.
    names: Names,
    cells: FastMap<u32, u32>,
}

impl Late {
    pub(crate) fn new(mut main: Waiting) -> Self {
        let file = File {
            source: main.source.take(),
            pending: main.functions.iter().flatten().filter(|function| function.blocks.is_empty()).count(),
            ..File::of_main()
        };
        Self { main: Some(main), files: vec![file], ..Self::default() }
    }

    /// The id that has `func`'s code.
    pub(crate) fn home(&self, func: u32) -> u32 {
        self.moved.get(&func).copied().unwrap_or(func)
    }
}

/// How the code of one file names things.
#[derive(Default)]
struct File {
    source: Option<Box<dyn FunctionSource>>,
    /// Includes nested stubs discovered when compiling another stub.
    pending: usize,
    /// Its functions' ids.
    names: Names,
    /// The module's globals from `first_global` on have cells of their own.
    first_global: u32,
    cells: FastMap<u32, u32>,
    /// It is numbered after what the files before it share, and may name that.
    shares: bool,
}

impl File {
    /// Of the main program: its globals are the program's own.
    fn of_main() -> Self {
        Self { first_global: u32::MAX, ..Self::default() }
    }

    fn cell(&mut self, heap: &mut heap::Heap, global: u32) -> u32 {
        *self.cells.entry(global).or_insert_with(|| {
            let cell = heap.new_cell();
            heap.interactive_cells.push(cell);
            let V::Cell(id) = cell.unpack() else { unreachable!("a new cell is one") };
            id
        })
    }
}

impl Vm {
    /// Loads a dynamically compiled `Module` onto this VM without mutating the running
    /// `Program`. Returns the global function id of `@entry`. `source` has the code of
    /// those of its functions that are stubs. `shares`: what later modules may name of it,
    /// when it is numbered to follow on from those before it.
    pub(crate) fn load_dynamic_module(
        &mut self,
        current: &Program,
        host: &dyn Host,
        module: Module,
        prelude_globals: u32,
        source: Option<Box<dyn FunctionSource>>,
        shares: Option<Shares>,
    ) -> Result<u32, RunError> {
        let mut file = File { source, first_global: prelude_globals, shares: shares.is_some(), ..File::default() };
        self.add_functions(current, host, module.functions, &mut file, None)?;
        for name in shares.iter().flat_map(|shares| &shares.functions) {
            if let Some(id) = file.names.get(name) {
                self.late.names.insert(name, id);
            }
        }
        for &global in shares.iter().flat_map(|shares| &shares.globals) {
            if global >= prelude_globals && !self.late.cells.contains_key(&global) {
                let cell = file.cell(&mut self.heap, global);
                self.late.cells.insert(global, cell);
            }
        }
        let entry = file.names.get("@entry").ok_or(RunError::UnknownFunction("@entry".into()))?;
        if file.pending != 0 {
            self.late.files.push(file);
        }
        Ok(entry)
    }

    /// The function to run for a call of `func`: itself, compiled now if it was left for
    /// later and is one of `program`'s.
    #[inline(always)]
    pub(crate) fn compiled(&mut self, program: &Program, func: u32) -> Result<u32, RunError> {
        match program.is_local_func(func) {
            Some(local) if program.funcs[local as usize].get().entry == FuncInfo::LATER => {
                self.compile_late(program, func)
            }
            _ => Ok(func),
        }
    }

    /// Compiles all functions left for later, and those they leave, of code loaded beside the main
    /// program `main`. One that does not compile says so when it is called.
    pub(crate) fn compile_all_late(&mut self, main: &Program, host: &dyn Host) {
        while let Some(&func) = self.late.stubs.keys().next() {
            let own = self.dynamic_programs.iter().find(|program| program.is_local_func(func).is_some());
            let program: *const Program = own.filter(|_| main.is_local_func(func).is_none()).map_or(main, |program| &**program);
            // SAFETY: the main program, or a `Box` in `dynamic_programs`, which stay where they are.
            if self.compile_late_for(unsafe { &*program }, host, func).is_err() {
                self.late.stubs.remove(&func);
            }
        }
    }

    #[cold]
    #[inline(never)]
    fn compile_late(&mut self, program: &Program, func: u32) -> Result<u32, RunError> {
        let host = self.active_host.ok_or(RunError::Fault(Fault::FunctionWithoutCode))?;
        // SAFETY: `active_host` is set for the duration of the enclosing `run_any`.
        self.compile_late_for(program, unsafe { &*host }, func)
    }

    fn compile_late_for(&mut self, program: &Program, host: &dyn Host, func: u32) -> Result<u32, RunError> {
        const MISSING: RunError = RunError::Fault(Fault::FunctionWithoutCode);
        if let Some(&moved) = self.late.moved.get(&func) {
            return Ok(moved);
        }
        let mut main = self.late.main.as_mut().and_then(|main| main.take(func));
        if let Some(function) = main.take_if(|function| !function.blocks.is_empty()) {
            let mut file = File::of_main();
            let compiled = self.add_functions(program, host, vec![function], &mut file, Some((0, func)))?;
            if compiled != func {
                self.late.moved.insert(func, compiled);
            }
            return Ok(compiled);
        }
        let (at, name) = main.map(|stub| (0, stub.name)).or_else(|| self.late.stubs.get(&func).cloned()).ok_or(MISSING)?;
        // Taken out: nothing that runs meanwhile calls a function.
        let mut file = std::mem::take(&mut self.late.files[at as usize]);
        let functions = match &mut file.source {
            Some(source) => source
                .compile(&name)
                .map_err(|message| RunError::Thrown { kind: api::ErrorKind::SyntaxError, message }),
            None => Err(MISSING),
        };
        let added = functions.and_then(|functions| self.add_functions(program, host, functions, &mut file, Some((at, func))));
        if added.is_ok() {
            file.pending -= 1;
        }
        // The last compilation can introduce nested stubs. Only after adding
        // them can we drop the source and the file's name and cell maps.
        // Keep the empty slot so other files' ids remain valid.
        if file.pending != 0 {
            self.late.files[at as usize] = file;
        }
        let compiled = added?;
        self.late.stubs.remove(&func);
        if compiled != func {
            self.late.moved.insert(func, compiled);
        }
        Ok(compiled)
    }

    /// Adds `functions` of `file` to the code loaded at runtime. `stub`: the file's place
    /// and the id of the stub whose code the last of them is. Returns the id to call that
    /// one by, which is another when the stub's own program has no room.
    fn add_functions(
        &mut self,
        current: &Program,
        host: &dyn Host,
        mut functions: Vec<Function>,
        file: &mut File,
        stub: Option<(u32, u32)>,
    ) -> Result<u32, RunError> {
        let main = self.main_program_ref(current);
        let main_ptr = main as *const Program;
        if self.heap.dyn_fn_meta.is_empty() && self.function_room == 0 && !self.fills_main {
            // The first code this run loads. It goes into the main program, unless another
            // run's did: that one may add more, so the ids start after all it has room for.
            self.fills_main = main.open.replace(false);
            if !self.fills_main {
                self.next_dynamic_func = (main.funcs.len() + main.funcs.room()) as u32;
                self.heap.dyn_fn_base = self.next_dynamic_func;
            }
        }
        let func_base = self.next_dynamic_func;

        let first_global = file.first_global;
        for function in &mut functions {
            use vela_ir::Op::*;
            let read = function.blocks.iter_mut().flat_map(|block| &mut block.instructions).filter_map(|instruction| match &mut instruction.op {
                GlobalGet(id) | GlobalInit(id, _) | GlobalSet(id, _) => Some(id),
                _ => None,
            });
            // What errors call them is by the same numbers.
            for id in read.chain(function.global_names.iter_mut().map(|(id, _)| id)).filter(|id| **id >= first_global) {
                *id = match self.late.cells.get(id).filter(|_| file.shares) {
                    Some(&shared) => shared,
                    None => file.cell(&mut self.heap, *id),
                };
            }
        }
        // The stub has its name and id already.
        let new = functions.len() - usize::from(stub.is_some());
        file.names.reserve(new);
        for (i, function) in functions[..new].iter().enumerate() {
            file.names.insert(&function.name, func_base + i as u32);
        }
        let known = load::Known { main: &main.fn_meta, loaded: &self.heap.dyn_fn_meta, base: self.heap.dyn_fn_base };
        let mut lowered = load::lower_dynamic(&functions, &[&file.names, if file.shares { &self.late.names } else { &file.names }, &main.names], known, func_base)?;

        // Remap atoms into main_program + vm.heap.atoms.
        let pool = main.pool();
        // The first are every program's.
        let known = value::ATOM_NAMES.len();
        let atom_map: Vec<u32> = (0..known as u32).chain(lowered.atoms.iter().skip(known).map(|utf16| self.heap.atom(pool, utf16))).collect();
        for site in &mut lowered.sites {
            site.atom = atom_map[site.atom as usize];
        }

        // Offset sites and imports to append onto `self.sites` and `self.links`.
        let site_base = self.sites.len() as u32;
        self.sites.extend_from_slice(&lowered.sites);
        let import_base = self.links.len() as u32;
        for (module, export) in &lowered.imports {
            self.links.push(if module == NATIVE_MODULE { Some(NATIVE_LINK) } else { host.resolve(module, export) });
        }
        for insn in &mut lowered.code {
            match insn {
                Insn::GetProp { site, .. }
                | Insn::GetPropGet { site, .. }
                | Insn::GetPropBranch { site, .. }
                | Insn::WithHas { site, .. } | Insn::SetProp { site, .. } | Insn::DefineProp { site, .. } => {
                    *site += site_base;
                }
                Insn::CallMethod { args, .. }
                | Insn::CallMethodSpread { args, .. }
                | Insn::GetFree { args, .. }
                | Insn::SetFree { args, .. } => {
                    lowered.operands[*args as usize] += site_base;
                }
                Insn::HostCall { args, .. } => {
                    lowered.operands[*args as usize] += import_base;
                }
                Insn::CopyProps { args, .. } => {
                    let at = *args as usize;
                    let count = lowered.operands[at + 2] as usize;
                    for slot in &mut lowered.operands[at + 3..at + 3 + count] {
                        *slot = atom_map[*slot as usize];
                    }
                }
                _ => {}
            }
        }

        // String constants are on the heap, so they are valid across all programs; those
        // every program starts with are the main program's.
        let mut strs = Vec::with_capacity(lowered.strs.len());
        strs.extend((0..=value::ARRAY_STRING).map(Val::str));
        for s in &lowered.strs[strs.len()..] {
            strs.push(self.heap.literal(&lowered.pool[s.start as usize..(s.start + s.len) as usize])?);
        }

        let mut meta = lowered.meta;
        let added = Added {
            code: lowered.code,
            operands: lowered.operands,
            nums: lowered.nums,
            bigints: lowered.bigints,
            funcs: lowered.funcs,
            imports: lowered.imports,
            strs,
            debug: lowered.debug,
        };
        // The program so far, if this follows on from it.
        let last = self.dynamic_programs.last().map(|last| &**last).or(self.fills_main.then_some(main)).filter(|last| {
            (std::ptr::eq(*last, main) || last.pool_owner == Some(main_ptr))
                && last.func_base + last.funcs.len() as u32 == func_base
                && last.import_base + last.imports.len() as u32 == import_base
                && last.has_room(&added)
        });
        let own = stub.and_then(|(_, func)| last?.is_local_func(func));
        let program = match last {
            Some(last) => last,
            None => {
                let program = Program::runtime(main_ptr, func_base, import_base, &added)?;
                self.dynamic_programs.push(Box::new(program));
                &*self.dynamic_programs[self.dynamic_programs.len() - 1]
            }
        };
        let first = program.funcs.len();
        program.add(added, own);
        for which in [Some(first..program.funcs.len()), own.map(|own| own as usize..own as usize + 1)].into_iter().flatten() {
            if self.tier.is_some() {
                self.await_first_run(program, which);
            }
        }
        if own.is_some() {
            // The stub's stays: functions of it are out there.
            meta.pop();
        }
        self.next_dynamic_func = func_base + meta.len() as u32;

        // Register function metadata in `heap.dyn_fn_meta` (aligned with `func_base`).
        let expected = (func_base - self.heap.dyn_fn_base) as usize;
        if self.heap.dyn_fn_meta.len() < expected {
            self.heap.dyn_fn_meta.resize_with(expected, || heap::FnMeta {
                name: heap::FnName::Own(Box::default()),
                length: 0,
                constructible: false,
                fresh: false,
                generator: false,
                is_async: false,
                source: None,
                realm_bound: false,
                sloppy: false,
            });
        }
        self.heap.dyn_fn_meta.extend(meta);

        let at = stub.map_or(self.late.files.len() as u32, |(at, _)| at);
        for (i, function) in functions[..new].iter_mut().enumerate() {
            if function.blocks.is_empty() {
                file.pending += 1;
                self.late.stubs.insert(func_base + i as u32, (at, std::mem::take(&mut function.name)));
            }
        }
        Ok(match stub {
            Some((_, func)) if own.is_some() => func,
            _ => func_base + new as u32,
        })
    }
}
