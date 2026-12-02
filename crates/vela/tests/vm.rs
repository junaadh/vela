use std::path::Path;
use vela::{Limits, Rt, Value};
use vela_ir::text;

#[test]
fn block_arguments_are_a_parallel_move() {
    // ^1 receives the entry parameters swapped, in the same registers: a move cycle.
    let source = r#"
vela-ir 2
fn "swap"
  block ^0 %0 value %1 value %2 value
    jump ^1 %1 %2 %0
  block ^1 %0 value %1 value %2 value
    %3 = js_sub %0 %1
    %4 = js_mul %3 %2
    return %4
end
"#;
    let module = text::parse(source).unwrap();
    let args = [10.0, 3.0, 2.0].map(Value::Number);
    let program = vela::Program::new(module).unwrap();
    // (3 - 2) * 10
    assert_eq!(
        Rt::new().call(&program, "swap", &args).unwrap(),
        Value::Number(10.0)
    );
}

#[test]
fn recursion_is_not_bounded_by_the_native_stack() {
    let source = "function down(n: number): number { if (n < 1) { return 0; } return 1 + down(n - 1); } down(5000);";
    let rt = Rt::new();
    assert_eq!(
        rt.run_source(Path::new("deep.ts"), source).unwrap(),
        Value::Number(5000.0)
    );
    let mut shallow = Rt::new();
    shallow.set_limits(Limits {
        call_depth: 100,
        ..Limits::default()
    });
    let error = shallow
        .run_source(Path::new("deep.ts"), source)
        .unwrap_err();
    assert!(error.to_string().contains("call depth"), "{error}");
}

#[test]
fn step_budget_stops_infinite_loops() {
    let mut rt = Rt::new();
    rt.set_limits(Limits {
        steps: 1_000,
        ..Limits::default()
    });
    let error = rt
        .run_source(
            Path::new("spin.js"),
            "let i = 0; while (true) { i = i + 1; }",
        )
        .unwrap_err();
    assert!(error.to_string().contains("step limit"), "{error}");
}

#[test]
fn strings_survive_heap_growth_and_compare_by_code_unit() {
    let source = r#"
function run(n: number) {
    let s = "";
    let i = 0;
    while (i < n) { s = s + "ab"; i = i + 1; }
    let t = s + "!";
    if (s < t) { return t; }
    return "wrong";
}
run(300);
"#;
    let Value::String(units) = Rt::new().run_source(Path::new("s.ts"), source).unwrap() else {
        panic!("expected a string");
    };
    assert_eq!(units.len(), 601);
    assert_eq!(units[600], u16::from(b'!'));
}

#[test]
fn reading_a_local_before_initialization_is_an_error() {
    let error = Rt::new()
        .run_source(
            Path::new("tdz.js"),
            "function f() { let y = x; let x = 1; return y; } f();",
        )
        .unwrap_err();
    assert!(
        error.to_string().contains("before initialization"),
        "{error}"
    );
}

#[test]
fn appending_in_place_does_not_change_earlier_strings() {
    let source = r#"
function run(n: number, s: string) {
    s = s + "!";
    let t = s;
    let i = 0;
    while (i < n) { s = s + "x"; i = i + 1; }
    return t + "|" + s;
}        
run(5, "Hello ");
"#;
    let result = Rt::new()
        .run_source(Path::new("append.ts"), source)
        .unwrap();
    assert_eq!(result, Value::from("Hello !|Hello !xxxxx"));
}
