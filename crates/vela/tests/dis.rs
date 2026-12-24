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
