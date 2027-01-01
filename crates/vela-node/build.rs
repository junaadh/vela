//! Embeds the ported modules: `lib/<name>.ts` is Node's built-in `node:<name>`,
//! `own/<name>.ts` is `vela:<name>`, Vela's own for programs, and `vela/<name>.ts` is `vela:node/<name>`, Vela's own TypeScript side of the host
//! (stand-ins for Node's C++ bindings) that only the built-ins import.

use std::fmt::Write;
use std::path::{Path, PathBuf};

#[path = "../vela-host/src/facts.rs"]
mod facts;
mod types;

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
    let host = Path::new(env!("CARGO_MANIFEST_DIR")).join("vela");
    println!("cargo:rerun-if-changed={}", host.display());
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("own");
    println!("cargo:rerun-if-changed={}", own.display());
    let mut files = Vec::new();
    // Before `files` is gathered: what editors are told of Vela's own modules.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    println!("cargo:rerun-if-changed=types.rs");
    println!("cargo:rerun-if-changed=typings/vela.d.ts");
    let declared = types::declarations(root);
    walk(&own, &mut files);
    walk(&lib, &mut files);
    walk(&host, &mut files);
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let mut table = format!("pub static SOURCES: [(&str, vela_vm::Packed); {}] = [\n", files.len() + 1);
    let mut known = String::from("&[\n");
    // The CommonJS loader is the compiler's: every module it links shares it.
    let loader = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vela-front/src/commonjs/loader.ts");
    println!("cargo:rerun-if-changed={}", loader.display());
    // A module's id: `node:<name>` or `vela:node/<name>`.
    let named = |path: &Path| {
        if *path == loader {
            return String::from("node:internal/modules/cjs/loader");
        }
        let bases = [("vela:node/", &host), ("vela:", &own), ("node:", &lib)];
        let (prefix, base) = bases.into_iter().find(|(_, base)| path.starts_with(base)).unwrap();
        format!("{prefix}{}", path.strip_prefix(base).unwrap().with_extension("").to_string_lossy().replace('\\', "/"))
    };
    files.push(loader.clone());
    files.sort_by_key(|path| named(path));
    // Literal require calls let the precompiled library bind each public module lazily.
    // A table by id, so finding one is one property read.
    let mut lookup = String::from("const builtinLoaders: Record<string, (() => Record<string, unknown>) | undefined> = { __proto__: null,");
    for path in &files {
        // Vela's host side is not Node's: no `require` reaches it.
        let Some(name) = named(path).strip_prefix("node:").map(str::to_string) else {
            continue;
        };
        // Public modules and every internal module. Node exposes `internal/*` with
        // `--expose-internals`; the suite asks for that flag and then requires the
        // module by the `internal/` id. Bootstrap itself is not in it: this table
        // is concatenated into that file, and a require of it would recurse.
        if !name.starts_with("internal/bootstrap/")
        {
            writeln!(lookup, "'{name}': () => require('node:{name}'),").unwrap();
        }
    }
    // Vela's own, by their whole name.
    for name in files.iter().filter(|path| path.starts_with(&own)).map(|path| named(path)) {
        writeln!(lookup, "'{name}': () => require('{name}'),").unwrap();
    }
    lookup.push_str(
        "}; defineValue('getBuiltinModule', function getBuiltinModule(id: string): unknown { \
         if (typeof id !== 'string') { const { codes } = require('node:internal/errors'); throw new codes.ERR_INVALID_ARG_TYPE('id', 'string', id); } \
         const key = id.startsWith('node:') ? id.slice(5) : id; \
         if (key === id && BuiltinModule.getSchemeOnlyModuleNames().includes(id)) return undefined; \
         if (key.startsWith('internal/') && !getOptionValue('--expose-internals')) return undefined; \
         if (BuiltinModule.isWithheld(key)) return undefined; \
         const mod = builtinLoaders[key]?.(); \
         return (key.startsWith('internal/') ? mod?.['module.exports'] : mod?.default) ?? mod; });",
    );
    // The bootstrap's last step, once the table is there: Node's main mode (the REPL).
    lookup.push_str("\nstartMain();\n");
    for (at, path) in files.into_iter().enumerate() {
        println!("cargo:rerun-if-changed={}", path.display());
        let name = named(&path);
        let mut text = std::fs::read_to_string(&path).unwrap();
        // What a module does last: the bootstrap starts the program, others are listed as loaded
        // (Node's `compileForInternalLoader`).
        let last = if name == "node:internal/bootstrap/node" {
            lookup.clone()
        } else if let Some(id) = name.strip_prefix("node:") {
            format!("internalBinding('builtins').loaded('{id}');\n")
        } else {
            String::new()
        };
        text = format!("{text}\n{last}");
        writeln!(known, "    {:?},", facts::SourceFacts::of(&text)).unwrap();
        // Few programs read one, and together they are 7 MB.
        let packed = out.join(format!("{at}.zst"));
        std::fs::write(&packed, vela_sys::compress::zstd::pack(text.as_bytes()).unwrap()).unwrap();
        writeln!(table, r#"    ("{name}", vela_vm::Packed::new(include_bytes!({packed:?}), {}, vela_sys::compress::zstd::unpack)),"#, text.len()).unwrap();
    }
    table.push_str("];\n");
    known.push(']');
    std::fs::write(out.join("sources.rs"), table).unwrap();
    std::fs::write(out.join("vela.d.ts"), declared).unwrap();
    std::fs::write(out.join("facts.rs"), known).unwrap();
}
