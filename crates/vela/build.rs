//! Two jobs when Vela is built:
//!
//! - The prelude (the built-ins written in TypeScript), compiled and lowered now, as
//!   JavaScriptCore compiles its built-ins when it is built: `OUT_DIR/prelude.meta` (what
//!   programs compile against) and `OUT_DIR/prelude.base` (its bytecode), which the
//!   runtime embeds instead of compiling them at every start. With the `node` feature,
//!   Node's library too (`OUT_DIR/library.meta`), its bytecode with the prelude's.
//! - Native addons (`.node` files) are shared libraries whose `napi_*` symbols are left
//!   for the program that loads them, as Node exports them. With the `napi` feature,
//!   Vela's executables export theirs (from `vela-napi`) the same way: on macOS those of
//!   `exports.txt` and no others.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    precompile_prelude();
    println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") && chained_fixups() {
        // The kernel then fixes up the addresses of a page when it is first used, and not dyld
        // all 69,000 at every start.
        println!("cargo:rustc-link-arg-bins=-Wl,-fixup_chains");
    }
    if std::env::var_os("CARGO_FEATURE_NAPI").is_none() {
        return;
    }
    let flag = match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("macos" | "ios") => "-Wl,-export_dynamic".to_string(),
        Ok("windows") => return,
        _ => {
            // Theirs alone: an addon takes what is seen here before its own of the same name, as
            // of SQLite or zlib.
            let seen = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR")).join("seen");
            std::fs::write(&seen, "{ napi_*; node_api_*; uv_*; };\n").expect("OUT_DIR is writable");
            format!("-Wl,--dynamic-list={}", seen.display())
        }
    };
    // No names of functions that are not exported, which only a debugger or a profiler shows, and
    // are a seventh of the executable. VELA_KEEP_SYMBOLS=1 keeps them, to profile Vela by.
    println!("cargo:rerun-if-env-changed=VELA_KEEP_SYMBOLS");
    if std::env::var_os("VELA_KEEP_SYMBOLS").is_none() {
        println!("cargo:rustc-link-arg-bins=-Wl,-x");
    }
    println!("cargo:rerun-if-changed=exports.txt");
    let macos = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos");
    for kind in ["bins", "tests", "examples"] {
        // Exporting everything keeps all that no one calls, and its names.
        if macos && kind == "bins" {
            let folder = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
            println!("cargo:rustc-link-arg-bins=-Wl,-exported_symbols_list,{folder}/exports.txt");
        } else {
            println!("cargo:rustc-link-arg-{kind}={flag}");
        }
    }
}

/// Whether the oldest macOS the build is for reads chained fixups: 12 does. Not told, it is for
/// that one (the README says so).
fn chained_fixups() -> bool {
    let oldest = std::env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_default();
    oldest.split('.').next().and_then(|major| major.parse::<u32>().ok()).is_none_or(|major| major >= 12)
}

fn precompile_prelude() {
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let prelude = vela_front::Prelude::compile().unwrap_or_else(|error| panic!("the prelude compiles: {error}"));
    // The library compiles against this prelude, which it finds as the shared one.
    vela_front::Prelude::preset(&prelude.to_bytes());
    let mut module = prelude.module().expect("a compiled prelude has its functions").clone();
    let library = library();
    if let Some(library) = &library {
        let functions = library.module(&vela_front::LoaderConfig::default(), OPTIONS).expect("a compiled library has its functions");
        module.functions.extend(functions.functions.iter().cloned());
    }
    let base = vela_vm::Base::new(module).unwrap_or_else(|error| panic!("the prelude lowers: {error}"));
    std::fs::write(out.join("prelude.meta"), prelude.to_bytes()).expect("OUT_DIR is writable");
    std::fs::write(out.join("prelude.base"), base.to_bytes_beside(&library_texts())).expect("OUT_DIR is writable");
    let meta = library.map(|library| library.to_bytes()).unwrap_or_default();
    std::fs::write(out.join("library.meta"), meta).expect("OUT_DIR is writable");
}

/// The sources that are in Vela besides: its bytecode only names them.
fn library_texts() -> Vec<&'static vela_vm::Packed> {
    #[allow(unused_mut)]
    let mut texts = vec![vela_front::prelude_source()];
    #[cfg(feature = "node")]
    texts.extend(vela_node::SOURCES.iter().map(|(_, text)| text));
    texts
}

/// The options `Rt` compiles with by default: the library is compiled with them.
const OPTIONS: vela_front::Options = vela_front::Options { use_type_evidence: true };

/// Node's library, compiled from the sources `vela-node` gives a runtime, with what
/// `Rt` tells the compiler of its host modules.
#[cfg(feature = "node")]
fn library() -> Option<vela_front::Library> {
    let registry = vela_node::registry();
    let mut hosts = registry.names();
    let mut host_exports = registry.exports();
    #[cfg(feature = "napi")]
    {
        hosts.push("vela:addons".to_string());
        host_exports.insert("vela:addons".to_string(), ["load", "version", "setLibrary"].map(String::from).to_vec());
    }
    hosts.push("vela:eval".to_string());
    host_exports.insert(
        "vela:eval".to_string(),
        vela_front::EVAL_EXPORTS.map(String::from).to_vec(),
    );
    let loader = vela_front::LoaderConfig {
        hosts: Some(hosts),
        host_sources: registry.sources(),
        prelude_hosts: Some(registry.prelude_modules()),
        host_exports: Some(host_exports),
        ..Default::default()
    };
    let library = vela_front::Library::compile(&loader, OPTIONS).unwrap_or_else(|error| panic!("Node's library compiles: {error}"));
    Some(library)
}

#[cfg(not(feature = "node"))]
fn library() -> Option<vela_front::Library> {
    None
}
