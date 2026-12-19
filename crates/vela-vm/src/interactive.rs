//! Append code to a running heap. Existing closures retain their function,
//! property, constant, cache and instruction indices across submissions.
use super::*;

pub enum Inspection<'a> {
    Keys,
    Source,
    FunctionLabel,
    Value,
    Format {
        formatter: &'a str,
        host: &'a dyn Host,
        limits: Limits,
    },
}

/// The function ids a session's own code may take (see `Vm::function_room`).
const FUNCTION_ROOM: u32 = 1 << 24;

pub struct Interactive {
    bootstrap_functions: usize,
    base: Base,
    cells: Vec<u32>,
}

impl Interactive {
    pub fn new(base: Base) -> Self {
        Self {
            base,
            cells: Vec::new(),
            bootstrap_functions: 0,
        }
    }

    pub fn append(&mut self, vm: &mut Vm, mut module: Module, slots: u32) -> Result<Program, RunError> {
        let first = self.cells.is_empty();
        // Entry points are replaced. Ordinary functions get unique module ids.
        let externs = self.base.externs.iter().map(|(n, c)| (n.as_str(), *c));
        vela_ir::verify_linked(&module, externs).map_err(RunError::InvalidIr)?;
        let mut out = self.base.lowered.clone();
        out.names.remove(vela_ir::ASYNC_ENTRY);
        if first {
            self.cells.extend(0..slots);
            out.globals = out.globals.max(slots);
            vm.function_room = FUNCTION_ROOM;
        } else {
            vm.heap.atoms.append_to(&mut out);
            // Code loaded at runtime since has property sites and imports after the
            // program's: what is appended takes numbers after those.
            out.sites.extend_from_slice(&vm.sites[out.sites.len()..]);
            out.imports.resize(vm.links.len(), Default::default());
            while self.cells.len() < slots as usize {
                let cell = vm.heap.new_cell();
                vm.heap.interactive_cells.push(cell);
                let V::Cell(id) = cell.unpack() else {
                    unreachable!()
                };
                self.cells.push(id);
            }
            for function in &mut module.functions {
                for instruction in function.blocks.iter_mut().flat_map(|b| &mut b.instructions) {
                    use vela_ir::Op::*;
                    if let GlobalGet(id) | GlobalInit(id, _) | GlobalSet(id, _) = &mut instruction.op {
                        *id = *self
                            .cells
                            .get(*id as usize)
                            .ok_or(Fault::InteractiveGlobalRange)?;
                    }
                }
            }
        }
        self.base.lowered = load::lower_onto(out, &module)?;
        if first {
            self.bootstrap_functions = self.base.lowered.funcs.len();
            self.base.lowered.prelude_sites = self.base.lowered.sites.len();
        }
        vm.heap.atoms.clear();
        self.base.externs.extend(
            module
                .functions
                .iter()
                .filter(|f| !f.name.starts_with('@'))
                .map(|f| (f.name.clone(), f.captures)),
        );
        Ok(Program::from_lowered(self.base.lowered.clone()))
    }

    /// Resolve data properties only. An accessor schedules a call in the
    /// interpreter, which must never be dispatched by the editor.
    pub fn inspect(
        &self,
        vm: &mut Vm,
        program: &Program,
        slot: u32,
        function: Option<&str>,
        path: &[&str],
        mode: Inspection<'_>,
    ) -> Option<Value> {
        let heap = &mut vm.heap;
        let pool = program.pool();
        let mut value = match function {
            Some(id) => Val::function(*program.names.get(id)?),
            None => *heap.cell_mut(*self.cells.get(slot as usize)?)?,
        };
        for key in path {
            let atom = heap.atom(pool, &key.encode_utf16().collect::<Vec<_>>());
            if !matches!(value.unpack(), V::Str(_) | V::Num(_) | V::Bool(_) | V::BigInt(_))
                && !heap.has(pool, value, atom).ok()?
            {
                return None;
            }
            let result = heap.get(pool, value, atom);
            heap.pending = None;
            value = result.ok()?.0;
        }
        match mode {
            Inspection::FunctionLabel => {
                let id = match value.unpack() {
                    V::Fn(id) => id,
                    V::Closure(index) => heap.closure(index)?.func,
                    _ => return None,
                };
                return Some(Value::from(program.debug().labels.get(id as usize)?.0.as_ref()));
            }
            Inspection::Source => {
                return Some(match heap.function_source(pool, value)? {
                    Some(text) => Value::String(text.into()),
                    None => Value::Undefined,
                });
            }
            Inspection::Value => return vm.inspect_value(program, value, 0, &mut 250).ok(),
            Inspection::Format {
                formatter,
                host,
                limits,
            } => {
                if value == Val::UNINIT {
                    return None;
                }
                // Even with getters disabled, inspecting a tag or constructor
                // can request a user callback. Stop at that boundary.
                let budget = std::mem::replace(&mut vm.budget, limits.steps.min(100_000));
                vm.preview_functions = Some(self.bootstrap_functions);
                let result = vm.invoke(
                    program,
                    formatter,
                    Params::Vals(&[Val::bool(false), value]),
                    &host,
                    limits,
                    false,
                );
                vm.preview_functions = None;
                vm.budget = budget;
                return vm.export(program, result.ok()?, 0).ok();
            }
            Inspection::Keys => {}
        }
        let mut names = Vec::new();
        for _ in 0..16 {
            if matches!(value.unpack(), V::Null | V::Undefined | V::Uninit) {
                break;
            }
            for atom in heap.completion_keys(pool, value).ok()? {
                names.push(Value::String(heap.atoms.name(pool, atom).into()));
            }
            value = heap.prototype_of(pool, value).ok()?;
        }
        Some(Value::Array(names))
    }
}

