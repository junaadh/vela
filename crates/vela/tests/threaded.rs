use vela::{Rt, Value};
use vela_ir::text;

const DOUBLE: &str = r#"
vela-ir 2
fn "double"
    block ^0 %0 value
        guard number %0 then ^1 %0 else ^2 %0
    block ^1 %1 number
        %2 = number_add %1 %1
        %3 = box %2
        return %3
    block ^2 %4 value
        %5 = js_add %4 %4
        return %5
end
"#;

#[test]
fn add_num_adds() {
    let program = vela::Program::new(text::parse(DOUBLE).unwrap()).unwrap();
    let result = Rt::new().call(&program, "double", &[Value::Number(2.5)]);
    assert_eq!(result.unwrap(), Value::Number(5.0));
}

#[test]
fn add_num_adds_a_string() {
    let program = vela::Program::new(text::parse(DOUBLE).unwrap()).unwrap();
    let result = Rt::new().call(&program, "double", &[Value::from("x")]);
    assert_eq!(result.unwrap(), Value::from("xx"));
}

#[test]
fn recursion_grows_the_register_file() {
    let source = "function down(n: number): number { if (n < 1) { return 0; } return 1 + down(n - 1); } down(200);";
    let result = vela::Rt::new()
        .run_source(std::path::Path::new("down.ts"), source)
        .unwrap();
    assert_eq!(result, vela::Value::Number(200.0));
}

fn run(source: &str) -> Result<Value, String> {
    vela::Rt::new()
        .run_source(std::path::Path::new("test.ts"), source)
        .map_err(|error| error.to_string())
}

#[test]
fn cells_hold_captured_locals() {
    let source = "function make() { let n = 0; const inc = () => { n = n + 1; return n; }; inc(); inc(); return inc(); } make();";
    assert_eq!(run(source).unwrap(), Value::Number(3.0));
}

#[test]
fn cells_respect_the_temporal_dead_zone() {
    let read = "function f() { const g = () => x; const r = g(); let x = 1; return r; } f();";
    assert!(run(read).unwrap_err().contains("before initialization"));
    let write = "function f() { const g = () => { x = 2; }; g(); let x = 1; return x; } f();";
    assert!(run(write).unwrap_err().contains("cannot access 'x' before initialization"));
}

fn number(source: &str) -> f64 {
    match run(source).unwrap() {
        Value::Number(n) => n,
        other => panic!("expected a number, got {other:?}"),
    }
}

#[test]
fn add_str_joins_typed_strings() {
    let source = r#"function f(a: string, b: string): string { return a + b; } f("ab", "cd");"#;
    assert_eq!(run(source).unwrap(), Value::from("abcd"));
}

#[test]
fn add_str_builds_a_string_in_a_loop() {
    let source = r#"
        function f(n: number): string {
            let s: string = "";
            let i: number = 0;
            while (i < n) { s = s + "ab"; i = i + 1; }
            return s;
        }
        f(4);"#;
    assert_eq!(run(source).unwrap(), Value::from("abababab"));
}

#[test]
fn neg_num_negates_a_typed_number() {
    assert_eq!(number("function f(x: number): number { return -x; } f(2.5);"), -2.5);
}

