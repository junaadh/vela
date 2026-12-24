//! Lints: what the compiler reports about code that would fail, or that TypeScript's
//! checks reject, without changing what it does.

use vela::lint::{Group, Level, Lint, LintConfig, Selector};
use vela::{LintsDenied, Rt};

/// The lints `source` (a `.ts` file) reports with `settings`, as `lint@line`.
fn lints_with(source: &str, settings: &[(Selector, Level)]) -> Vec<String> {
    let mut config = LintConfig::new();
    for &(selector, level) in settings {
        config.set(selector, level);
    }
    let mut rt = Rt::new();
    rt.set_lints(config);
    let _ = rt.run_source("case.ts", source);
    rt.take_diagnostics()
        .iter()
        .map(|diagnostic| format!("{}@{}", diagnostic.lint, diagnostic.line))
        .collect()
}

fn lints(source: &str) -> Vec<String> {
    lints_with(source, &[])
}

#[test]
fn default_lints_catch_what_would_fail() {
    let source = "function area(w: number, h: number) {
  if (w === 0) { return 0; }
  return w * h;
  area(1, 2);
}
function tdz() { const v = later + 1; let later = 2; return v + later; }
const k = 1;
function bump() { k = 2; return k; }
class Point {}
function make() { return Point(); }
const o = { a: 1, b: 2, a: 3 };
\"\" + area(2, 3) + tdz() + bump() + make() + o.a + arae;
";
    assert_eq!(
        lints(source),
        [
            "unreachable-code@4",
            "use-before-declaration@6",
            "const-assign@8",
            "class-call-without-new@10",
            "duplicate-key@11",
            "undeclared-name@12",
        ]
    );
}

#[test]
fn unused_bindings_warn_unless_prefixed() {
    let source = "function f(unusedParam: number) { const unused = 1; const _kept = 2; let written = 0; written = 1; return 0; }\nf(1);";
    assert_eq!(lints(source), ["unused-variable@1", "unused-variable@1"]);
    assert_eq!(
        lints_with(source, &[(Group::Unused.into(), Level::Warn)]),
        [
            "unused-parameter@1",
            "unused-variable@1",
            "unused-variable@1"
        ]
    );
}

#[test]
fn a_clean_program_reports_nothing_even_with_every_lint() {
    let source = "enum Color { Red, Green }\nclass Base { constructor(public n: number) {} get() { return this.n; } static make() { return new Base(1); } }\nclass Derived extends Base { constructor(n: number) { super(n); } twice() { return super.get() * 2; } }\nfunction outer(list: number[]) {\n  let total = 0;\n  const add = (x: number) => { total += x; };\n  for (const item of list) { add(item); }\n  for (let i = 0; i < list.length; i++) { total += i; }\n  for (const key in { a: 1 }) { total += key.length; }\n  try { throw new Error(\"x\"); } catch (e) { total += String(e).length; }\n  const { a, b: [c] } = { a: 1, b: [2] };\n  let [d, ...rest] = [3, 4, 5];\n  d += rest.length;\n  [d] = [d + 1];\n  label: while (true) { break label; }\n  switch (total) { case 0: return 0; case 1: case 2: { total++; break; } default: total--; }\n  if (typeof missingGlobal === \"undefined\") { total++; }\n  return total + a + c + d + Color.Green + Base.make().get() + new Derived(2).twice() + Math.max(1, 2) + parseInt(\"3\", 10) + later();\n}\nfunction later() { return hoisted(); }\nfunction hoisted() { return arguments.length; }\nfunction recurse(n: number): number { return n <= 0 ? 0 : recurse(n - 1); }\nconst obj = { x: 1, m() { return this.x; } };\nconst fnExpr = function named(n: number): number { return n > 0 ? named(n - 1) : 0; };\nexport function api(_unused: number) { return outer([1]) + recurse(2) + obj.m() + fnExpr(1); }\n\"\" + api(0);\n";
    let all = [
        (Group::All.into(), Level::Warn),
        (Lint::VarDeclaration.into(), Level::Allow),
        // `let [d, ...rest]`: `rest` is never reassigned.
        (Lint::PreferConst.into(), Level::Allow),
    ];
    assert_eq!(lints_with(source, &all), Vec::<String>::new());
}

