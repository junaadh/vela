//! CommonJS: `require`, `module`, export detection for ES modules that import it,
//! `require` of ES modules and JSON. Every expected value is what Node prints for the same
//! fixture (`fixtures/commonjs`): Node 26 by default, and Node 22 where a test sets it.

use std::path::{Path, PathBuf};
use vela::{Options, Rt, TargetConfig, Value};

fn fixture(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/commonjs")
        .join(path)
}

fn run_with(path: &str, use_type_evidence: bool, node: Option<&str>) -> Result<Value, String> {
    let mut rt = Rt::new();
    rt.set_options(Options { use_type_evidence });
    if let Some(range) = node {
        let mut target = TargetConfig::new();
        target.node(range).unwrap();
        rt.set_target(target);
    }
    rt.run(fixture(path)).map_err(|error| error.to_string())
}

#[track_caller]
fn agree_on(path: &str, node: Option<&str>, expected: &str) {
    for typed in [false, true] {
        assert_eq!(
            run_with(path, typed, node),
            Ok(Value::from(expected)),
            "typed {typed}: {path}"
        );
    }
}

#[track_caller]
fn agree(path: &str, expected: &str) {
    agree_on(path, None, expected);
}

#[test]
fn require_module_and_exports() {
    // Caching, `module.exports` replaced, a top-level `return`, `MODULE_NOT_FOUND`,
    // `__filename`, `this` as `module.exports`; a .js file without a package type.
    agree(
        "basic/main.cjs",
        "true ; 2 ; 2 ; hi x ; 5 ; object ; 0 ; MODULE_NOT_FOUND:true ; main.cjs|basic ; false ; function ; true ; object",
    );
}

#[test]
fn require_cycles_see_partial_exports() {
    agree(
        "cycle/main.cjs",
        "a.loaded=false keys=loaded ; true ; a.loaded=false keys=loaded",
    );
}

#[test]
fn dynamic_require_of_es_modules_uses_the_same_facade() {
    // A computed `require` is not in the static link table. It still compiles the
    // module and links the facade: `__esModule` beside a default, the namespace when
    // there is no default, and a `'module.exports'` export as the value.
    agree(
        "interop/dyn.cjs",
        "__esModule,default,e ; true ; D ; E ; q ;  ; whole ; __esModule,default,tag ; true ; 7 ; box",
    );
}

#[test]
fn es_modules_and_commonjs_interoperate() {
    // Named imports of what Node's lexer finds, read as own properties once the module
    // ran (a throwing getter reads as undefined); `'module.exports'`, also through
    // `export *`; `require` of ES modules: `__esModule` added beside a default, the
    // namespace without one, a `'module.exports'` export as the value.
    agree(
        "interop/main.mjs",
        "N | F | 1 | default,fn,later,module.exports,named | true | true | default,helper,module.exports | a,b,c,default,module.exports,t |  | 2 |  |  | a,b,c,module.exports,t | __esModule,default,e ; true ; D ; E ; Module ; true ; q ;  ; whole ; __esModule,default ; own | undefined,true,true",
    );
}

#[test]
fn the_loader_matches_node() {
    // `module.id` "." for the entry, `require.main`, parents and children, JSON (own
    // `__proto__`, V8's error), `require.cache`, `require.resolve`, the require stack,
    // argument errors, and a module that threw loading again.
    agree(
        "loader/main.cjs",
        ". | true |  | dep.cjs,false,.,. | 1 | 2 | true | a,list,__proto__,b | 5 | true | 2 | SyntaxError | DIR/bad.json: Expected double-quoted property name in JSON at position 8 (line 1 column 9) | whole | true | true | data.json,dep.cjs,main.cjs,mexp.mjs | data.json,dep.cjs,mexp.mjs | id,path,exports,filename,loaded,children,paths | resolve,main,extensions,cache | function | true | true | Cannot find module './nope'\nRequire stack:\n- DIR/sub.cjs\n- DIR/main.cjs ; 2 | MODULE_NOT_FOUND | TypeError:ERR_INVALID_ARG_TYPE:The \"id\" argument must be of type string. Received type number (5) | TypeError:ERR_INVALID_ARG_VALUE:The argument 'id' must be a non-empty string. Received '' | TypeError:ERR_INVALID_ARG_TYPE:The \"id\" argument must be of type string. Received an instance of Object | TypeError:ERR_INVALID_ARG_TYPE:The \"id\" argument must be of type string. Received null | first | 4 | run 2 | 5 | run 3",
    );
}

#[test]
fn export_detection_follows_the_target_node() {
    let expected = |file: &str| {
        std::fs::read_to_string(fixture(file))
            .unwrap()
            .trim_end()
            .to_string()
    };
    agree("lexer/main.mjs", &expected("lexer/expected-node26.txt"));
    agree_on(
        "lexer/main.mjs",
        Some("22"),
        &expected("lexer/expected-node22.txt"),
    );
}

#[test]
fn package_json_picks_the_node_version() {
    // `"vela": { "node": "22" }`: Node 22's lexer takes `get h() {}` as an export `get`,
    // and its CommonJS namespaces have no `'module.exports'`.
    agree("target/main.mjs", "default,get");
    let error = run_with("badrange/main.cjs", true, None).unwrap_err();
    assert!(
        error.contains("`^16` allows no Node version Vela follows"),
        "{error}"
    );
}

#[test]
fn require_of_an_es_module_throws_before_node_22_12() {
    agree_on(
        "old/main.cjs",
        Some("22.11"),
        "ERR_REQUIRE_ESM | require() of ES Module DIR/esm.mjs from DIR/main.cjs not supported.\nInstead change the require of DIR/esm.mjs to a dynamic import() which is available in all CommonJS modules.",
    );
}

#[test]
fn importing_json_needs_an_attribute() {
    let error = run_with("import_json/main.mjs", true, None).unwrap_err();
    assert!(
        error.contains("importing it needs `with { type: \"json\" }`"),
        "{error}"
    );
}
