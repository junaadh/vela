//! Two jobs when Vela is built:
//!
//! - The prelude (the built-ins written in TypeScript), compiled and lowered now, as
//!   JavaScriptCore compiles its built-ins when it is built: `OUT_DIR/prelude.meta` (what
//!   programs compile against) and `OUT_DIR/prelude.base` (its bytecode), which the
//!   runtime embeds instead of compiling them at every start.
//! - Native addons (`.node` files) are shared libraries whose `napi_*` symbols are left
//!   for the program that loads them, as Node exports them. With the `napi` feature,
//!   Vela's executables export theirs (from `vela-napi`) the same way.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    precompile_prelude();
    if std::env::var_os("CARGO_FEATURE_NAPI").is_none() {
        return;
    }
    let flag = match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("macos" | "ios") => "-Wl,-export_dynamic",
        Ok("windows") => return,
        _ => "-Wl,--export-dynamic",
    };
    for kind in ["bins", "tests", "examples"] {
        println!("cargo:rustc-link-arg-{kind}={flag}");
    }
}

fn precompile_prelude() {
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let prelude = vela_front::Prelude::compile().unwrap_or_else(|error| panic!("the prelude compiles: {error}"));
    let module = prelude.module().expect("a compiled prelude has its functions").clone();
    let base = vela_vm::Base::new(module).unwrap_or_else(|error| panic!("the prelude lowers: {error}"));
    std::fs::write(out.join("prelude.meta"), prelude.to_bytes()).expect("OUT_DIR is writable");
    std::fs::write(out.join("prelude.base"), base.to_bytes()).expect("OUT_DIR is writable");
}