#[test]
fn pedantic_lints_are_off_until_asked_for() {
    let source = "function cases(n: number) { var t = 0; switch (n) { case 1: t++; case 2: t++; break; default: t = 9; } return t; }
function half(n: number) { if (n > 0) { return n / 2; } }
function eq(a: number) { const x = 1; return a == x || a == null; }
function outer() { const v = 1; function inner() { const v = 2; return v; } return v + inner(); }
\"\" + cases(1) + half(1) + eq(1) + outer();
";
    assert_eq!(lints(source), Vec::<String>::new());
    assert_eq!(
        lints_with(source, &[(Group::Pedantic.into(), Level::Warn)]),
        [
            "var-declaration@1",
            "switch-fallthrough@1",
            "implicit-return@2",
            "loose-equality@3",
            "shadowing@4",
        ]
    );
}

/// Only what is certain: `tsc` reports each of these lines, and none of the others.
#[test]
fn values_of_another_type_than_written_warn_and_run() {
    let source = r#"const wrong: number = "text";
let later: string = "a"; later = "b" + 5; later = 5;
const list: number[] = "no";
const back = (n: number): string => n;
function gives(): boolean { return "yes"; }
class Box { ok: string | null = null; size: number = "big"; }
function area(w: number, h: number = 1, unit?: string): number { return unit ? w : w * h; }
"" + area("1", 2);
"" + area(1, 2, 3);
"" + area(1) + area(1, undefined) + area(...([1, 2] as [number, number]));
function over(a: string): string;
function over(a: number): number;
function over(a: any): any { return a; }
"" + over("a") + over(1);
type Name = string;
const fine: Name = "x", u: string | number = 5, un: unknown = "x", lit: "a" | "b" = "a", cast: number = "5" as unknown as number;
async function p(): Promise<number> { return 1; }
function* g(): Generator<number> { yield 1; }
function narrow(x: string | number) { const s: string = typeof x === "string" ? x : String(x); { const x = 1; const y: number = x; return s + y; } }
const generic = <T,>(v: T): T => v; const e: number = generic<number>(1);
"" + [wrong, later, list, back, gives, new Box(), fine, u, un, lit, cast, p, g, narrow, e];
"#;
    let expected = [1, 2, 3, 4, 5, 6, 8, 9].map(|line| format!("mismatched-types@{line}"));
    assert_eq!(lints(source), expected);
    let mut rt = Rt::new();
    assert!(rt.run_source("case.ts", source).is_ok());
}

#[test]
fn strict_typescript_checks() {
    let source = "function f(a, b: number, c = 1) { return [a, b, c]; }
function g() { return this; }
function h(this: { n: number }) { return this.n; }
const k = (x) => x;
[1].map((x) => x);
\"\" + f(1, 2) + g() + h + k(1);
";
    assert_eq!(lints(source), Vec::<String>::new());
    assert_eq!(
        lints_with(source, &[(Group::Strict.into(), Level::Warn)]),
        ["implicit-any@1", "implicit-this@2", "implicit-any@4"]
    );
}

#[test]
fn comments_set_levels_for_a_line_or_the_file() {
    let source = "// vela: allow(undeclared-name)
const a = missing1;
const b = missing2; // vela: allow(undeclared-name)
const c = missing3;
// vela: allow(nonsense)
\"\" + a + b + c;
";
    assert_eq!(lints(source), ["undeclared-name@4", "unknown-lint@5"]);
    let whole = "//! vela: allow(undeclared-name)\nconst a = missing1;\n\"\" + a;";
    assert_eq!(lints(whole), Vec::<String>::new());
}

#[test]
fn a_comment_covers_the_whole_next_statement() {
    let source = "// vela: allow(unused-variable)
function f() {
  const unused = 1;
  return 2;
}
\"\" + f();
";
    assert_eq!(lints(source), Vec::<String>::new());
}

#[test]
fn denied_lints_stop_the_compile() {
    let mut config = LintConfig::new();
    config.set(Group::Warnings, Level::Deny);
    let mut rt = Rt::new();
    rt.set_lints(config);
    let error = rt
        .run_source("case.ts", "const x = 1;\n\"\" + y;")
        .unwrap_err();
    let denied = error.downcast_ref::<LintsDenied>().expect("denied lints");
    assert_eq!(denied.count, 2);
    let reported: Vec<_> = rt
        .take_diagnostics()
        .iter()
        .map(|d| (d.lint, d.level))
        .collect();
    assert_eq!(
        reported,
        [
            (Lint::UnusedVariable, Level::Deny),
            (Lint::UndeclaredName, Level::Deny),
        ]
    );
}

