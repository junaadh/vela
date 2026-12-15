//! Embeds the ported modules: `lib/<name>.ts` is Node's built-in `node:<name>`.

use std::fmt::Write;
use std::path::{Path, PathBuf};

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            walk(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "ts")
            && !path.to_string_lossy().ends_with(".d.ts")
        {
            out.push(path);
        }
    }
}

fn main() {
    let lib = Path::new(env!("CARGO_MANIFEST_DIR")).join("lib");
    println!("cargo:rerun-if-changed={}", lib.display());
    let mut files = Vec::new();
    walk(&lib, &mut files);
    let mut table = String::from("&[\n");
    // Literal require calls let the precompiled library bind each public module lazily.
    let mut lookup = String::from("defineValue('getBuiltinModule', function getBuiltinModule(id: string) { let mod; switch (id) {");
    for path in &files {
        let name = path.strip_prefix(&lib).unwrap().with_extension("");
        let name = name.to_string_lossy().replace('\\', "/");
        // Public modules and every internal module. Node exposes `internal/*` with
        // `--expose-internals`; the suite asks for that flag and then requires the
        // module by the `internal/` id. Bootstrap itself is not a case: this switch
        // is concatenated into that file, and a require of it would recurse.
        if !name.starts_with("internal/bootstrap/")
        {
            writeln!(lookup, "case '{name}': case 'node:{name}': mod = require('node:{name}'); break;").unwrap();
        }
    }
    lookup.push_str("} return mod?.['module.exports'] ?? mod; });");
    for path in files {
        println!("cargo:rerun-if-changed={}", path.display());
        let name = path.strip_prefix(&lib).unwrap().with_extension("");
        let name = name.to_string_lossy().replace('\\', "/");
        if name == "internal/bootstrap/node" {
            writeln!(table, r#"    ("node:{name}", concat!(include_str!({:?}), "\n", {lookup:?})),"#, path.display().to_string()).unwrap();
            continue;
        }
        writeln!(table, "    (\"node:{name}\", include_str!({:?})),", path.display().to_string()).unwrap();
    }
    table.push(']');
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("sources.rs");
    std::fs::write(out, table).unwrap();
}
