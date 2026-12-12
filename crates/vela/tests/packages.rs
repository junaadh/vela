//! Packages from `node_modules` as Node resolves them: `exports` (conditions,
//! patterns, `null`, fallbacks), `imports`, a package's own name, `main`, `import`
//! and `require` each with their own rules, symbolic links (pnpm), and Node's errors.
//! Every expected value is Node 26's output for the same fixture
//! (`fixtures/packages`), with the fixture's directory written `DIR`.

use std::path::{Path, PathBuf};
use vela::{LoaderConfig, Options, Rt, Value};

fn fixture(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/packages")
        .join(path)
}

fn run(path: &str, use_type_evidence: bool) -> Result<Value, String> {
    run_with(path, use_type_evidence, LoaderConfig::default())
}

fn run_with(path: &str, use_type_evidence: bool, loader: LoaderConfig) -> Result<Value, String> {
    let mut rt = Rt::new();
    rt.set_options(Options { use_type_evidence });
    rt.set_loader(loader);
    let dir = fixture("").display().to_string();
    let dir = dir.trim_end_matches('/');
    let replace = |text: String| text.replace(dir, "DIR");
    match rt.run(fixture(path)) {
        Ok(Value::String(text)) => Ok(Value::from(
            replace(String::from_utf16_lossy(&text)).as_str(),
        )),
        Ok(value) => Ok(value),
        Err(error) => Err(replace(vela::diagnostic::render(
            error.as_ref(),
            vela::diagnostic::Style { color: false },
        ))),
    }
}

#[track_caller]
fn agree(path: &str, expected: &str) {
    for typed in [false, true] {
        assert_eq!(
            run(path, typed),
            Ok(Value::from(expected)),
            "typed {typed}: {path}"
        );
    }
}

#[test]
fn imports_and_requires_resolve_as_node_does() {
    agree(
        "main.mjs",
        "plain main | dep@2 | extra | import | a | fallback | esm default | esm named | true | self | dep | plain main | 1 | node import | require | node default | true | extra | extra | ERR_PACKAGE_PATH_NOT_EXPORTED: Package subpath './features/private/x.js' is not defined by \"exports\" in DIR/node_modules/dual/package.json | ERR_PACKAGE_PATH_NOT_EXPORTED: Package subpath './missing' is not defined by \"exports\" in DIR/node_modules/dual/package.json | MODULE_NOT_FOUND: Cannot find module 'nope' | esm named | ok | MODULE_NOT_FOUND: Cannot find module 'plain/nofile' | DIR/node_modules/dual/cjs/index.cjs",
    );
}

#[test]
fn require_throws_nodes_resolution_errors() {
    agree(
        "errors-main.mjs",
        "TypeError ERR_PACKAGE_IMPORT_NOT_DEFINED: Package import specifier \"#nope\" is not defined in package DIR/package.json imported from DIR/errors.cjs | TypeError [ERR_PACKAGE_IMPORT_NOT_DEFINED]: Package import specifier \"#nope\" is not defined in package DIR/package.json imported from DIR/errors.cjs\nError MODULE_NOT_FOUND: Cannot find module 'DIR/node_modules/broken/gone.js' | Error: Cannot find module 'DIR/node_modules/broken/gone.js'\nError ERR_INVALID_PACKAGE_TARGET: Invalid \"exports\" target \"bad-target\" defined for './bad' in the package config DIR/node_modules/broken/package.json; targets must start with \"./\" | Error [ERR_INVALID_PACKAGE_TARGET]: Invalid \"exports\" target \"bad-target\" defined for './bad' in the package config DIR/node_modules/broken/package.json; targets must start with \"./\"\nError ERR_INVALID_PACKAGE_TARGET: Invalid \"exports\" target \"./../x.js\" defined for './up' in the package config DIR/node_modules/broken/package.json | Error [ERR_INVALID_PACKAGE_TARGET]: Invalid \"exports\" target \"./../x.js\" defined for './up' in the package config DIR/node_modules/broken/package.json\nError MODULE_NOT_FOUND: Cannot find module '@bad'\nRequire stack:\n- DIR/errors.cjs | Error: Cannot find module '@bad'\nError ERR_PACKAGE_PATH_NOT_EXPORTED: Package subpath './missing' is not defined by \"exports\" in DIR/node_modules/dual/package.json | Error [ERR_PACKAGE_PATH_NOT_EXPORTED]: Package subpath './missing' is not defined by \"exports\" in DIR/node_modules/dual/package.json",
    );
}

