//! ES modules across JavaScript, JavaScript with declaration files, and TypeScript.
//! `fixtures/modules/esm` is plain JavaScript whose expected output comes from Node
//! (`node main.mjs`, printing the same expression); `fixtures/modules/ts` mixes
//! TypeScript with JavaScript typed by a `.d.ts`.

use std::path::{Path, PathBuf};
use vela::{Options, Rt, Value};
use vela_ir::{Terminator, Type};

fn fixture(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/modules")
        .join(path)
}

fn run(path: &str, use_type_evidence: bool) -> Result<Value, String> {
    let mut rt = Rt::new();
    rt.set_options(Options { use_type_evidence });
    rt.run(fixture(path)).map_err(|error| error.to_string())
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

#[track_caller]
fn fails(path: &str, message: &str) {
    let error = run(path, true).unwrap_err();
    assert!(error.contains(message), "{error}");
}

#[test]
fn es_module_semantics_match_node() {
    // Live bindings, every export form, namespace objects, `export *` and `export * as`,
    // a cycle (with the TDZ inside it), evaluation order and read-only imports.
    agree(
        "esm/main.mjs",
        "0 | 1 | 1 | 1 | 2 | 2 | 2 | anon | default | 1 | default class | default | 12 | 42 | 42 | arrow,count,default,inc | Circle,answer,count,counterNs,increment,secret | function | true | true | ab | late | ReferenceError | counter,shapes,b,a,main | TypeError | TypeError |  | false | true | ",
    );
}

#[test]
fn namespace_objects_and_spread_over_getters_match_node() {
    // Exports read as writable, non-configurable data properties; `[object Module]`;
    // spread and rest over a namespace or any object with getters call them in order.
    agree(
        "namespace/main.mjs",
        "value=1,writable=true,enumerable=true,configurable=false | [object Module] | Module | 1 | Module | false | false | false | bump,count,name | 1 | 2 | function | 2 | bump,name | value=2,writable=true,enumerable=true,configurable=true | a,b,c,z | 1 | 1 | false | false | true",
    );
}

#[test]
fn typescript_imports_javascript_and_declarations() {
    // `./math.js` with `math.d.ts`, `./util.js` meaning `util.ts`, `./util`, a directory
    // index, a types-only module, `.mts` and `.mjs`. A call with other types than the
    // declaration says still works, through the generic path.
    agree("ts/main.ts", "3,5,10,4.5,1.0,1,6,legacy,ab");
}

#[test]
fn declarations_type_javascript() {
    // `math.d.ts` gives `math.js`'s `add`, which has a loop, number parameters: a typed
    // copy behind a guard.
    let ir = Rt::new().compile_file(fixture("ts/math.js")).unwrap();
    let add = ir
        .functions
        .iter()
        .find(|function| function.name.ends_with(":add") && !built_in(&function.name))
        .unwrap();
    assert!(add.blocks.iter().any(|block| {
        matches!(
            block.terminator,
            Terminator::Guard {
                ty: Type::Number,
                ..
            }
        )
    }));
}

/// A function of the prelude or of Node's library (units `L0`, `L1`, `L0n`, ...), not the
/// program's.
fn built_in(name: &str) -> bool {
    let unit = name.split(':').next().unwrap_or("");
    unit == "prelude" || unit.strip_prefix('L').is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
}

#[test]
fn jsdoc_types_javascript() {
    // `@param {number}` and `@param {string}` give typed copies behind guards, as a
    // `.d.ts` does; `{?number}` gives none, nor does a function without a loop, where a typed
    // copy would save nothing. The result is JavaScript's either way.
    agree("jsdoc.js", "3hi!2null9");
    let ir = Rt::new().compile_file(fixture("jsdoc.js")).unwrap();
    let guards = |display: &str| {
        let function = ir
            .functions
            .iter()
            .find(|function| !built_in(&function.name) && function.display == display)
            .unwrap();
        function
            .blocks
            .iter()
            .filter_map(|block| match block.terminator {
                Terminator::Guard { ty, .. } => Some(ty),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(guards("add").contains(&Type::Number));
    assert!(guards("shout").contains(&Type::String));
    assert!(guards("maybe").is_empty());
    assert!(guards("once").is_empty());
}

#[test]
fn imports_are_read_only() {
    agree("ts/assign_import.ts", "1.0:TypeError");
}

#[test]
fn module_errors() {
    fails("ts/value_from_types.ts", "has only type declarations");
    fails("ts/missing_export.ts", "has no export named 'nope'");
    fails("ts/missing_module.ts", "cannot find module './nowhere'");
}
