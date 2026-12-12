//! Generators: `function*`, `yield`, `yield*`, the generator protocol (`next`, `return`,
//! `throw`) and what uses it (`for...of` closing on `break`, array patterns taking only
//! what they bind). Expected values come from Node 26. Every case runs with and without
//! type evidence, each with and without a garbage collection at every safe point: a
//! suspended generator's stack is reachable only through its object.

use std::path::{Path, PathBuf};
use vela::{Options, Rt, Value};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/generators")
        .join(name)
}

#[track_caller]
fn agree(name: &str, expected: &str) {
    for gc_stress in [false, true] {
        for use_type_evidence in [false, true] {
            let mut rt = Rt::new();
            rt.set_options(Options { use_type_evidence });
            rt.set_gc_stress(gc_stress);
            let got = rt.run(fixture(name)).map_err(|error| error.to_string());
            assert_eq!(
                got,
                Ok(Value::from(expected)),
                "typed {use_type_evidence}, gc stress {gc_stress}: {name}"
            );
        }
    }
}

#[test]
fn resumes_with_sent_values_and_finishes() {
    agree(
        "basics.js",
        "1,false,12,false,100,false,30,true,,true,42,true,finally,finally,0-1-2,0,1,2,0-1-2-after,boom,true,[object Generator],function,true",
    );
}

#[test]
fn return_throw_finally_and_delegation() {
    // `yield` inside expressions, `catch` and `finally` around `yield`, `return()` running
    // `finally` (which may yield), `yield*` passing `next`, `throw` and `return` through,
    // generator methods, closing on `break`, lazy bodies, prototypes, deep `yield*`.
    agree(
        "protocol.js",
        "11 | 1/9/11 | 4 | caught a | caught b | 7 | 2:false | cleanup | 9:true | over | inner got A | inner done | outer got ret | i1 | i2 | o | true | inner done | 5/true | inner done | thrown E | 1234 | 10,11,12 | closed | closed | 1 | default>called>body | 7 | TypeError: Generator is already running | true | 2 | ab | true | true | 0 | function | false | true | TypeError | bottom",
    );
}

#[test]
fn errors_and_built_ins_match_node() {
    // As Vela's other call errors, `new g()` describes the value where Node quotes the
    // source: "a function is not a constructor" for Node's "g is not a constructor".
    agree(
        "errors.js",
        "TypeError: Method [Generator].prototype.next called on incompatible receiver #<Object>\nTypeError: Method [Generator].prototype.return called on incompatible receiver 1\nTypeError: Generator is already running\nTypeError: Iterator result 1 is not an object\nTypeError: The iterator does not provide a 'throw' method.\nTypeError: a function is not a constructor\nTypeError: number 5 is not iterable (cannot read property Symbol(Symbol.iterator))\nlength,name,prototype\n0\nprototype,constructor\nconstructor,next,return,throw\n[object Generator]\n[object GeneratorFunction]\nGenerator\nGeneratorFunction\ntrue,false,true,true,false,false,next,1,return,g,0",
    );
}

#[test]
fn loops_and_patterns_close_iterators() {
    // `break` out of `for...of` and an array pattern call `return()`; methods are named.
    agree("closing.js", "m,g,return,closed,--,closed,1,closed,1");
}

#[test]
fn typed_bodies_fall_back_where_types_change() {
    // A typed generator body whose guards fail while it is suspended or after a resume:
    // a sent string, a parameter of another type, `yield*` and `return()` through `finally`.
    agree(
        "typed.ts",
        "0,0,2,6,0,0,3,NaN,NaN,NaN,0/NaN/NaN,3/4/5,//,fin0,fin10,1/2/11/12,fin0,99",
    );
}

#[test]
fn operands_survive_later_suspensions() {
    agree("suspend_operands.js", "7,NaN");
}
