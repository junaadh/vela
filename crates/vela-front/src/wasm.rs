//! A `.wasm` file as an ES module: its text, which has the library compile and instantiate the
//! file, imports what the file imports and exports what it exports.

use crate::modules::quote;

/// The library module the text calls.
pub(crate) const LIBRARY: &str = "node:internal/modules/esm/wasm";

/// Ends the specifier, and the query, of a module that is imported for its source.
pub(crate) const SOURCE: &str = "\0source";

/// What the first bytes of a WebAssembly module are.
const MAGIC: &[u8] = b"\0asm";

pub(crate) fn is_wasm(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

/// The module names a file imports from, each once, and what it exports.
#[derive(Default)]
struct Interface {
    imports: Vec<String>,
    exports: Vec<String>,
    /// It exports a global: a file that imports that takes the `WebAssembly.Global` itself.
    globals: bool,
    /// It uses names that are reserved, which the library refuses.
    reserved: bool,
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn byte(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    /// A LEB128 number, signed ones too where only their length matters.
    fn number(&mut self) -> Option<u64> {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let byte = self.byte()?;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }

    fn name(&mut self) -> Option<String> {
        let length = self.number()?;
        String::from_utf8(self.take(usize::try_from(length).ok()?)?.to_vec()).ok()
    }

    /// A value or reference type: a `ref` names its heap type.
    fn value_type(&mut self) -> Option<()> {
        if matches!(self.byte()?, 0x63 | 0x64) {
            self.number()?;
        }
        Some(())
    }

    /// The limits of a memory or table: a maximum and a page size may follow the minimum.
    fn limits(&mut self) -> Option<()> {
        let flags = self.byte()?;
        for present in [true, flags & 1 != 0, flags & 8 != 0] {
            if present {
                self.number()?;
            }
        }
        Some(())
    }
}

/// What `bytes` import and export; `None` for what is no module.
fn interface(bytes: &[u8]) -> Option<Interface> {
    const IMPORTS: u8 = 2;
    const EXPORTS: u8 = 7;
    const GLOBAL: u8 = 3;
    let mut found = Interface::default();
    let mut file = Reader(bytes.strip_prefix(MAGIC)?);
    file.take(4)?;
    while !file.0.is_empty() {
        let id = file.byte()?;
        let length = file.number()?;
        let mut section = Reader(file.take(usize::try_from(length).ok()?)?);
        if id != IMPORTS && id != EXPORTS {
            continue;
        }
        for _ in 0..section.number()? {
            let module = if id == IMPORTS { Some(section.name()?) } else { None };
            let name = section.name()?;
            let kind = section.byte()?;
            let Some(module) = module else {
                section.number()?;
                found.globals |= kind == GLOBAL;
                found.reserved |= reserved(&name);
                found.exports.push(name);
                continue;
            };
            match kind {
                0 => _ = section.number()?,
                1 => {
                    section.value_type()?;
                    section.limits()?;
                }
                2 => section.limits()?,
                GLOBAL => {
                    section.value_type()?;
                    section.byte()?;
                }
                4 => {
                    section.byte()?;
                    section.number()?;
                }
                _ => return None,
            }
            // The library has these.
            if module == "wasm:js-string" || module == "wasm:js/string-constants" {
                continue;
            }
            found.reserved |= reserved(&module) || reserved(&name);
            if !found.imports.contains(&module) {
                found.imports.push(module);
            }
        }
    }
    Some(found)
}

fn reserved(name: &str) -> bool {
    name.starts_with("wasm:") || name.starts_with("wasm-js:")
}

/// The text of the module that the file at `path`, known as `url`, is.
pub(crate) fn module(bytes: &[u8], path: &str, url: &str) -> String {
    let found = interface(bytes).filter(|found| !found.reserved);
    let Some(found) = found else {
        // The library says what is wrong with it.
        return source_module(path, url);
    };
    let mut text = format!("import {{ instantiate }} from {};\n", quote(LIBRARY));
    let mut imports = String::new();
    for (at, name) in found.imports.iter().enumerate() {
        text.push_str(&format!("import * as import{at} from {};\n", quote(name)));
        imports.push_str(&format!("[{}, import{at}], ", quote(name)));
    }
    if found.globals {
        text.push_str(&format!("import * as self from {};\n", quote(url)));
    }
    let own = if found.globals { "self" } else { "undefined" };
    let names = |each: fn(usize, &str) -> String| -> String { found.exports.iter().enumerate().map(|(at, name)| each(at, name)).collect() };
    text.push_str(&format!("const [{}] = instantiate({}, {}, [{imports}], {own});\n", names(|at, _| format!("export{at}, ")), quote(url), quote(path)));
    text.push_str(&format!("export {{ {}}};\n", names(|at, name| format!("export{at} as {}, ", quote(name)))));
    text
}

/// The text of the module whose default export is the `WebAssembly.Module` of the file.
pub(crate) fn source_module(path: &str, url: &str) -> String {
    format!("import {{ sourceOf }} from {};\nexport default sourceOf({}, {});\n", quote(LIBRARY), quote(url), quote(path))
}
