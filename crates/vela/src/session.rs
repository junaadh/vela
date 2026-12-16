//! Persistent execution for the command-line editor.
use super::*;
use vela_front::lint::repl::{Declarations, ExportBinding, Scope};
use vela_vm::{Base, Inspection, Interactive};

#[cfg(feature = "node")]
const FORMATTER: &str = r#"
    import { inspect as replInspect } from "node:util";
    function replFormat(colors, value, detailed = false) {
        if (detailed) return replInspect(value, {colors, depth: 10, compact: false, customInspect: false, getters: false});
        return replInspect(value, {colors, customInspect: false, getters: false});
    }
"#;

/// Arm terminal input before the module can produce output. Check for
/// cancellation only if the module actually suspends.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AwaitStage {
    Start,
    Pending,
}

type AwaitInterrupt = Box<dyn Fn(AwaitStage) -> Result<bool, Error>>;

pub struct Session {
    rt: Rt,
    background: event_loop::Background,
    next: std::cell::Cell<Poll>,
    pending_jobs: std::cell::Cell<bool>,
    await_interrupt: Option<AwaitInterrupt>,
    scope: Scope,
    declarations: Declarations,
    #[cfg(feature = "node")]
    node_docs: std::cell::RefCell<HashMap<String, HashMap<String, String>>>,
    code: Interactive,
    /// Boxed: code loaded at runtime points to it, and each submission replaces it there.
    program: Box<Program>,
    submission: usize,
    last: Option<u32>,
    last_error: u32,
    #[cfg(feature = "node")]
    formatter: String,
}

impl Session {
    pub fn new() -> Result<Self, Error> {
        let rt = Rt::new();
        let mut code = Interactive::new(Base::from_bytes(PRELUDE_BASE).ok_or("unreadable prelude")?);
        #[cfg(feature = "node")]
        let bootstrap = format!("{FORMATTER}\nlet _, _error;");
        #[cfg(not(feature = "node"))]
        let bootstrap = "let _, _error;";
        let (scope, module) = Scope::default().compile(
            Path::new("./<repl>.mts"),
            bootstrap.as_ref(),
            rt.loader_config(),
            rt.options,
            &rt.target,
        )?;
        let program = Box::new(code.append(&mut *rt.vm()?, module, scope.slots())?);
        rt.vm()?.start(&program, ENTRY, &[], &rt.host, rt.limits)?;
        #[cfg(feature = "node")]
        let (scope, formatter) = {
            let mut scope = scope;
            let formatter = scope.take_formatter().ok_or("missing REPL formatter")?;
            (scope, formatter)
        };
        Ok(Self {
            #[cfg(feature = "node")]
            formatter,
            rt,
            background: Default::default(),
            next: std::cell::Cell::new(Poll::Idle),
            pending_jobs: std::cell::Cell::new(false),
            await_interrupt: None,
            last: scope.slot("_"),
            last_error: scope.slot("_error").ok_or("missing REPL error slot")?,
            declarations: Declarations::default(),
            #[cfg(feature = "node")]
            node_docs: Default::default(),
            scope,
            code,
            program,
            submission: 0,
        })
    }

    /// Poll the editor during synchronous JavaScript, including callbacks.
    pub fn set_interrupt_check(&mut self, check: impl Fn() -> bool + 'static) {
        self.rt.host.set_interrupt_check(check);
    }

    /// Interactive input can wake the runtime thread even when no timer or
    /// host promise is keeping the pending module alive.
    pub fn set_await_interrupt(&mut self, check: impl Fn(AwaitStage) -> Result<bool, Error> + 'static) {
        self.await_interrupt = Some(Box::new(check));
    }

    pub fn eval(&mut self, source: &str) -> Result<Value, Error> {
        self.eval_at(source, None)
    }

    pub fn eval_at(&mut self, source: &str, path: Option<&Path>) -> Result<Value, Error> {
        self.execute(source, path, false, |_| Ok(()))?;
        Ok(self.rt.vm()?.interactive_result(&self.program, self.last)?)
    }

