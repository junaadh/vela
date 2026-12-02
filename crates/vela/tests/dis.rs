use std::path::Path;

#[test]
fn disassembly_shows_typed_ops_constants_and_loops() {
    let source = "function run(n: number) { let s: number = 0; let i: number = 0; while (i < n) { s = s + i * 2; i = i + 1; } return s; }";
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
    assert!(text.contains("mul.num"), "{text}");
    assert!(
        text.contains("= 2"),
        "constant operands are annotated:\n{text}"
    );
    assert!(
        text.contains("back to @"),
        "the loop's back-edge is marked:\n{text}"
    );
}
