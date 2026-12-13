// Finds the prelude's names when vela-front is built, so that no program start scans
// the prelude for them (see `prelude_global_names` in src/lib.rs).
use std::collections::BTreeSet;
use std::fmt::Write;

fn main() {
    let lib = std::fs::read_to_string("src/lib.rs").expect("src/lib.rs");
    // The prelude is the files `PRELUDE_SOURCE` concatenates, in its order.
    let start = lib.find("const PRELUDE_SOURCE: &str = concat!(").expect("PRELUDE_SOURCE in src/lib.rs");
    let end = start + lib[start..].find(");").expect("the end of PRELUDE_SOURCE");
    let mut prelude = String::new();
    for line in lib[start..end].lines() {
        let Some(path) = line.trim().strip_prefix("include_str!(\"").and_then(|rest| rest.strip_suffix("\"),")) else {
            continue;
        };
        let path = format!("src/{path}");
        prelude.push_str(&std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}")));
    }
    assert!(!prelude.is_empty(), "no files in PRELUDE_SOURCE");
    let (globals, methods) = scan_prelude(&prelude);
    let mut out = String::new();
    for (name, names) in [("PRELUDE_GLOBALS", &globals), ("PRELUDE_METHODS", &methods)] {
        let names: Vec<&String> = names.iter().collect();
        writeln!(out, "const {name}: &[&str] = &{names:?};").unwrap();
    }
    let dir = std::env::var("OUT_DIR").expect("OUT_DIR");
    std::fs::write(format!("{dir}/prelude_names.rs"), out).expect("prelude_names.rs");
    println!("cargo:rerun-if-changed=src/lib.rs");
    println!("cargo:rerun-if-changed=src/builtins");
}

/// The prelude's top-level classes and variables, and its classes' instance method names
/// (`declare`d ones too: methods the prelude installs another way, as `String#split`).
/// A line scan, not a parse: it relies on the prelude's formatting (declarations at column
/// 0, class members at two spaces); `scan_matches_parse` in src/lib.rs checks what it
/// finds against a parse.
fn scan_prelude(text: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    fn ident(text: &str) -> &str {
        let end = text
            .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
            .unwrap_or(text.len());
        &text[..end]
    }
    let (mut globals, mut methods) = (BTreeSet::new(), BTreeSet::new());
    let mut in_class = false;
    for line in text.lines() {
        if in_class {
            if line.starts_with('}') {
                in_class = false;
            } else if let Some(member) = line.strip_prefix("  ")
                && !member.starts_with(' ')
            {
                let mut rest = member;
                let declared = rest.starts_with("declare ");
                for word in ["declare ", "async ", "get ", "set "] {
                    if let Some(after) = rest.strip_prefix(word)
                        && !after.starts_with('(')
                    {
                        rest = after;
                    }
                }
                if rest.starts_with("static ") || rest.starts_with('#') {
                    continue;
                }
                let rest = rest.strip_prefix('*').unwrap_or(rest);
                let name = ident(rest);
                let after = rest[name.len()..].trim_start_matches('?');
                let method = after.starts_with('(') || after.starts_with('<');
                if !name.is_empty() && name != "constructor" && (method || (declared && after.starts_with(':'))) {
                    methods.insert(name.to_string());
                }
            }
            continue;
        }
        let line = line.strip_prefix("declare ").unwrap_or(line);
        if let Some(rest) = line.strip_prefix("class ").or_else(|| line.strip_prefix("abstract class ")) {
            globals.insert(ident(rest).to_string());
            in_class = !line.trim_end().ends_with('}');
        } else if let Some(rest) = ["const ", "let ", "var "].iter().find_map(|kw| line.strip_prefix(kw)) {
            let name = ident(rest);
            if !name.is_empty() {
                globals.insert(name.to_string());
            }
        }
    }
    (globals, methods)
}
