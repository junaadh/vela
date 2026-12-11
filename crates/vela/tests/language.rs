//! Operators and statements beyond the first subset: comparisons, equality, `%`,
//! `&&`/`||`/`??`, `?:`, `typeof`, `!`, updates, compound assignment, `for`,
//! `do...while`, `switch`, `break` and `continue`, the comma operator. Expected values
//! come from Node. docs/language.md lists what is supported and what isn't.

use std::path::Path;
use vela::{Options, Rt, Value};

fn run(source: &str, use_type_evidence: bool) -> Result<Value, String> {
    let mut rt = Rt::new();
    rt.set_options(Options { use_type_evidence });
    rt.run_source(Path::new("case.ts"), source)
        .map_err(|error| error.to_string())
}

/// Runs with and without type evidence and checks both against `expected`.
#[track_caller]
fn agree(source: &str, expected: &str) {
    let expected = Value::from(expected);
    assert_eq!(run(source, false), Ok(expected.clone()), "generic: {source}");
    assert_eq!(run(source, true), Ok(expected), "typed: {source}");
}

#[track_caller]
fn rejects(source: &str, message: &str) {
    let error = run(source, true).unwrap_err();
    assert!(error.contains(message), "{error}");
}

/// Relational and equality operators on numbers, strings, `null`, `undefined`, booleans, NaN and -0.
#[test]
fn comparisons_follow_javascript_conversions() {
    agree(
        r#"
        function f(a, b) { return "" + (a < b) + (a > b) + (a <= b) + (a >= b) + (a == b) + (a != b) + (a === b) + (a !== b); }
        function run() { return f(1, 2) + "|" + f(2, 2) + "|" + f("a", "b") + "|" + f("10", 9) + "|" + f(NaNv(), 1) + "|" + f(null, undefined) + "|" + f(null, 0) + "|" + f(true, 1) + "|" + f("1", true) + "|" + f(undefined, undefined) + "|" + f(0, -0) + "|" + f("", 0); }
        function NaNv() { return 0 / 0; }
        run();
    "#,
        "truefalsetruefalsefalsetruefalsetrue|falsefalsetruetruetruefalsetruefalse|truefalsetruefalsefalsetruefalsetrue|falsetruefalsetruefalsetruefalsetrue|falsefalsefalsefalsefalsetruefalsetrue|falsefalsefalsefalsetruefalsefalsetrue|falsefalsetruetruefalsetruefalsetrue|falsefalsetruetruetruefalsefalsetrue|falsefalsetruetruetruefalsefalsetrue|falsefalsefalsefalsetruefalsetruefalse|falsefalsetruetruetruefalsetruefalse|falsefalsetruetruetruefalsefalsetrue",
    );
}

#[test]
fn remainder_keeps_the_sign_of_the_dividend() {
    agree(
        r#"
        function run() { return "" + (7 % 3) + "," + (-7 % 3) + "," + (7 % -3) + "," + (5.5 % 2) + "," + (1 % 0) + "," + ("9" % 4) + "," + (1 / (-1 % 1)); }
        run();
    "#,
        "1,-1,1,1.5,NaN,1,-Infinity",
    );
}

/// `&&`, `||` and `??` return an operand and evaluate the right side only when needed.
#[test]
fn logical_operators_short_circuit() {
    agree(
        r#"
        function t(x) { return x; }
        function run() {
          let n = 0;
          const bump = () => { n = n + 1; return n; };
          const a = 0 && bump();
          const b = 1 && bump();
          const c = 0 || bump();
          const d = 5 || bump();
          const e = null ?? bump();
          const f = 0 ?? bump();
          const g = undefined ?? "u";
          return "" + a + "," + b + "," + c + "," + d + "," + e + "," + f + "," + g + "," + n + "," + !0 + !"" + !"x" + !!1;
        }
        run();
    "#,
        "0,1,2,5,3,0,u,3,truetruefalsetrue",
    );
}

#[test]
fn conditional_expressions_nest() {
    agree(
        r#"
        function pick(x) { return x > 10 ? "big" : x > 5 ? "mid" : "small"; }
        function run() { let s = pick(20) + pick(7) + pick(1); let k = 0; const v = (k = 3) > 2 ? k + 1 : k - 1; return s + v + k; }
        run();
    "#,
        "bigmidsmall43",
    );
}

