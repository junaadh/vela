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
