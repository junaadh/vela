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
fn steps_are_counted_exactly_across_helpings() {
    // The budget is handed out 65536 steps at a time. Twice the work must cost exactly
    // twice the steps, wherever a helping runs out: at a loop's jump or at a call.
    let needed = |n: u32| {
        let source = format!("const f = x => x; let t = 0; for (let i = 0; i < {n}; i++) {{ t = f(t) + 1; }} t;");
        let runs = |steps: u64| {
            let mut rt = Rt::new();
            rt.set_limits(Limits { steps, ..Limits::default() });
            rt.run_source(Path::new("steps.js"), &source).is_ok()
        };
        let (mut low, mut high) = (0, 1_000_000);
        while high - low > 1 {
            let middle = (low + high) / 2;
            if runs(middle) { high = middle } else { low = middle }
        }
        high
    };
    let (once, twice, thrice) = (needed(40_000), needed(80_000), needed(120_000));
    assert_eq!(twice - once, 80_000);
    assert_eq!(thrice - twice, 80_000);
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

/// The 8-byte encoding's limits (ledger §12): `i16` branch offsets and `u16` slots.
/// Past them a program fails to load, with an error, instead of running wrong code.
/// Written as IR: TypeScript this large takes the frontend seconds to compile.
#[test]
fn programs_past_the_encoding_limits_fail_to_load() {
    // `branch` falls through into a block of `adds` instructions and jumps over it on
    // false, so its offset is about `adds`. Each add is one register, under 65,536.
    let far = |adds: usize| {
        // Registers are local to a block: `x` reaches the others as a block parameter.
        let mut ir = String::from("vela-ir 2\nfn \"far\"\n    block ^0 %0 value\n        %1 = truthy %0\n        branch %1 ^1 %0 else ^2 %0\n    block ^1 %2 value\n        %3 = js_add %2 %2\n");
        for i in 4..adds + 3 {
            ir.push_str(&format!("        %{i} = js_add %{} %2\n", i - 1));
        }
        ir.push_str(&format!("        return %{}\n    block ^2 %{} value\n        return %{}\nend\n", adds + 2, adds + 3, adds + 3));
        vela::Program::new(vela_ir::text::parse(&ir).unwrap())
    };
    let error = far(33_000).err().expect("too far to branch").to_string();
    assert!(error.contains("too large for a branch offset"), "{error}");
    // Just under the limit still loads and runs: 1 + 1 + 1 + ...
    let program = far(30_000).unwrap();
    let result = Rt::new().call(&program, "far", &[Value::Number(1.0)]).unwrap();
    assert_eq!(result, Value::Number(30_001.0));

    // A frame of more than 65,536 registers.
    let wide = "vela-ir 2\nfn \"wide\" locals 70000 captures 0\n    block ^0\n        %0 = undefined\n        return %0\nend\n";
    let error = vela::Program::new(vela_ir::text::parse(wide).unwrap())
        .err()
        .expect("too many registers")
        .to_string();
    assert!(error.contains("65,536 registers"), "{error}");
}

#[test]
fn object_ops_round_trip_through_the_text_format() {
    let source = r#"
vela-ir 2
fn "objects"
  block ^0 %0 value
    %1 = new_object
    %2 = string "a b"
    %3 = set_prop %1 "a b" %0
    %4 = number 7
    %5 = set_index %1 %4 %0
    %6 = get_prop %1 "a b"
    %7 = get_index %1 %4
    %8 = has_prop %2 %1
    %9 = js_add %6 %7
    %10 = js_add %9 %8
    return %10
end
"#;
    let module = text::parse(source).unwrap();
    assert_eq!(text::parse(&text::print(&module)).unwrap(), module);
    let program = vela::Program::new(module).unwrap();
    // 20 + 20 + true
    assert_eq!(
        Rt::new()
            .call(&program, "objects", &[Value::Number(20.0)])
            .unwrap(),
        Value::Number(41.0)
    );
}

#[test]
fn array_ops_round_trip_through_the_text_format() {
    let source = r#"
vela-ir 2
fn "arrays"
  block ^0 %0 value
    %1 = new_array %0 %0
    %2 = call_method %1 "push" %0
    %3 = iter_len %1
    %4 = js_add %2 %3
    return %4
end
"#;
    let module = text::parse(source).unwrap();
    assert_eq!(text::parse(&text::print(&module)).unwrap(), module);
    let program = vela::Program::new(module).unwrap();
    // push returns 3, then the length is 3
    assert_eq!(
        Rt::new()
            .call(&program, "arrays", &[Value::Number(1.0)])
            .unwrap(),
        Value::Number(6.0)
    );
}

#[test]
fn register_numbers_may_have_gaps_but_not_any_size() {
    let source = |reg: &str, block: &str| {
        format!(
            "\nvela-ir 2\nfn \"f\"\n  block ^0 %0 value\n    jump ^{block} %0\n  block ^{block} %{reg} value\n    %7 = js_add %{reg} %{reg}\n    return %7\nend\n"
        )
    };
    let program = vela::Program::new(text::parse(&source("90000", "5000")).unwrap()).unwrap();
    assert_eq!(Rt::new().call(&program, "f", &[Value::Number(2.0)]).unwrap(), Value::Number(4.0));
    // Tables are indexed by them: these would take gigabytes.
    for (reg, block) in [("4000000000", "1"), ("1", "4000000000")] {
        let Err(error) = vela::Program::new(text::parse(&source(reg, block)).unwrap()) else {
            panic!("%{reg} ^{block} was accepted");
        };
        assert!(error.to_string().contains("must be below"), "{error}");
    }
}