#[test]
fn typeof_names_each_type() {
    agree(
        r#"
        function f() {}
        function run() { return typeof 1 + typeof "s" + typeof true + typeof undefined + typeof null + typeof f + typeof (() => 1) + typeof typeof 1; }
        run();
    "#,
        "numberstringbooleanundefinedobjectfunctionfunctionstring",
    );
}

/// `++`/`--` convert to a number first; `+=` on a string concatenates.
#[test]
fn updates_and_compound_assignments() {
    agree(
        r#"
        function run() {
          let i = 0; let s = "";
          s = s + i++; s = s + i; s = s + ++i; s = s + i--; s = s + --i;
          let x = "5"; const y = x++; s = s + "|" + y + "," + x + "," + typeof y;
          let z = 10; z += 5; z -= 3; z *= 2; z /= 4; z %= 4; s = s + "|" + z;
          let t = "a"; t += 1; t += true; s = s + "|" + t;
          let u = +"3" + +true + +"" + -"2"; s = s + "|" + u;
          return s;
        }
        run();
    "#,
        "01220|5,6,number|2|a1true|2",
    );
}

/// `for`, `do...while`, `while (true)`, nested loops, and `break`/`continue` in each.
#[test]
fn loops_break_and_continue() {
    agree(
        r#"
        function run() {
          let s = "";
          for (let i = 0; i < 10; i++) { if (i == 2) continue; if (i == 6) break; s = s + i; }
          s = s + "|";
          let j = 0;
          do { s = s + j; j++; } while (j < 3);
          s = s + "|";
          let k = 0;
          while (true) { k++; if (k > 4) break; if (k % 2 == 0) continue; s = s + k; }
          s = s + "|";
          for (let a = 0; a < 3; a++) { for (let b = 0; b < 3; b++) { if (b > a) break; s = s + a + b; } }
          s = s + "|";
          let n = 0;
          for (;;) { n++; if (n == 3) break; }
          for (n = 0; n < 2; n++) {}
          return s + n;
        }
        run();
    "#,
        "01345|012|13|001011202122|2",
    );
}

/// Closures made in different iterations see different `i`s, and an update in the body carries into the next iteration.
#[test]
fn for_let_is_a_new_binding_each_iteration() {
    agree(
        r#"
        function run() {
          let f0; let f1; let f2;
          for (let i = 0; i < 3; i++) {
            if (i == 0) { f0 = () => i; } else if (i == 1) { f1 = () => i; } else { f2 = () => i; }
          }
          let g;
          for (let i = 0; i < 3; i++) { g = () => i; i++; }
          let total = 0;
          for (let i = 0; i < 4; i++) { const h = () => i * 10; total += h(); }
          return "" + f0() + f1() + f2() + "," + g() + "," + total;
        }
        run();
    "#,
        "012,3,60",
    );
}

#[test]
fn typed_loops_agree_with_generic_ones() {
    agree(
        r#"
        function run(n: number): string {
          let s = 0;
          for (let i = 0; i < n; i++) { if (i % 3 === 0) continue; s += i; if (s >= 1000) break; }
          let k: number = 0;
          do { k += 2; } while (k <= 10);
          return "" + s + "," + k + "," + (s > k ? "gt" : "le") + "," + (s !== k && k == 12);
        }
        run(100);
    "#,
        "1027,12,gt,true",
    );
}

#[test]
fn typed_operands_of_the_wrong_type_fall_back() {
    agree(
        r#"
        function f(x: number, y: string): string {
          let r = "";
          r += x >= 1 ? "a" : "b";
          r += y === "s" || x > 100 ? "c" : "d";
          let i = x;
          i++;
          return r + i + (y ?? "n") + typeof i;
        }
        function run() { return f(1, "s") + f("x", 2) + f(0, null); }
        run();
    "#,
        "ac2snumberbdNaN2numberbd1nnumber",
    );
}

