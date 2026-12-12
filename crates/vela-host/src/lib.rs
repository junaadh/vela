//! Native module registration and TypeScript declarations.

use std::collections::BTreeMap;
use std::fmt::Write;
use vela_vm::{Args, Host, Value, ValueRef};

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

type Callback = dyn Fn(Args<'_>) -> Result<Value, String>;

struct Export {
    call: Box<Callback>,
    result: &'static str,
}

#[derive(Default)]
pub struct Registry {
    modules: BTreeMap<String, BTreeMap<String, u32>>,
    exports: Vec<Export>,
}

pub struct Module<'a> {
    names: &'a mut BTreeMap<String, u32>,
    exports: &'a mut Vec<Export>,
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
            names: self.modules.entry(name.into()).or_default(),
            exports: &mut self.exports,
        }
    }

    /// The names of the registered modules.
    pub fn names(&self) -> Vec<String> {
        self.modules.keys().cloned().collect()
    }

    pub fn declaration(&self, name: &str) -> Option<String> {
        let exports = self.modules.get(name)?;
        let mut output = format!("declare module {} {{\n", quote(name));
        for (index, (name, &id)) in exports.iter().enumerate() {
            writeln!(
                output,
                "  function __vela_{index}(arg: string): {};",
                self.exports[id as usize].result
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

/// Decodes UTF-16 for a callback. Strings up to 256 UTF-8 bytes are decoded on the
/// stack. Returns `None` for lone surrogates.
fn with_utf8<R>(units: &[u16], f: impl FnOnce(&str) -> R) -> Option<R> {
    let mut buffer = [0u8; 256];
    let mut len = 0;
    for ch in char::decode_utf16(units.iter().copied()) {
        let ch = ch.ok()?;
        if len + ch.len_utf8() > buffer.len() {
            let owned = String::from_utf16(units).ok()?;
            return Some(f(&owned));
        }
        len += ch.encode_utf8(&mut buffer[len..]).len();
    }
    Some(f(std::str::from_utf8(&buffer[..len]).expect("valid UTF-8")))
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
        match self.names.entry(name) {
            std::collections::btree_map::Entry::Occupied(entry) => Err(RegistrationError(format!(
                "host export {} already registered",
                entry.key()
            ))),
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(self.exports.len() as u32);
                self.exports.push(Export {
                    result: R::TS_TYPE,
                    call: Box::new(move |args| {
                        let Some(ValueRef::String(units)) = args.get(0) else {
                            return Err("expected a string argument".into());
                        };
                        with_utf8(units, |value| callback(value).into_js())
                            .ok_or_else(|| "string contains a lone surrogate".into())
                    }),
                });
                Ok(())
            }
        }
    }
}

impl Host for Registry {
    fn resolve(&self, module: &str, export: &str) -> Option<u32> {
        self.modules.get(module)?.get(export).copied()
    }

    fn call(&self, id: u32, args: Args<'_>) -> Result<Value, String> {
        (self.exports[id as usize].call)(args)
    }
}