#[test]
fn symbolic_links_resolve_to_one_module() {
    // pnpm: `node_modules/linked` and `node_modules/alias` link to one directory, whose
    // own dependencies sit beside it.
    agree("links.mjs", "pnpm sibling | true | 1");
}

#[test]
fn imports_fail_to_compile_with_nodes_errors() {
    for (file, expected) in [
        (
            "e_private",
            "Package subpath './features/private/x.js' is not defined by \"exports\" in DIR/node_modules/dual/package.json imported from DIR/errs/e_private.mjs [ERR_PACKAGE_PATH_NOT_EXPORTED]",
        ),
        (
            "e_missing",
            "Package subpath './missing' is not defined by \"exports\" in DIR/node_modules/dual/package.json imported from DIR/errs/e_missing.mjs [ERR_PACKAGE_PATH_NOT_EXPORTED]",
        ),
        (
            "e_nope",
            "Cannot find package 'nope-pkg-xyz' imported from DIR/errs/e_nope.mjs [ERR_MODULE_NOT_FOUND]",
        ),
        (
            "e_noext",
            "Cannot find module 'DIR/node_modules/plain/lib/extra' imported from DIR/errs/e_noext.mjs [ERR_MODULE_NOT_FOUND]",
        ),
        (
            "e_dir",
            "Directory import 'DIR/node_modules/plain/lib' is not supported resolving ES modules imported from DIR/errs/e_dir.mjs [ERR_UNSUPPORTED_DIR_IMPORT]",
        ),
        (
            "e_hash",
            "Package import specifier \"#nope\" is not defined in package DIR/package.json imported from DIR/errs/e_hash.mjs [ERR_PACKAGE_IMPORT_NOT_DEFINED]",
        ),
        (
            "e_gone",
            "Cannot find module 'DIR/node_modules/broken/gone.js' imported from DIR/errs/e_gone.mjs [ERR_MODULE_NOT_FOUND]",
        ),
        (
            "e_bad",
            "Invalid \"exports\" target \"bad-target\" defined for './bad' in the package config DIR/node_modules/broken/package.json imported from DIR/errs/e_bad.mjs; targets must start with \"./\" [ERR_INVALID_PACKAGE_TARGET]",
        ),
        (
            "e_up",
            "Invalid \"exports\" target \"./../x.js\" defined for './up' in the package config DIR/node_modules/broken/package.json imported from DIR/errs/e_up.mjs [ERR_INVALID_PACKAGE_TARGET]",
        ),
        (
            "e_scope",
            "Invalid module \"@bad\" is not a valid package name imported from DIR/errs/e_scope.mjs [ERR_INVALID_MODULE_SPECIFIER]",
        ),
    ] {
        let error = run(&format!("errs/{file}.mjs"), true).unwrap_err();
        assert!(error.contains(expected), "{file}: {error}");
    }
}

#[test]
fn conditions_add_to_nodes() {
    agree("cond.mjs", "default");
    let loader = LoaderConfig {
        conditions: vec!["custom".into()],
        ..LoaderConfig::default()
    };
    assert_eq!(
        run_with("cond.mjs", true, loader),
        Ok(Value::from("custom"))
    );
}

#[test]
fn preserved_symlinks_keep_the_linked_path() {
    // Found at `node_modules/linked`, the package no longer sees its pnpm siblings, as
    // in Node with `--preserve-symlinks`.
    let loader = LoaderConfig {
        preserve_symlinks: true,
        ..LoaderConfig::default()
    };
    let error = run_with("links.mjs", true, loader).unwrap_err();
    assert!(error.contains("Cannot find module 'inner'"), "{error}");
}

/// Node refuses TypeScript under `node_modules`
/// (`ERR_UNSUPPORTED_NODE_MODULES_TYPE_STRIPPING`); Vela runs it.
#[test]
fn typescript_in_packages_runs() {
    agree("ts.mjs", "42");
}

#[test]
fn import_errors_say_what_to_do() {
    for (file, help) in [
        (
            "e_private",
            "'dual' exports 'dual', 'dual/features/*.js', 'dual/fallback', 'dual/package.json'",
        ),
        (
            "e_noext",
            "extension included: DIR/node_modules/plain/lib/extra.js",
        ),
        (
            "e_dir",
            "extension included: DIR/node_modules/plain/lib/index.js",
        ),
        ("e_hash", "defines `#dep`, `#ext`, `#pat/*`"),
        ("e_nope", "install it (`npm install nope-pkg-xyz`)"),
    ] {
        let error = run(&format!("errs/{file}.mjs"), true).unwrap_err();
        assert!(error.contains(help), "{file}: {error}");
    }
}
