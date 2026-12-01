//! Native module registration and TypeScript declarations.

use std::collections::BTreeMap;
use std::fmt::Write;
use vela_vm::{Host, Value};

pub trait IntoJs {
    const TS_TYPE: &'static str;
    fn into_js(self) -> Value;
}

impl IntoJs for () {
    const TS_TYPE: &'static str = "void";
    fn into_js(self) -> Value {
        Value::Undefined
    }
}

impl IntoJs for f64 {
    const TS_TYPE: &'static str = "number";
    fn into_js(self) -> Value {
        Value::Number(self)
    }
}

impl IntoJs for bool {
    const TS_TYPE: &'static str = "boolean";
    fn into_js(self) -> Value {
        Value::Boolean(self)
    }
}

impl IntoJs for String {
    const TS_TYPE: &'static str = "string";
    fn into_js(self) -> Value {
        Value::from(self.as_str())
    }
}

type Callback = dyn Fn(&[Value]) -> Result<Value, String>;

struct Export {
    call: Box<Callback>,
    result: &'static str,
}

#[derive(Default)]
pub struct Registry {
    modules: BTreeMap<String, BTreeMap<String, Export>>,
}

pub struct Module<'a> {
    exports: &'a mut BTreeMap<String, Export>,
}

#[derive(Debug)]
pub struct RegistrationError(String);

impl std::fmt::Display for RegistrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RegistrationError {}

impl Registry {
    pub fn module(&mut self, name: impl Into<String>) -> Module<'_> {
        Module {
            exports: self.modules.entry(name.into()).or_default(),
        }
    }

    pub fn declaration(&self, name: &str) -> Option<String> {
        let exports = self.modules.get(name)?;
        let mut output = format!("declare module {} {{\n", quote(name));
        for (index, (name, export)) in exports.iter().enumerate() {
            writeln!(
                output,
                "  function __vela_{index}(arg: string): {};",
                export.result
            )
            .unwrap();
            writeln!(output, "  export {{ __vela_{index} as {} }};", quote(name)).unwrap();
        }
        output.push_str("}\n");
        Some(output)
    }
}

fn quote(text: &str) -> String {
    let mut output = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' | '\\' => {
                output.push('\\');
                output.push(ch);
            }
            ch if ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}') => {
                write!(output, "\\u{:04x}", ch as u32).unwrap()
            }
            ch => output.push(ch),
        }
    }
    output.push('"');
    output
}

impl Module<'_> {
    /// Registers a native function accepting one string. The conversion rejects
    /// missing arguments, non-strings, and strings containing lone surrogates.
    /// Extra arguments are ignored, as they are for ordinary JS functions.
    pub fn function<R: IntoJs>(
        &mut self,
        name: impl Into<String>,
        callback: impl Fn(&str) -> R + 'static,
    ) -> Result<(), RegistrationError> {
        let name = name.into();
        match self.exports.entry(name) {
            std::collections::btree_map::Entry::Occupied(entry) => Err(RegistrationError(format!(
                "host export {} already registered",
                entry.key()
            ))),
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(Export {
                    result: R::TS_TYPE,
                    call: Box::new(move |args| {
                        let Some(Value::String(value)) = args.first() else {
                            return Err("expected a string argument".into());
                        };
                        let value = String::from_utf16(value)
                            .map_err(|_| "string contains a lone surrogate")?;
                        Ok(callback(&value).into_js())
                    }),
                });
                Ok(())
            }
        }
    }
}

impl Host for Registry {
    fn call(&self, module: &str, export: &str, args: &[Value]) -> Result<Value, String> {
        let function = self
            .modules
            .get(module)
            .and_then(|exports| exports.get(export))
            .ok_or_else(|| "unknown host export".to_owned())?;
        (function.call)(args)
    }
}
