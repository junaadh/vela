//! Persistent execution for the command-line editor.
use super::*;
use vela_front::lint::repl::{ExportBinding, Scope};
use vela_vm::{Base, Inspection, Interactive};

#[cfg(feature = "node")]
const FORMATTER: &str = r#"
    import { inspect as replInspect } from "node:util";
    function replFormat(colors, value) {
        return replInspect(value, {colors, customInspect: false, getters: false});
    }
"#;

pub struct Session {
    rt: Rt,
    scope: Scope,
    code: Interactive,
    program: Program,
    submission: usize,
    last: Option<u32>,
    #[cfg(feature = "node")]
    formatter: String,
}

impl Session {
    pub fn new() -> Result<Self, Error> {
        let rt = Rt::new();
        let mut code = Interactive::new(Base::from_bytes(PRELUDE_BASE).ok_or("unreadable prelude")?);
        #[cfg(feature = "node")]
        let bootstrap = format!("{FORMATTER}\nlet _;");
        #[cfg(not(feature = "node"))]
        let bootstrap = "let _;";
        let (scope, module) = Scope::default().compile(
            Path::new("./<repl>.mts"),
            bootstrap.as_ref(),
            rt.loader_config(),
            rt.options,
            &rt.target,
        )?;
        let program = code.append(&mut *rt.vm()?, module, scope.slots())?;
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
            last: scope.slot("_"),
            scope,
            code,
            program,
            submission: 0,
        })
    }

    pub fn eval(&mut self, source: &str) -> Result<Value, Error> {
        self.execute(source)?;
        Ok(self.rt.vm()?.interactive_result(&self.program, self.last)?)
    }

    /// Inspect the live completion after promise jobs settle. Exporting an
    /// object first would discard its internal slots, prototype and identity.
    #[cfg(feature = "node")]
    pub fn eval_display(&mut self, source: &str, color: bool) -> Result<String, Error> {
        self.execute(source)?;
        let mut vm = self.rt.vm()?;
        let formatted = vm.format_completion(
            &self.program,
            self.last,
            &self.formatter,
            color,
            &self.rt.host,
            self.rt.limits,
        )?;
        Ok(String::from_utf16_lossy(&formatted.to_utf16()))
    }

    fn execute(&mut self, source: &str) -> Result<(), Error> {
        let rt = &self.rt;
        self.submission += 1;
        let filename = format!("./<repl-{}>.mts", self.submission);
        let path = Path::new(&filename);
        rt.sources
            .borrow_mut()
            .insert(path.display().to_string(), source.to_owned());
        let (scope, module) = self
            .scope
            .compile(path, source, rt.loader_config(), rt.options, &rt.target)?;
        self.program = self.code.append(&mut *rt.vm()?, module, scope.slots())?;
        self.scope = scope;
        rt.vm()?.resume_entry(&self.program, ENTRY, &rt.host, rt.limits)?;
        let mut run = Run::new(rt, &self.program, true);
        run.run_until_idle()
    }

    pub fn render(&self, error: &Error, style: diagnostic::Style) -> String {
        self.rt.render(error, style)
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
