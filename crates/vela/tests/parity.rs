//! Behaviour found to differ from Node and fixed: each fixture's expected value is what
//! Node 26 prints for the same code (`fixtures/parity`), run with and without type
//! evidence.

use std::path::{Path, PathBuf};
use vela::{Options, Rt, Value};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/parity")
        .join(name)
}

#[track_caller]
fn agree(name: &str, expected: &str) {
    for use_type_evidence in [false, true] {
        let mut rt = Rt::new();
        rt.set_options(Options { use_type_evidence });
        let got = rt.run(fixture(name)).map_err(|error| error.to_string());
        assert_eq!(
            got,
            Ok(Value::from(expected)),
            "{name} (types: {use_type_evidence})"
        );
    }
}

#[test]
fn global_this_holds_the_built_ins_and_undeclared_names() {
    // Node also has web APIs (`fetch`, `crypto`, ...) that Vela does not.
    agree(
        "global_this.mjs",
        "object | true | function | true | 42 | number | undefined | 43 | ReferenceError: nope is not defined | ReferenceError | global+clearImmediate+setImmediate+clearInterval+clearTimeout+setInterval+setTimeout+queueMicrotask+answer | false | undefined | function",
    );
    agree("global_read.mjs", "from a string");
}

#[test]
fn for_of_closes_its_iterator_on_a_throw() {
    agree(
        "for_of_close.mjs",
        "a:return caught boom b:return caught first c:return e:return caught TypeError f:return g:return 6",
    );
}

#[test]
fn primitive_wrappers() {
    agree(
        "wrappers.mjs",
        "object object object 6 2 object object object true true b true Symbol.iterator [object BigInt] bigint true",
    );
    agree(
        "wrappers2.mjs",
        "true false [3,\"x\",false,2] [object Number][object String][object Symbol] 5.00fftrue TypeError {}{}{} 0,1 abcd 7 true 10 2",
    );
    agree("booleans.mjs", "true false true true undefined 1.0");
}

#[test]
fn array_pattern_defaults_run_between_steps() {
    agree(
        "pattern_defaults.mjs",
        "next0 defA next1 return 1,5 next0 next1 next2 next3 9,1 1,3 next0 next1 return 7,5 3 7 xb",
    );
}

#[test]
fn template_literals_convert_with_the_string_hint() {
    agree(
        "template_hint.mjs",
        "string default aTb1nullundefined1,2 V TypeError",
    );
}

#[test]
fn a_spread_inside_a_concatenation_keeps_the_typed_copy_valid() {
    // The spread's temporary write widened the left operand mid-expression.
    agree("spread_in_concat.ts", "1:2 2 3");
}

#[test]
fn dynamic_import_and_import_meta() {
    // Node rejects the last `import()` only if there is no such file: Vela, which loads
    // modules when it compiles, rejects every specifier it cannot see.
    agree(
        "dynamic/main.mjs",
        "start | after call | micro | dep runs | 1Ddefault,xtrue | via then | 3,undefined | ERR_MODULE_NOT_FOUND Cannot find module '/main.mjs | string | true | true | true | true | true | node:fs | node:fs | true | dirname,filename,main,resolve,url |  | true | Error",
    );
}

#[test]
fn a_module_run_on_demand_runs_its_imports_first() {
    agree("dynamic/require_entry.mjs", "leaf+mid");
    agree("dynamic/lazy_deps.mjs", "leaf+mid");
}

#[test]
fn a_top_level_await_waits_for_an_immediate() {
    agree("dynamic/immediate.mjs", "after an immediate");
}

#[test]
fn symbols_convert_through_symbol_prototype_to_primitive() {
    agree("symbol_primitive.mjs", "false,false,true,[Symbol.toPrimitive],1 | Symbol | [object Symbol] | true,true,false,false,false | TypeError | Symbol.prototype [ @@toPrimitive ] requires that 'this' be a Symbol | true");
}