#[test]
fn neg_converts_to_a_number_first() {
    let neg = |arg: &str| number(&format!("function f(x) {{ return -x; }} f({arg});"));
    assert_eq!(neg("2.5"), -2.5);
    assert_eq!(neg(r#""3""#), -3.0);
    assert_eq!(neg("true"), -1.0);
    assert_eq!(neg("null"), -0.0);
    assert!(neg(r#""abc""#).is_nan());
}

#[test]
fn branch_takes_the_false_target_for_every_falsy_value() {
    // `br` jumps to the else block, which is not the next instruction.
    let pick = |arg: &str| number(&format!("function f(x) {{ if (x) {{ return 1; }} return 2; }} f({arg});"));
    for falsy in ["false", "null", "0", "-0", "0 / 0", r#""""#] {
        assert_eq!(pick(falsy), 2.0, "{falsy} should be falsy");
    }
    for truthy in ["true", "1", "-1", r#""0""#, r#"" ""#] {
        assert_eq!(pick(truthy), 1.0, "{truthy} should be truthy");
    }
}

#[test]
fn branch_loops_on_a_generic_condition() {
    let source = "function f(n) { let k = 0; while (n) { n = n - 1; k = k + 2; } return k; } f(5);";
    assert_eq!(number(source), 10.0);
}

#[test]
fn arith_converts_to_numbers_first() {
    let calc = |expr: &str| number(&format!("function f(a, b) {{ return {expr}; }} f(0, 0);"));
    assert_eq!(calc(r#""6" * 2"#), 12.0);
    assert_eq!(calc("true - 1"), 0.0);
    assert_eq!(calc(r#""8" / "2""#), 4.0);
    assert_eq!(calc(r#""5" - null"#), 5.0);
    assert!(calc("undefined * 2").is_nan());
    assert!(calc(r#""abc" - 1"#).is_nan());
}

#[test]
fn arith_slow_path_on_generic_operands() {
    // Operands arrive as arguments, so sub, mul and div see them only at run time.
    let op = |body: &str, a: &str, b: &str| number(&format!("function f(a, b) {{ return {body}; }} f({a}, {b});"));
    assert_eq!(op("a - b", r#""10""#, "4"), 6.0);
    assert_eq!(op("a * b", "true", r#""3""#), 3.0);
    assert_eq!(op("a / b", r#""9""#, r#""3""#), 3.0);
    assert!(op("a / b", r#""x""#, "1").is_nan());
}

#[test]
fn less_compares_strings_or_converts() {
    let less = |a: &str, b: &str| match run(&format!("function f(a, b) {{ return a < b; }} f({a}, {b});")).unwrap() {
        Value::Boolean(b) => b,
        other => panic!("expected a bool, got {other:?}"),
    };
    assert!(less(r#""a""#, r#""b""#));
    // Two strings compare by code unit: "10" < "9".
    assert!(less(r#""10""#, r#""9""#));
    // A string and a number compare as numbers.
    assert!(!less(r#""10""#, "9"));
    assert!(less("null", "1"));
    assert!(!less("undefined", "1"));
}

#[test]
fn loop_condition_converts_a_string_bound() {
    // `i < n` with a string `n` takes the slow path of the fused compare-and-jump.
    let source = r#"function f(n) { let i = 0; let k = 0; while (i < n) { k = k + 2; i = i + 1; } return k; } f("3");"#;
    assert_eq!(number(source), 6.0);
    let strings = r#"function f(a, b) { let k = 0; while (a < b) { k = k + 1; a = "z"; } return k; } f("a", "m");"#;
    assert_eq!(number(strings), 1.0);
}

#[test]
fn calls_fill_missing_arguments_with_undefined_and_drop_extras() {
    let missing = "function g(a, b) { return b; } function f() { return g(1); } f();";
    assert_eq!(run(missing).unwrap(), Value::Undefined);
    let extra = "function g(a) { return a; } function f() { return g(7, 8, 9); } f();";
    assert_eq!(number(extra), 7.0);
    // The same through `call.value`, with captures in the callee's frame.
    let closure = "function f() { let k = 10; const g = (a, b) => k + a + b; return g(1, 2) + g(3, 4, 5); } f();";
    assert_eq!(number(closure), 13.0 + 17.0);
    let closure_missing = "function f() { let k = 10; const g = (a, b) => b; k = k + 1; return g(1); } f();";
    assert_eq!(run(closure_missing).unwrap(), Value::Undefined);
}

#[test]
fn closures_made_in_a_loop_outgrow_the_heap() {
    // Thousands of cells, captures and closures: the fast handlers fill each `Vec` to
    // capacity and the slow ones grow it, many times over.
    let source = "
        function f(n) {
            let total = 0;
            let i = 0;
            while (i < n) {
                let a = i;
                let b = 2;
                const g = () => a * b;
                total = total + g();
                i = i + 1;
            }
            return total;
        }
        f(3000);";
    assert_eq!(number(source), (0..3000).map(|i| i as f64 * 2.0).sum::<f64>());
}

#[test]
fn guard_on_several_values_picks_typed_or_generic_code() {
    // Two typed parameters: one guard over both values on entry.
    let f = "function f(a: number, b: number): number { return a * b + a; }";
    assert_eq!(number(&format!("{f} f(3, 4);")), 15.0);
    // Either value of the wrong type takes the generic copy, with JS semantics.
    assert_eq!(number(&format!(r#"{f} f(3, "4");"#)), 15.0);
    // `a` stays a string: `12 + "3"` concatenates.
    assert_eq!(run(&format!(r#"{f} f("3", 4);"#)).unwrap(), Value::from("123"));
    assert!(number(&format!(r#"{f} f(3, "x");"#)).is_nan());
}

#[test]
fn closures_share_the_cells_they_capture() {
    // `add` captures two cells, `bump` one of the same: bump's writes show in add.
    let source = "function f() { let a = 1; let b = 10; const add = () => a + b; const bump = () => { a = a + 1; }; bump(); bump(); return add(); } f();";
    assert_eq!(number(source), 13.0);
}