impl Vm {
    /// Keep inspection bounded even for cyclic objects and shared subtrees.
    fn inspect_value(
        &mut self,
        program: &Program,
        value: Val,
        depth: usize,
        left: &mut usize,
    ) -> Result<Value, RunError> {
        if depth > 4 || *left == 0 {
            return Ok(Value::from("…"));
        }
        *left -= 1;
        match value.unpack() {
            V::Array(index) => {
                let mut items = Vec::new();
                for i in 0..self.heap.elements(index).len().min(51) {
                    let item = self.heap.elements(index)[i];
                    items.push(self.inspect_value(program, item, depth + 1, left)?);
                    if *left == 0 {
                        break;
                    }
                }
                Ok(Value::Array(items))
            }
            V::Object(index) => {
                let mut fields = Vec::new();
                let pool = program.pool();
                for (atom, field) in self.heap.properties(index) {
                    if self.heap.is_symbol_atom(atom) {
                        continue;
                    }
                    let flags = self.heap.own_flags(pool, value, atom)?.unwrap_or(0);
                    if flags & shape::ENUMERABLE == 0 {
                        continue;
                    }
                    let name = self.heap.atoms.name(pool, atom).into();
                    let shown = if flags & shape::ACCESSOR != 0 {
                        Value::from("[Accessor]")
                    } else {
                        self.inspect_value(program, field, depth + 1, left)?
                    };
                    fields.push((name, shown));
                    if *left == 0 || fields.len() > 50 {
                        break;
                    }
                }
                Ok(Value::Object(fields))
            }
            V::Symbol(_) => {
                let description = self.heap.symbol_description(value);
                let name = match description.unpack() {
                    V::Str(s) => units(program.pool(), &self.heap, s).lossy(),
                    _ => String::new(),
                };
                Ok(Value::from(format!("Symbol({name})")))
            }
            _ => self.export(program, value, 0),
        }
    }

    /// Keep the actual thrown value in a rooted bootstrap cell. The exported
    /// copy in RunError loses identity, prototypes and non-enumerable fields.
    pub fn remember_error(&mut self, program: &Program, slot: u32, error: Option<&RunError>) {
        let thrown = self.heap.take_uncaught();
        let value = if thrown != Val::UNINIT {
            thrown
        } else if let Some(error) = error {
            // VM faults without a catch handler haven't materialized an Error yet.
            let (cause, frames) = match error {
                RunError::Traced { error, frames } => (&**error, frames.as_slice()),
                other => (other, &[][..]),
            };
            let Some(kind) = catchable(cause) else { return };
            let message = match cause {
                RunError::Thrown { message, .. } => message.clone(),
                RunError::CallLimit => "Maximum call stack size exceeded".to_owned(),
                _ => cause.to_string(),
            };
            let Ok(value) = self.heap.error_value(program.pool(), kind, &message) else {
                return;
            };
            let _ = self
                .heap
                .set_stack_frames(program.pool(), value, &stack_text("", frames));
            value
        } else if program.has_function(vela_ir::ASYNC_ENTRY)
            && let Some(Err(reason)) = self.heap.settled(self.heap.held())
        {
            reason
        } else {
            return;
        };
        if let Some(cell) = self.heap.cell_mut(slot) {
            *cell = value;
        }
    }

    fn save_completion(&mut self, program: &Program, last: Option<u32>) -> Result<Val, RunError> {
        let value = self.completion(program)?;
        if let Some(cell) = last.and_then(|slot| self.heap.cell_mut(slot)) {
            *cell = value;
        }
        Ok(value)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn format_completion(
        &mut self,
        program: &Program,
        last: Option<u32>,
        formatter: &str,
        color: bool,
        detailed: bool,
        host: &impl Host,
        limits: Limits,
    ) -> Result<Value, RunError> {
        let value = self.save_completion(program, last)?;
        let result = self.invoke(
            program,
            formatter,
            Params::Vals(&[Val::bool(color), value, Val::bool(detailed)]),
            host,
            limits,
            false,
        )?;
        self.export(program, result, 0)
    }

    pub fn interactive_result(&mut self, program: &Program, last: Option<u32>) -> Result<Value, RunError> {
        let value = self.save_completion(program, last)?;
        self.inspect_value(program, value, 0, &mut 250)
    }

    /// Only an async module's own completion blocks the next submission.
    pub fn awaiting_entry(&self, program: &Program) -> bool {
        program.has_function(vela_ir::ASYNC_ENTRY) && self.heap.settled(self.heap.held()).is_none()
    }

    pub fn begin_interactive_turn(&mut self) {
        self.heap.set_uncaught(Val::UNINIT);
    }

    pub fn resume_entry(
        &mut self,
        program: &Program,
        name: &str,
        host: &impl Host,
        limits: Limits,
    ) -> Result<(), RunError> {
        self.sites.extend_from_slice(&program.sites[self.sites.len()..]);
        self.prelude_sites = program.prelude_sites;
        self.links
            .extend(program.imports[self.links.len()..].iter().map(|(m, e)| {
                if m == NATIVE_MODULE {
                    Some(NATIVE_LINK)
                } else {
                    host.resolve(m, e)
                }
            }));
        self.budget = limits.steps;
        // Distinguish an explicit throw of undefined from no throw.
        self.begin_interactive_turn();
        let result = self.invoke(program, name, Params::Values(&[]), host, limits, false)?;
        self.heap.set_held(result);
        Ok(())
    }
}
