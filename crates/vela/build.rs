//! Native addons (`.node` files) are shared libraries whose `napi_*` symbols are left for
//! the program that loads them, as Node exports them. With the `napi` feature, Vela's
//! executables export theirs (from `vela-napi`) the same way.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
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
