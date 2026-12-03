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
    assert!(run(write).unwrap_err().contains("invalid initialization or assignment"));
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
fn closures_share_the_cells_they_capture() {
    // `add` captures two cells, `bump` one of the same: bump's writes show in add.
    let source = "function f() { let a = 1; let b = 10; const add = () => a + b; const bump = () => { a = a + 1; }; bump(); bump(); return add(); } f();";
    assert_eq!(number(source), 13.0);
}
