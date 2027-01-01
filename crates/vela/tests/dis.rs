use std::path::Path;

/// The bytecode of `source`, whose IR also reads back from its text form.
fn bytecode(source: &str) -> String {
    let module = vela_front::compile_source(Path::new("shape.mjs"), source, vela::Options { use_type_evidence: true }).unwrap();
    assert_eq!(vela_ir::text::parse(&vela_ir::text::print(&module)).unwrap(), module);
    let text = vela::Program::new(module).unwrap().disassemble();
    let start = text.find("fn \"0:run\"").expect("run is there");
    let end = text[start + 1..].find("\nfn ").map_or(text.len(), |at| start + 1 + at);
    text[start..end].to_owned()
}

#[test]
fn a_switch_on_literals_is_one_lookup() {
    let text = bytecode(r#"function run(v) { switch (v) { case "a": case "b \" c": return 1; case 2.5: return 2; case "a": return 3; case -0 + 1: return 4; } }"#);
    assert!(!text.contains("switch "), "a case that is computed keeps the order:\n{text}");
    let text = bytecode(r#"function run(v) { switch (v) { case "a": case "b \" c": return 1; case 2.5: return 2; default: return 0; case "else": return 4; } }"#);
    assert_eq!(text.matches("switch ").count(), 1, "{text}");
    assert!(text.contains(r#""b \" c": @"#) && text.contains("2.5: @"), "{text}");
    assert!(!text.contains("jne") && !text.contains("strict_eq"), "{text}");
}

/// A built-in module calls a host's function itself, though it names it by its module.
#[test]
fn built_in_modules_call_the_host_directly() {
    let dir = std::env::temp_dir().join(format!("vela-dis-host-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("main.cjs");
    std::fs::write(&file, "require('buffer');").unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_vela")).args(["dump", "bytecode"]).arg(&file).output().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    let from = text.find(":utf8Slice\"  frame").expect("the function is there");
    let body = &text[from..][..text[from..].find("\nfn ").unwrap()];
    assert!(body.contains("call.host") && body.contains("vela:node/buffer.utf8Slice\" (r0, r1, r2)"), "{body}");
}

/// What machine code cannot run is named with its lines, and a function it can run is not.
#[test]
#[cfg(feature = "jit")]
fn what_needs_the_interpreter_is_listed() {
    let dir = std::env::temp_dir().join(format!("vela-dis-native-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("main.ts");
    std::fs::write(&file, "function add(a: number, b: number) { return a + b; }\nfunction* each() {\n  yield add(1, 2);\n}\n[...each()];\n").unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_vela")).args(["dump", "native"]).arg(&file).output().unwrap();
    // CommonJS files are loaded when the program runs, and so is what `import()` asks for.
    std::fs::write(dir.join("main.cjs"), "function* first() {\n  yield 1;\n}\nfunction half(n) { return n / 2; }\nrequire('./other.cjs'); import('./late.mjs');").unwrap();
    std::fs::write(dir.join("other.cjs"), "exports.second = function* second() {\n  yield 1;\n};").unwrap();
    std::fs::write(dir.join("late.mjs"), "export function* third() {\n  yield 1;\n}").unwrap();
    let commonjs = std::process::Command::new(env!("CARGO_BIN_EXE_vela")).args(["dump", "native"]).arg(dir.join("main.cjs")).output().unwrap();
    let text = String::from_utf8(commonjs.stdout).unwrap();
    for (name, place) in [("first ", "main.cjs:2"), ("second ", "other.cjs:2"), ("third ", "late.mjs:2")] {
        assert_eq!(text.lines().filter(|line| line.starts_with(name) && line.ends_with(place)).count(), 1, "{name}: {text}");
    }
    assert!(!text.contains("half "), "{text}");
    std::fs::remove_dir_all(&dir).unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.lines().any(|line| line.starts_with("each ") && line.ends_with("main.ts:3")), "{text}");
    assert!(!text.lines().any(|line| line.starts_with("add ")), "{text}");
}

#[test]
fn conditions_make_no_booleans() {
    let text = bytecode(r#"function run(a, b) { if (a === b && !(typeof a === "string" || b == null) || a !== 5) { return 1; } a && b === a && run(b); return 2; }"#);
    for made in ["strict_eq", "loose_eq", "not ", "truthy", "typeof  ", "bool ", "null "] {
        assert!(!text.contains(made), "{made}:\n{text}");
    }
    assert!(text.contains("typeof r0 === \"string\"") && text.contains("r1 == null") && text.contains("r0 === 5"), "{text}");
}

#[test]
fn only_reads_that_can_fail_are_checked() {
    let text = bytecode("function run(n) { let x = n * 2; { x = x + 1; } let y = run(x); y = y.z; return y + x; }");
    assert!(!text.contains("get.local") && !text.contains("set.local"), "{text}");
    let text = bytecode("function run(n) { while (n) { if (n === 1) { return x; } n = n - 1; } let x = 1; return x; }");
    assert_eq!(text.matches("get.local").count(), 2, "one in the typed copy and one in the generic:\n{text}");
}

#[test]
fn disassembly_shows_typed_ops_constants_and_loops() {
    let source = "function run(n: number) { let s: number = 0; let i: number = 0; while (i < n) { s = s + i * 2 + 70000; i = i + 1; } return s; }";
    let module = vela_front::compile_source(
        Path::new("loop.ts"),
        source,
        vela::Options {
            use_type_evidence: true,
        },
    )
    .unwrap();
    let text = vela::Program::new(module).unwrap().disassemble();
    assert!(text.contains("fn \"0:run\""), "{text}");
    assert!(text.contains("guard      Number"), "{text}");
    assert!(text.contains("mul.imm"), "a small constant is the instruction's own:\n{text}");
    let constant = bytecode("function run(n) { let s = 0; for (let i = 0; i < n; i++) s = s + 70000; return s; }");
    assert!(constant.contains("= 70000"), "constant operands are annotated:\n{constant}");
    assert!(text.contains("loop       r"), "the latch is one instruction:\n{text}");
    assert!(
        text.contains("back to @"),
        "the loop's back-edge is marked:\n{text}"
    );
}

#[test]
fn joined_values_are_made_where_they_are_read() {
    let text = bytecode("function run(o, limit) { for (;;) { const next = o.next ? o.a : o.b; const last = next === limit ? o.c : next || o.d; if (last) return [last, next]; } }");
    assert_eq!(text.matches(" move ").count(), 1, "only `next` is wanted twice:\n{text}");
}

#[test]
fn a_comparison_holds_its_constant() {
    let text = bytecode("function run(text) { let n = text.length * 1; for (;;) { n = n * 2; if (n >= 65 && !(n > 90) || n < 65536) { n = n + 1; continue; } return n; } }");
    for held in [">= 65,", "> 90,", "< 65536,"] {
        assert!(text.contains(held), "{held}:\n{text}");
    }
    assert!(!text.contains("lte.num") && !text.contains("jnl.num"), "{text}");
    let text = bytecode("function run() { let s = 0; for (let i = 0; i < 1000; i++) s = s + i; return s; }");
    assert!(text.contains("loop       r"), "a latch wants its limit in a register:\n{text}");
}

#[test]
fn a_loop_makes_ahead_what_its_passes_read() {
    let before = |text: &str| text.lines().take_while(|line| !line.contains("get.prop")).filter(|line| line.contains(" int ")).count();
    let arms: String = (0..20).map(|n| format!("case {n}: out.push({}); break;", 100000 + n)).collect();
    let text = bytecode(&format!("function run(o, out) {{ while (true) {{ const n = o.next; switch (n) {{ {arms} case 20: return out; }} }} }}"));
    assert_eq!(before(&text), 0, "an arm makes its own:\n{text}");
    let text = bytecode("function run(o, out) { while (o.next) { out.push(100000, 200000, 100000); out.push(200000); } }");
    assert_eq!(before(&text), 2, "each once:\n{text}");
}

#[test]
fn calls_read_locals_in_place() {
    // A guard after the call resumes the generic copy with every value read so far; the
    // blocks it passes them to never read them, so the reads need no registers of their own.
    let text = bytecode("function run(n) { let x = 1, y = 2, s = 0; for (let i = 0; i < n; i++) s = f(x, y, x); return s; } function f(a, b, c) { return a; }");
    let lines: Vec<&str> = text.lines().collect();
    for (at, line) in lines.iter().enumerate().filter(|(_, line)| line.contains(" call ")) {
        assert!(!lines[at - 1].contains(" move "), "{text}");
        assert!(line.contains("(r2, r3, r2)"), "{text}");
    }
}

#[test]
fn constants_are_made_where_they_are_used() {
    // A scanner's loop: most rounds come to one case, so the others' constants stay there.
    let cases: String = (0..30).map(|n| format!("case {n}: t += k(c, {}); if (c > {}) return {n}; break; ", 1000 + n, 2000 + n)).collect();
    let text = bytecode(&format!("function run(k) {{ let t = 0; while (true) {{ const c = k(t); switch (c) {{ {cases} }} }} }}"));
    let before = &text[..text.find("switch ").expect("a table")];
    assert!(before.matches(" int ").count() < 4, "{text}");
    // A few are made before the loop, each of them once in the typed copy and the generic.
    let text = bytecode("function run(a, n, f) { for (let i = 0; i < n; i++) { if (a > 70000) f(70000, null); else f(null, 70000, a); } }");
    let made = |what: &str| text.lines().filter(|line| line.contains(what)).filter(|line| line.contains(" int ") || line.contains(" null ")).count();
    assert!((1..=2).contains(&made(", 70000")) && made(", 70000") == made(" null "), "{text}");
}

#[test]
fn operators_over_constants_are_not_run() {
    let text = bytecode(r#"function run() { if (1 > 2) { run(60 * 60); } while (!1) run(); return 60 * 60 * 24 + -1 + "s"; }"#);
    assert_eq!(text.lines().filter(|line| line.starts_with(|c: char| c.is_ascii_digit() || c == ' ')).count(), 2, "{text}");
    assert!(text.contains("\"86399s\""), "{text}");
}