    /// Inspect the live completion before queued jobs can change it. Exporting an
    /// object first would discard its internal slots, prototype and identity.
    #[cfg(feature = "node")]
    pub fn eval_display(&mut self, source: &str, color: bool) -> Result<String, Error> {
        self.eval_display_at(source, None, color, false)
    }

    #[cfg(feature = "node")]
    pub fn eval_display_at(
        &mut self,
        source: &str,
        path: Option<&Path>,
        color: bool,
        detailed: bool,
    ) -> Result<String, Error> {
        self.execute(source, path, false, |s| s.format_result(color, detailed))
    }

    /// The editor can show the next prompt before running microtasks. Its
    /// first poll runs those jobs before any timers or further input.
    #[cfg(feature = "node")]
    pub fn submit(
        &mut self,
        source: &str,
        path: Option<&Path>,
        color: bool,
        detailed: bool,
    ) -> Result<String, Error> {
        self.execute(source, path, true, |s| s.format_result(color, detailed))
    }

    #[cfg(feature = "node")]
    fn format_result(&self, color: bool, detailed: bool) -> Result<String, Error> {
        let mut vm = self.rt.vm()?;
        let formatted = vm.format_completion(
            &self.program,
            self.last,
            &self.formatter,
            color,
            detailed,
            &self.rt.host,
            self.rt.limits,
        )?;
        Ok(String::from_utf16_lossy(&formatted.to_utf16()))
    }