#[test]
fn a_guard_failing_inside_a_conditional_resumes_the_generic_copy() {
    agree(
        r#"
        function f(n: number): string {
          let x = 0; let s = "";
          for (let i = 0; i < n; i++) { x = i < 2 ? x + 1 : (i == 2 ? "s" : x + 1); s += x; s += ","; }
          return s;
        }
        f(5);
    "#,
        "1,2,s,s1,s11,",
    );
}

#[test]
fn a_guard_failing_inside_a_logical_operand_resumes_the_generic_copy() {
    agree(
        r#"
        function f(n: number): string {
          let x = 0; let s = "";
          for (let i = 0; i < n; i++) { const ok = i > 1 && (x = i == 2 ? "t" : x + 1); s += x; s += ok; s += ";"; }
          return s;
        }
        f(5);
    "#,
        "0false;0false;tt;t1t1;t11t11;",
    );
}

#[test]
fn postfix_update_on_a_wrong_typed_local() {
    agree(
        r#"
        function f(a: number): string {
          let x = a; let s = "";
          s += x++; s += ","; s += x; s += ","; s += typeof x;
          return s;
        }
        f("7" as any);
    "#,
        "7,8,number",
    );
}

#[test]
fn conditional_results_on_wrong_typed_parameters() {
    agree(
        r#"
        function g(v: number, w: number): string { return (v > w ? v : w) + "|" + (v ?? 9) + "|" + (v || w); }
        g(1, 2) + g("x" as any, 3) + g(0, null as any);
    "#,
        "2|1|13|x|xnull|0|null",
    );
}