#[test]
fn unknown_lint_settings_are_errors() {
    let error = LintConfig::new()
        .set_named("unused-varible", Level::Warn)
        .unwrap_err();
    assert_eq!(
        error,
        "unknown lint or group `unused-varible` (did you mean `unused-variable`?)"
    );
}

#[test]
fn tsconfig_and_package_json_set_levels() {
    let dir = std::env::temp_dir().join(format!("vela-lints-{}", std::process::id()));
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        dir.join("tsconfig.json"),
        "{\n  // TypeScript allows comments\n  \"compilerOptions\": { \"strict\": true, \"noImplicitThis\": false, \"noUnusedParameters\": true, },\n}",
    )
    .unwrap();
    std::fs::write(
        dir.join("package.json"),
        r#"{ "name": "p", "vela": { "lints": { "loose-equality": "deny", "unused-variable": "allow" } } }"#,
    )
    .unwrap();
    let main = src.join("main.ts");
    std::fs::write(
        &main,
        "function f(a, b: number) { return b; }\nfunction g() { return this; }\nconst unused = 1;\nconst eq = f(1, 2) == 2;\n\"\" + eq + g();\n",
    )
    .unwrap();
    let rt = Rt::new();
    let error = rt.run(&main).unwrap_err();
    assert!(error.downcast_ref::<LintsDenied>().is_some(), "{error}");
    let reported: Vec<String> = rt
        .take_diagnostics()
        .iter()
        .map(|d| format!("{}@{}:{}", d.lint, d.line, d.level.name()))
        .collect();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(
        reported,
        [
            "implicit-any@1:warn",
            "unused-parameter@1:warn",
            "loose-equality@4:deny",
        ]
    );
}

#[test]
fn warnings_render_like_rustc() {
    let mut rt = Rt::new();
    rt.set_lints(LintConfig::new());
    rt.run_source("case.ts", "const total = 1;\n\"\" + totl;")
        .unwrap_err();
    let diagnostics = rt.take_diagnostics();
    let undeclared = diagnostics
        .iter()
        .find(|d| d.lint == Lint::UndeclaredName)
        .expect("undeclared-name");
    assert_eq!(
        vela::diagnostic::render_lint(undeclared, vela::diagnostic::Style::default()),
        r#"warning[undeclared-name]: `totl` is not declared: a ReferenceError when this runs, unless `globalThis` has it by then
 --> case.ts:2:6
  |
2 | "" + totl;
  |      ^^^^
  |
  = note: `undeclared-name` is on by default
  = help: a similar name is in scope: `total`"#
    );
}

#[test]
fn swc_rules_and_nan_comparisons() {
    let source = "function f(x: number) {
  if (x === NaN) { return 1; }
  if (typeof x === \"nmuber\") { return 2; }
  if (x === -0) { return 3; }
  let never = 4;
  var old = 5;
  return never + old + parseInt(\"7\") + Math();
}
class A {}
class B extends A { constructor() { } }
\"\" + f(1) + new B();
";
    assert_eq!(
        lints(source),
        [
            "use-isnan@2",
            "valid-typeof@3",
            "compare-neg-zero@4",
            "obj-call@7",
            "constructor-super@10",
        ]
    );
    assert_eq!(
        lints_with(source, &[(Group::Pedantic.into(), Level::Warn)]),
        [
            "use-isnan@2",
            "valid-typeof@3",
            "compare-neg-zero@4",
            "prefer-const@5",
            "var-declaration@6",
            "radix@7",
            "obj-call@7",
            "constructor-super@10",
        ]
    );
}

#[test]
fn redundant_type_modifiers_do_not_load_type_only_modules() {
    let source = "import type { type A } from './missing';\nexport type { type B } from './missing';\n42;";
    let rt = Rt::new();
    assert_eq!(rt.run_source("case.ts", source).unwrap(), vela::Value::Number(42.0));
    let reports = rt.take_diagnostics();
    assert_eq!(reports.iter().filter(|report| report.lint == Lint::RedundantTypeModifier).count(), 2);
}