    fn execute<T>(
        &mut self,
        source: &str,
        path: Option<&Path>,
        defer_jobs: bool,
        display: impl FnOnce(&Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        if self.pending_jobs.get() {
            self.poll_background()?;
        }
        let rt = &self.rt;
        self.submission += 1;
        let filename = format!("./<repl-{}>.mts", self.submission);
        let path = path.unwrap_or_else(|| Path::new(&filename));
        rt.sources
            .borrow_mut()
            .insert(path.display().to_string(), source.to_owned());
        let (scope, module) = self
            .scope
            .compile(path, source, rt.loader_config(), rt.options, &rt.target)?;
        *self.program = self.code.append(&mut *rt.vm()?, module, scope.slots())?;
        self.scope = scope;
        self.declarations.record(source);
        let asynchronous = self.program.has_function(vela_ir::ASYNC_ENTRY);
        if asynchronous && let Some(check) = &self.await_interrupt {
            check(AwaitStage::Start)?;
        }
        let result = (|| -> Result<T, Error> {
            self.next.set(Poll::Ready);
            rt.vm()?.resume_entry(&self.program, ENTRY, &rt.host, rt.limits)?;
            // A synchronous completion is visible before microtasks. For a
            // module with top-level await, wait only for its own promise.
            self.pending_jobs.set(true);
            if !asynchronous {
                let output = display(self);
                if !defer_jobs {
                    self.run_jobs()?;
                }
                return output;
            }
            self.run_jobs()?;
            while rt.vm()?.awaiting_entry(&self.program) {
                let state = self.turn()?;
                if !rt.vm()?.awaiting_entry(&self.program) {
                    break;
                }
                if let Some(check) = &self.await_interrupt
                    && check(AwaitStage::Pending)?
                {
                    // Leave the user's promise and timers alone. Only stop
                    // waiting for this submission and skip updating _.
                    return Err(Box::new(RunError::Interrupted));
                }
                match state {
                    Poll::Idle if self.await_interrupt.is_none() => break,
                    Poll::Idle => std::thread::park(),
                    Poll::Ready => {}
                    Poll::Wait(Some(deadline)) => std::thread::park_timeout(
                        deadline.saturating_duration_since(std::time::Instant::now()),
                    ),
                    Poll::Wait(None) => std::thread::park(),
                }
            }
            display(self)
        })();
        let error = result.as_ref().err().and_then(|e| e.downcast_ref::<RunError>());
        rt.vm()?.remember_error(&self.program, self.last_error, error);
        result
    }

    /// The editor waits for input, a timer deadline, or a resolver wakeup.
    pub fn next_turn(&self) -> Poll {
        self.next.get()
    }

    fn run_jobs(&self) -> Result<(), Error> {
        if self.pending_jobs.replace(false) {
            self.rt.vm()?.call_in_run(
                &self.program,
                vela_front::lint::repl::JOBS,
                &[],
                &self.rt.host,
                self.rt.limits,
            )?;
        }
        Ok(())
    }

    fn turn(&self) -> Result<Poll, Error> {
        let mut run = Run::new(&self.rt, &self.program, true);
        let result = run.poll();
        self.background.dispatch(run.take_jobs());
        let state = result?;
        self.next.set(state);
        Ok(state)
    }

    pub fn poll_background(&self) -> Result<(), Error> {
        self.rt.vm()?.begin_interactive_turn();
        if let Err(error) = self.run_jobs().and_then(|_| self.turn()) {
            self.next.set(Poll::Ready);
            self.rt
                .vm()?
                .remember_error(&self.program, self.last_error, error.downcast_ref());
            return Err(error);
        }
        Ok(())
    }

    pub fn render(&self, error: &Error, style: diagnostic::Style) -> String {
        let mut report = self.rt.render(error, style);
        if let Some(run) = error.downcast_ref::<RunError>()
            && matches!(run.inner(), RunError::Uncaught { .. })
            && let Some(help) = self.missing_package_hint()
        {
            report.push_str(&format!("\n  = help: {help}"));
        }
        report
    }

    // Dynamic import and require report resolution failures as JS exceptions.
    // Read data properties only, without invoking user getters while reporting.
    fn missing_package_hint(&self) -> Option<String> {
        let property = |key| match self.read(&["_error", key])? {
            Value::String(text) => Some(String::from_utf16_lossy(&text)),
            _ => None,
        };
        let message = property("message")?;
        let (specifier, parent) = match property("code")?.as_str() {
            "ERR_MODULE_NOT_FOUND" => message
                .strip_prefix("Cannot find package '")?
                .split_once("' imported from ")?,
            "MODULE_NOT_FOUND" => message
                .strip_prefix("Cannot find module '")?
                .split_once("'\nRequire stack:\n- ")?,
            _ => return None,
        };
        vela_front::lint::repl::diagnostics::install_hint(specifier, Path::new(parent.lines().next()?))
    }

    fn inspect(&self, path: &[&str], mode: Inspection<'_>) -> Option<Value> {
        let mut slot = self.scope.global_object()?;
        let mut function = None;
        let mut tail = path;
        if let Some((&name, rest)) = path.split_first() {
            if let Some(id) = self.scope.slot(name) {
                slot = id;
                tail = rest;
            } else if let Some(id) = self.scope.function(name) {
                function = Some(id);
                tail = rest;
            }
        }
        while function.is_none()
            && let Some((&key, rest)) = tail.split_first()
        {
            match self.scope.namespace_export(slot, key) {
                Some(ExportBinding::Slot(id)) => slot = id,
                Some(ExportBinding::Function(id)) => function = Some(id),
                None => break,
            }
            tail = rest;
        }
        self.code.inspect(
            &mut *self.rt.vm().ok()?,
            &self.program,
            slot,
            function,
            tail,
            mode,
        )
    }

    pub fn type_names(&self) -> impl Iterator<Item = &str> {
        self.declarations.types.iter().map(String::as_str)
    }

    pub fn documentation(&self, owner: &str, name: &str) -> Option<String> {
        let key = if owner.is_empty() {
            name.to_owned()
        } else {
            format!("{owner}.{name}")
        };
        if let Some(doc) = self.declarations.docs.get(&key) {
            return Some(doc.clone());
        }
        #[cfg(feature = "node")]
        {
            let (module, symbol) = if owner.is_empty() {
                let (src, original) = self.declarations.imports.get(name)?;
                (src.as_str(), original.as_deref()?)
            } else if let Some((src, None)) = self.declarations.imports.get(owner) {
                (src.as_str(), name)
            } else if owner.starts_with("node:") {
                (owner, name)
            } else {
                return None;
            };
            let bare = module.strip_prefix("node:").unwrap_or(module);
            let (id, source) = vela_node::SOURCES
                .iter()
                .find(|(id, _)| id.strip_prefix("node:") == Some(bare))?;
            self.node_docs
                .borrow_mut()
                .entry((*id).into())
                .or_insert_with(|| {
                    let mut declarations = Declarations::default();
                    declarations.record(source);
                    declarations.docs
                })
                .get(symbol)
                .cloned()
        }
        #[cfg(not(feature = "node"))]
        None
    }

    pub fn names(&self, path: &[&str]) -> Vec<String> {
        let mut names: Vec<_> = match self.inspect(path, Inspection::Keys) {
            Some(Value::Array(keys)) => keys
                .into_iter()
                .map(|v| String::from_utf16_lossy(&v.to_utf16()))
                .collect(),
            _ => Vec::new(),
        };
        if path.is_empty() {
            names.extend(self.scope.names().map(String::from));
        }
        names
    }

    /// Read the original function declaration without calling JS toString.
    pub fn signature(&self, path: &[&str]) -> Option<String> {
        use vela_front::lint::repl::editor;
        let name = path.last()?;
        let suffix = match self.inspect(path, Inspection::Source)? {
            Value::String(source) => editor::signature(&String::from_utf16_lossy(&source))?,
            Value::Undefined => editor::builtin_signature(path).or_else(|| {
                // Class method labels retain the original owner even for
                // aliases and instances, e.g. items.map -> Array.map.
                let Value::String(label) = self.inspect(path, Inspection::FunctionLabel)? else {
                    return None;
                };
                let label = String::from_utf16_lossy(&label);
                let (class, method) = label.split_once('.')?;
                editor::builtin_signature(&[class, "prototype", method])
                    .or_else(|| editor::builtin_signature(&[class, method]))
            })?,
            _ => return None,
        };
        Some(format!("{name}{suffix}"))
    }

    fn read(&self, path: &[&str]) -> Option<Value> {
        self.inspect(path, Inspection::Value)
    }

    /// Only primitive data crosses into the disposable evaluator. No user calls,
    /// getters, assignments, imports or earlier statements are evaluated here.
    pub fn preview(&self, text: &str) -> Option<Value> {
        self.preview_inner(text, Inspection::Value)
    }

    #[cfg(feature = "node")]
    pub fn preview_display(&self, text: &str) -> Option<String> {
        let mode = Inspection::Format {
            formatter: &self.formatter,
            host: &self.rt.host,
            limits: self.rt.limits,
        };
        let Value::String(units) = self.preview_inner(text, mode)? else {
            return None;
        };
        Some(String::from_utf16_lossy(&units))
    }

    fn preview_inner(&self, text: &str, mode: Inspection<'_>) -> Option<Value> {
        use vela_front::lint::repl::{Preview, preview};
        let lookup = |names: &[String]| self.read(&names.iter().map(String::as_str).collect::<Vec<_>>());
        let plan = preview(&self.scope, text, |names| {
            let value = lookup(names)?;
            match value {
                Value::Number(n) if n.is_finite() => Some(format!("({n})")),
                Value::Boolean(b) => Some(b.to_string()),
                Value::Null => Some("null".into()),
                Value::Undefined => Some("(void 0)".into()),
                Value::String(s) if s.len() < 512 => Some(format!(
                    "'{}'",
                    s.iter().map(|u| format!("\\u{u:04x}")).collect::<String>()
                )),
                _ => None,
            }
        })?;
        match plan {
            Preview::Read(names) => self.inspect(&names.iter().map(String::as_str).collect::<Vec<_>>(), mode),
            Preview::Expression(source) => {
                #[cfg(feature = "node")]
                let source = if matches!(mode, Inspection::Format { .. }) {
                    format!("{FORMATTER}\nreplFormat(false, ({source}))")
                } else {
                    source
                };
                let rt = Rt::new();
                let program = rt.load_source("./<preview>.mts", &source).ok()?;
                rt.call(&program, ENTRY, &[]).ok()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appended_globals_remain_gc_roots() {
        let mut session = Session::new().unwrap();
        session.rt.set_gc_stress(true);
        session.eval("const make = (x: number) => () => ++x").unwrap();
        session.eval("const next = make(5)").unwrap();
        session
            .eval("const record = { ['field' + next()]: next }")
            .unwrap();
        session.eval("next()").unwrap();
        assert_eq!(session.eval("record.field6()").unwrap(), Value::Number(8.));
    }
}