#[test]
fn module_stack_frames_read_as_node_writes_them() {
    // An ES module's frames carry its URL and its top level shows no name; a CommonJS
    // module's code is `Object.<anonymous>` at its path, without Vela's wrappers.
    agree("stack/main.mjs", "    at f (URL:4:23) ;     at URL:6:9 |     at f (URL:4:23) ;     at arrow (URL:5:21) ;     at URL:6:25 |     at URL:6:45 |     at g (FILE:1:23) ;     at Object.<anonymous> (FILE:3:25) |     at Object.<anonymous> (FILE:3:50)");
}

#[test]
fn import_of_a_module_graph_that_awaits() {
    // Run as async module evaluation runs it: each module once, a failure remembered.
    agree(
        "dynamic/tla_main.mjs",
        "leaf start,leaf done,mid 42,fail start | 84 | 42 | RangeError: from a module | from a module | doubled",
    );
    agree("dynamic/tla_shared.mjs", "leaf start,leaf done,mid 42 | 42 | 84");
}

#[test]
fn import_of_a_specifier_pattern() {
    // The loader compiles every file the pattern can name; a string naming none of them
    // is Node's error for a module that is not there.
    agree("dynamic/pattern.mjs", "hello | bonjour | hallo | bonjour | hallo | true | ERR_MODULE_NOT_FOUND | xx.mjs");
}

#[test]
fn class_private_names_static_elements_and_computed_fields() {
    agree("class_features.mjs", "true false | TypeError Cannot read private member #x from an object whose class did not declare it | TypeError | 10,5,#double,function 7 | TypeError Private method '#m' is not writable | TypeError '#g' was defined without a setter | TypeError '#s' was defined without a getter | 12  12 4 | 2 true 0 {} 0 | t | TypeError Cannot initialize #tag twice on the same object | outer1 | 3 9 | 1 2 2 20 | k1,k2,k3,k4,s2,blk,s4,made,i1 | A5 A BA | a b c1 [sy] #p d e | 1 k0 | true Named undefined");
}

#[test]
fn classes_extend_functions_built_ins_and_null() {
    agree("class_extends.mjs", "hi3 true | b | 2 true true true | 2 1 true | TypeError Class extends value 3 is not a constructor or null | TypeError Class extends value does not have valid prototype property 3 | true 12 2 true false 3 [1,2,3] true 0,1,2 | false true | 20 1 | null object true");
}

#[test]
fn functions_convert_to_their_source_text() {
    agree("function_source.mjs", "function f(a, b) { return a + b; } | (x) => x * 2 | m(a) { return a; } | async am() {} | *gen() {} | get g() { return 1; } | [\"c\" + 1]() {} | class K { constructor(x) { this.x = x; } static s() { return 1; } get v() { return 2; } #p() {} } | s() { return 1; } | get v() { return 2; } | function max() { [native code] } | function () { [native code] } | function push() { [native code] } | string | true | true | TypeError | Function.prototype.toString requires that 'this' be a Function");
}

#[test]
fn tagged_templates_and_string_raw() {
    agree("tagged_templates.mjs", "{\"s\":[\"a\",\"b\",\"c\"],\"raw\":[\"a\",\"b\",\"c\"],\"v\":[1,\"x\"],\"frozen\":true,\"arr\":true} | {\"s\":[\"\\nA\"],\"raw\":[\"\\\\n\\\\u{41}\"],\"v\":[],\"frozen\":true,\"arr\":true} | C:\\path\\${1+1}\\n | x1y2z | {\"s\":[null],\"raw\":[\"bad \\\\unicode\"],\"v\":[],\"frozen\":true,\"arr\":true} | true | false | o-5 | in! | <p>HI THERE</p> | 0 | false");
}

#[test]
fn new_target_through_super_and_arrows() {
    agree("new_target.mjs", "true | function | false | undefined | true | true | A | B | C | C:C | abstract | true | false | true | true | true | function | true | true | function | true | true | function | D");
}

#[test]
fn reflect_operations() {
    agree("reflect.mjs", "a,g,s,hidden,Symbol(k) | true | 10 | 70 | true | 5 | false | true | 9 | false | false | true | false | false | true | true | false | false | 5 | t | 4 | Q | true | 3 | 0 | TypeError | Reflect.get called on non-object | TypeError | [object Reflect] | [object Reflect] | object");
}