/// The guards in the conditional really fail: the result above comes from the generic copy.
#[test]
fn the_conditional_case_does_deoptimize() {
    let rt = Rt::new();
    rt.set_counting(true);
    rt.run_source(Path::new("case.ts"), r#"
        function f(n: number): string {
          let x = 0; let s = "";
          for (let i = 0; i < n; i++) { x = i < 2 ? x + 1 : (i == 2 ? "s" : x + 1); s += x; s += ","; }
          return s;
        }
        f(5);
    "#)
        .unwrap();
    assert!(rt.stats().guard_failures > 0);
}

/// A typed counting loop with `i++`, `+=`, `%` and `<=` runs on typed operations only.
#[test]
fn typed_for_loops_need_no_generic_operations() {
    let rt = Rt::new();
    rt.set_counting(true);
    let result = rt.run_source(
        Path::new("case.ts"),
        "function f(n: number): number { let s = 0; for (let i = 0; i <= n; i++) { s += i % 7; } return s; } f(1000);",
    );
    assert_eq!(result.unwrap(), Value::Number(3003.0));
    let stats = rt.stats();
    assert_eq!(stats.generic_ops, 0, "{stats:?}");
    assert_eq!(stats.guard_failures, 0, "{stats:?}");
}

#[test]
fn unsupported_forms_report_errors() {
    // The parser rejects these before lowering does.
    rejects("function f() { break; } f();", "'break' statement");
    rejects("function f() { continue; } f();", "'continue' statement");
    rejects("function f() { a: while (true) { break a; } } f();", "unsupported statement");
    rejects("function f() { for (var i = 0; i < 1; i++) {} } f();", "var is unsupported");
    rejects("function f() { let x = 1; x **= 2; return x; } f();", "unsupported assignment operator");
    rejects("function f() { const x = 1; x++; return x; } f();", "assignment to const");
    rejects("function f() { let x = 1; return ~x; } f();", "unsupported unary operator");
}

/// Fallthrough, `default` in the middle, no match without `default`, and `===` (`"1"` is not `1`).
#[test]
fn switch_matches_falls_through_and_defaults() {
    agree(
        r#"
        function name(n) {
          switch (n) {
            case 1: return "one";
            case 2:
            case 3: return "two-three";
            default: return "other";
            case 4: return "four";
          }
        }
        function fall(n) {
          let s = "";
          switch (n) {
            case 0: s += "a";
            case 1: s += "b"; break;
            default: s += "d";
            case 2: s += "c";
          }
          return s;
        }
        function nodef(n) { let s = "x"; switch (n) { case 1: s = "y"; } return s; }
        function run() { return name(1) + name(2) + name(3) + name(4) + name(9) + name("1") + "|" + fall(0) + fall(1) + fall(2) + fall(7) + "|" + nodef(1) + nodef(2); }
        run();
    "#,
        "onetwo-threetwo-threefourotherother|abbcdc|yx",
    );
}

/// Case tests run in order and stop at the first match; `default` runs only after every test fails; NaN matches nothing.
#[test]
fn switch_tests_cases_lazily_in_order() {
    agree(
        r#"
        function run() {
          let log = "";
          const t = (v) => { log += v; return v; };
          let r = "";
          switch (t(2)) { case t(1): r = "one"; break; case t(2): r = "two"; break; case t(3): r = "three"; break; }
          let m = "";
          switch (5) { default: m += "d"; break; case t(4): m += "4"; }
          return r + "|" + log + "|" + m + "|" + (0 === -0) + (switchNaN());
        }
        function switchNaN() { let s = "none"; const nan = 0 / 0; switch (nan) { case nan: s = "nan"; } return s; }
        run();
    "#,
        "two|2124|d|truenone",
    );
}

/// `break` leaves the switch, `continue` passes through it to the loop; nested switches.
#[test]
fn switch_break_and_continue_inside_loops() {
    agree(
        r#"
        function run() {
          let s = "";
          for (let i = 0; i < 6; i++) {
            switch (i % 3) {
              case 0: continue;
              case 1: s += "o"; break;
              default:
                switch (i) { case 2: s += "T"; break; default: s += "t"; }
            }
            s += i;
          }
          let k = 0;
          while (true) { switch (k) { case 3: break; default: k++; continue; } break; }
          return s + "|" + k;
        }
        run();
    "#,
        "o1T2o4t5|3",
    );
}

/// A `let` in one case is visible in the next; a closure sees a case binding once initialized.
#[test]
fn switch_cases_share_one_scope() {
    agree(
        r#"
        function run(n) {
          let out = "";
          switch (n) {
            case 1: let x = "one"; out = x;
            case 2: x = "set"; out += x; break;
            default: const f = () => y; let y = "late"; out = f();
          }
          return out;
        }
        run(1) + "," + run(3);
    "#,
        "oneset,late",
    );
}

#[test]
fn switch_on_typed_numbers() {
    agree(
        r#"
        function kind(n: number): string {
          let r = "";
          switch (n % 4) {
            case 0: r = "zero"; break;
            case 1 + 0: r = "one"; break;
            case n > 100 ? 2 : 3: r = "big-or-three"; break;
            default: r = "two";
          }
          return r;
        }
        function count(n: number): number {
          let c = 0;
          for (let i = 0; i < n; i++) { switch (i % 3) { case 0: c += 1; break; case 1: c += 10; break; default: c += 100; } }
          return c;
        }
        kind(4) + kind(5) + kind(6) + kind(7) + kind(102) + kind("5" as any) + "|" + count(10);
    "#,
        "zeroonetwobig-or-threebig-or-threeone|334",
    );
}

/// Also covers the comma operator.
#[test]
fn a_guard_failing_in_a_case_test_resumes_the_generic_copy() {
    agree(
        r#"
        function f(n: number): string {
          let x = 0; let s = "";
          for (let i = 0; i < n; i++) {
            switch (i) {
              case (x = i == 2 ? "s" : x + 1, 99): s += "never"; break;
              default: s += x; s += ",";
            }
          }
          return s;
        }
        f(4);
    "#,
        "1,2,s,s1,",
    );
}

/// Entering a case past another case's `let` leaves it in its dead zone, in the typed copy
/// too: bindings declared in a `switch` are never typed.
#[test]
fn switch_bindings_keep_their_dead_zone() {
    let source = r#"
        function run(n) {
          let out = "";
          switch (n) {
            case 1: let x = "one"; out = x;
            case 2: x = "set"; out += x; break;
            default: const f = () => y; let y = "late"; out = f();
          }
          return out;
        }
        run(2);
    "#;
    for typed in [false, true] {
        let error = run(source, typed).unwrap_err();
        assert!(error.contains("invalid initialization or assignment"), "{error}");
    }
}
