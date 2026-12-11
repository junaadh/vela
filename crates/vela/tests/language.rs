//! Operators and statements beyond the first subset: comparisons, equality, `%`,
//! `&&`/`||`/`??`, `?:`, `typeof`, `!`, updates, compound assignment, `for`,
//! `do...while`, `switch`, `break` and `continue` with labels, the comma operator,
//! template literals, `**` and the bitwise operators, logical assignment, default
//! parameters, `throw`/`try`/`catch`/`finally`, and named function expressions.
//! Expected values come from Node. docs/language.md lists what is supported and what isn't.

use std::path::Path;
use vela::{Options, Rt, Value};

fn run(source: &str, use_type_evidence: bool) -> Result<Value, String> {
    run_with(source, use_type_evidence, false)
}

fn run_with(source: &str, use_type_evidence: bool, gc_stress: bool) -> Result<Value, String> {
    let mut rt = Rt::new();
    rt.set_options(Options { use_type_evidence });
    rt.set_gc_stress(gc_stress);
    rt.run_source(Path::new("case.ts"), source)
        .map_err(|error| error.to_string())
}

/// Runs with and without type evidence, each with and without a garbage collection at
/// every safe point, and checks all four against `expected`.
#[track_caller]
fn agree(source: &str, expected: &str) {
    let expected = Value::from(expected);
    for gc_stress in [false, true] {
        for typed in [false, true] {
            let got = run_with(source, typed, gc_stress);
            assert_eq!(
                got,
                Ok(expected.clone()),
                "typed {typed}, gc stress {gc_stress}: {source}"
            );
        }
    }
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
    rejects("function f() { var [a] = 1; } f();", "destructuring is unsupported");
    rejects("function f() { const x = 1; x++; return x; } f();", "assignment to const");
    rejects("function f() { let x = 1; return delete x; } f();", "unsupported unary operator");
    rejects("function f(...rest) { return 1; } f();", "only simple parameters");
    rejects("function f() { return String.raw`x`; } f();", "unsupported expression");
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

/// Values convert as with `+` on a string; escapes are cooked; templates nest.
#[test]
fn template_literals_convert_and_concatenate() {
    agree(
        r#"
        function run(n: number, s: string) {
          const empty = ``;
          const t = `n=${n}, s=${s}, sum=${n + 1}`;
          const nested = `a${`b${n}c`}d`;
          const kinds = `${true}|${null}|${undefined}|${1.5e21}|${-0}|${0.1 + 0.2}`;
          const esc = `tab\tnl\nq\`\u{1F600}\x41`;
          return empty + t + "/" + nested + "/" + kinds + "/" + esc + "/" + `${n}${s}` + typeof `${n}`;
        }
        run(7, "x");
    "#,
        "n=7, s=x, sum=8/ab7cd/true|null|undefined|1.5e+21|0|0.30000000000000004/tab\tnl\nq`\u{1f600}A/7xstring",
    );
}

/// ToInt32 at the edges: negatives, 2^32 and above, 1e20, NaN, Infinity, strings, shift counts of 32 and up or negative.
#[test]
fn bitwise_operators_wrap_to_32_bits() {
    agree(
        r#"
        function f(a, b) { return (a & b) + "," + (a | b) + "," + (a ^ b) + "," + (~a) + "," + (a << b) + "," + (a >> b) + "," + (a >>> b); }
        function run() {
          return f(5, 3) + "|" + f(-5, 1) + "|" + f(4294967301, 33) + "|" + f(1e20, -1) + "|" + f(-1e20, 31) + "|" + f(0 / 0, 1 / 0) + "|" + f("12", "2") + "|" + f(9007199254740993, 2) + "|" + f(2147483648, 0) + "|" + f(-2147483649, 32);
        }
        run();
    "#,
        "1,7,6,-6,40,0,0|1,-5,-6,4,-10,-3,2147483645|1,37,36,-6,10,2,2|1661992960,-1,-1661992961,-1661992961,0,0,0|0,-1661992929,-1661992929,1661992959,0,-1,1|0,0,0,-1,0,0,0|0,14,14,-13,48,3,3|0,2,2,-1,0,0,0|0,-2147483648,-2147483648,2147483647,-2147483648,-2147483648,2147483648|32,2147483647,2147483615,-2147483648,2147483647,2147483647,2147483647",
    );
}

/// `**` follows JavaScript where `powf` doesn't (`1 ** NaN`, `(-1) ** Infinity`) and is right-associative.
#[test]
fn exponent_and_bitwise_assignments() {
    agree(
        r#"
        function run() {
          let x = 3; x **= 2; let y = 6; y &= 3; y |= 8; y ^= 1; y <<= 2; y >>= 1; let z = -16; z >>>= 28;
          return (2 ** 10) + "," + (2 ** -1) + "," + ((-2) ** 3) + "," + (1 ** (0 / 0)) + "," + ((-1) ** (1 / 0)) + "," + ((0 / 0) ** 0) + "," + (0 ** -1) + "," + ((-0) ** -1) + "," + (2 ** 3 ** 2) + "," + ("3" ** 2) + "," + (x) + "," + (y) + "," + (z) + "," + (4 ** 0.5);
        }
        run();
    "#,
        "1024,0.5,-8,NaN,NaN,1,Infinity,-Infinity,512,9,9,22,15,2",
    );
}

/// The right side runs only when it is assigned; on a typed local a wrong-typed value falls back.
#[test]
fn logical_assignment_assigns_only_when_needed() {
    agree(
        r#"
        function run(seed: number) {
          let calls = 0;
          const next = () => { calls++; return calls; };
          let a = 0; a ||= next(); a ||= next();
          let b = 1; b &&= next(); b &&= 0; b &&= next();
          let c = null; c ??= next(); c ??= next();
          let d: number = seed; d ||= "fallback" as any;
          let e: number = seed; e &&= e + 1;
          return (a) + "," + (b) + "," + (c) + "," + (d) + "," + (e) + "," + (calls);
        }
        run(0) + "|" + run(5);
    "#,
        "1,0,3,fallback,0,3|1,0,3,5,6,3",
    );
}

/// Labels on loops, `switch` and blocks; several labels on one loop; unlabeled `break` skips labeled blocks.
#[test]
fn labeled_break_and_continue() {
    agree(
        r#"
        function run() {
          let s = "";
          outer: for (let i = 0; i < 4; i++) {
            for (let j = 0; j < 4; j++) {
              if (j == 2) continue outer;
              if (i == 3) break outer;
              s += i + "" + j + " ";
            }
          }
          block: { s += "a"; if (s != "") { s += "b"; } if (true) break block; s += "never"; }
          let k = 0;
          sw: switch (1) { case 1: while (true) { k++; if (k > 2) break sw; } case 2: s += "never"; }
          let n = 0;
          a: b: while (n < 10) { n++; if (n == 3) continue a; if (n == 5) break b; }
          w: while (true) { switch (k) { default: break w; } }
          return s + "|" + k + "|" + n;
        }
        run();
    "#,
        "00 01 10 11 20 21 ab|3|5",
    );
}

/// Used for missing and `undefined` arguments, not `null`; they see earlier parameters and captured outer bindings, and run on every call.
#[test]
fn default_parameters() {
    agree(
        r#"
        const base = 100;
        function f(a, b = a + 1, c = b * 2) { return a + "," + b + "," + c; }
        function counter() { let n = 0; const g = (x = ++n) => x; return g() + "," + g(5) + "," + g() + "," + g(undefined) + "," + g(null) + "," + n; }
        function typed(x: number = 10, label: string = "v") { return label + (x + 1); }
        function outerCapture() { const k = 7; const h = (v = k * 2) => v; return h(); }
        function run() { return f(1) + "|" + f(1, 5) + "|" + f(1, undefined, 3) + "|" + counter() + "|" + typed() + typed(1) + typed(2, "w") + typed("s" as any) + "|" + outerCapture(); }
        run();
    "#,
        "1,2,4|1,5,10|1,2,3|1,5,2,3,null,3|v11v2w3vs1|14",
    );
}

/// Bitwise operations on typed numbers stay on the typed path: no guard fails and the
/// generic copy is never entered.
#[test]
fn typed_bitwise_loops_do_not_fall_back() {
    let rt = Rt::new();
    rt.set_counting(true);
    let result = rt.run_source(
        Path::new("case.ts"),
        "function h(n: number): number { let x = 0; for (let i = 0; i < n; i++) { x = (x ^ (i << 3)) >>> 1; x |= i & 7; } return x; } h(1000);",
    );
    assert_eq!(result.unwrap(), Value::Number(2799.0));
    assert_eq!(rt.stats().guard_failures, 0);
}

/// `throw` unwinds through calls and closures to the innermost `try`; rethrowing; `catch` without a parameter; a closure capturing the caught value.
#[test]
fn throw_and_catch_unwind_calls() {
    agree(
        r#"
        function deep(n) { if (n == 0) { throw "bottom"; } return deep(n - 1) + 1; }
        function run() {
          let s = "";
          try { s += "a"; throw 1; s += "never"; } catch (e) { s += "c" + e; }
          try { deep(5); } catch (e) { s += "|" + e; }
          try { try { throw "inner"; } catch (e) { s += "|" + e; throw e + "!"; } } catch (e) { s += "|" + e; }
          try { throw null; } catch { s += "|noparam"; }
          const f = () => { throw "from closure"; };
          try { f(); } catch (err) { const g = () => err; s += "|" + g(); }
          try { s += "|ok"; } catch (e) { s += "never"; }
          return s;
        }
        run();
    "#,
        "ac1|bottom|inner|inner!|noparam|from closure|ok",
    );
}

/// `finally` after normal completion, `throw`, `return`, `break` and `continue`; a `return` in `finally` overrides; the returned value is computed before `finally` runs.
#[test]
fn finally_runs_on_every_way_out() {
    agree(
        r#"
        function run() {
          let log = "";
          function a() { try { log += "t"; return "r1"; } finally { log += "f"; } }
          function b() { try { throw "x"; } catch (e) { log += "c"; return "r2"; } finally { log += "F"; } }
          function c() { try { return "lost"; } finally { return "override"; } }
          function d() { try { throw "lost"; } finally { return "swallowed"; } }
          function e() { let v = 1; try { return v; } finally { v = 2; log += v; } }
          function g() { for (let i = 0; i < 3; i++) { try { if (i == 1) continue; if (i == 2) break; log += "i" + i; } finally { log += "e" + i; } } return "g"; }
          function h() { try { try { throw "deep"; } finally { log += "1"; } } catch (x) { log += "2" + x; } finally { log += "3"; } return "h"; }
          function k() { try { try { return "k"; } finally { log += "<"; } } finally { log += ">"; } }
          const r = a() + b() + c() + d() + e() + g() + h() + k();
          return r + "|" + log;
        }
        run();
    "#,
        "r1r2overrideswallowed1ghk|tfcF2i0e0e1e212deep3<>",
    );
}

/// Thousands of entered and left regions, returns from inside `try`, and labeled `break` through two `finally`s: later throws still reach the right handler.
#[test]
fn try_in_loops_keeps_handlers_balanced() {
    agree(
        r#"
        function f(i) { try { if (i % 2 == 0) { return i; } throw i; } catch (e) { return -e; } }
        function run(n: number) {
          let total = 0;
          for (let i = 0; i < n; i++) { total += f(i); }
          let caught = 0;
          for (let i = 0; i < n; i++) { try { if (i % 3 == 0) throw i; } catch (e) { caught++; } }
          let s = "";
          outer: for (let i = 0; i < 3; i++) {
            try {
              switch (i) { case 1: try { break outer; } finally { s += "fin"; } default: s += i; }
            } finally { s += "/"; }
          }
          try { throw "after loops"; } catch (e) { s += e; }
          return total + "," + caught + "," + s;
        }
        run(1000);
    "#,
        "-500,334,0/fin/after loops",
    );
}

/// The name is bound inside the body only and may reuse an outer name.
#[test]
fn named_function_expressions_see_their_own_name() {
    agree(
        r#"
        function run() {
          const fact = function fact(n) { return n <= 1 ? 1 : n * fact(n - 1); };
          const fib = function f(n) { return n < 2 ? n : f(n - 1) + f(n - 2); };
          let outer = "outer";
          const g = function outer() { return typeof outer; };
          const counter = function c(n) { return n == 0 ? "done" : c(n - 1); };
          return fact(10) + "," + fib(15) + "," + g() + "," + outer + "," + counter(3);
        }
        run();
    "#,
        "3628800,610,function,outer,done",
    );
}

#[test]
fn an_uncaught_throw_fails_the_call() {
    for typed in [false, true] {
        let error = run("function f() { throw \"boom \" + 42; } f();", typed).unwrap_err();
        assert!(error.contains("uncaught exception: boom 42"), "{error}");
    }
}

/// Module-level `let` and `const` are visible to functions and closures, writable from
/// them when `let`, and shadowable by locals.
#[test]
fn functions_see_module_bindings() {
    agree(
        r#"
        const LIMIT = 10;
        let count = 0;
        const greeting = "hi";
        function bump(n) { count += n; return count; }
        function sumTo() { let s = 0; for (let i = 0; i < LIMIT; i++) { s += i; } return s; }
        function make() { return () => greeting + count; }
        function run() {
          bump(3); bump(4);
          count++;
          const f = make();
          let n = 0;
          { let LIMIT = 2; n = LIMIT; }
          return sumTo() + "," + count + "," + f() + "," + n;
        }
        run();
    "#,
        "45,8,hi8,2",
    );
    agree(
        r#"
        function early() { try { return later; } catch (e) { return "caught"; } }
        const first = "first";
        function run() { return first + typeof early; }
        const later = 1;
        run();
    "#,
        "firstfunction",
    );
    agree(
        r#"
        const N: number = 100000;
        let total = 0;
        function step(i: number) { total += i % 7; }
        function run() { for (let i = 0; i < N; i++) { step(i); } return "" + total; }
        run();
    "#,
        "299995",
    );
}

#[test]
fn module_bindings_keep_tdz_and_const() {
    for typed in [false, true] {
        let error = run("function f() { return x; } f(); const x = 1;", typed).unwrap_err();
        assert!(error.contains("global read before initialization"), "{error}");
    }
    rejects(
        "const x = 1; function f() { x = 2; } f();",
        "assignment to const",
    );
}

/// `var`: hoisted to the function (or the module), `undefined` before its declaration
/// runs, redeclarable, the same binding as a parameter of the same name, and one binding
/// for a whole `for` loop.
#[test]
fn var_is_function_scoped() {
    agree(
        r#"
        var g = "global";
        var hits = 0;
        function count() { hits++; return hits; }
        function run() {
          var s = "" + before;
          var before = 1;
          s += "," + before;
          if (true) { var inner = "in"; }
          s += "," + inner;
          for (var i = 0; i < 3; i++) { var last = i; }
          s += "," + i + last;
          var i = 10;
          s += "," + i;
          var none;
          s += "," + none;
          function param(x) { var x; return x; }
          s += "," + param(7);
          var fs = "";
          for (var j = 0; j < 3; j++) { const f = () => j; fs += f(); }
          s += "," + fs;
          count(); count();
          return s + "," + g + hits;
        }
        var tail = run();
        tail;
    "#,
        "undefined,1,in,32,10,undefined,7,012,global2",
    );
    agree(
        r#"
        function sum(n: number) { var total = 0; for (var k = 0; k < n; k++) { total += k; } return "" + total; }
        function run() { return sum(1000); }
        run();
    "#,
        "499500",
    );
    agree(
        r#"
        function run() {
          var f1; var g1;
          for (var j = 0; j < 3; j++) { if (j == 0) { f1 = () => j; } }
          for (let k = 0; k < 3; k++) { if (k == 0) { g1 = () => k; } }
          return "" + f1() + g1();
        }
        run();
    "#,
        "30",
    );
}

/// Numbers converted by `+`: integers take a fast path, everything else goes through ryu.
#[test]
fn numbers_concatenate_like_node() {
    agree(
        "function run() { const z = -0; return \"\" + z + \",\" + (-42) + \",\" + 9007199254740991 + \",\" + 9007199254740992 + \",\" + (-9007199254740993) + \",\" + 1e21 + \",\" + 0.1 + \",\" + 123456789012 + \",\" + 1.5e300 + \",\" + (0 / 0) + \",\" + (-1 / 0) + \",\" + 5e-7; }\nrun();",
        "0,-42,9007199254740991,9007199254740992,-9007199254740992,1e+21,0.1,123456789012,1.5e+300,NaN,-Infinity,5e-7",
    );
}
