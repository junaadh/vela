use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use vela::{Options, Rt, Value};
use vela_ir::{Terminator, Type, text, verify};

#[test]
fn mixed_modules_use_host_and_preserve_fallbacks() {
    let output = Rc::new(RefCell::new(Vec::new()));
    let captured = output.clone();
    let mut rt = Rt::new();
    rt.module("example")
        .function("capture", move |value: &str| {
            captured.borrow_mut().push(value.to_owned())
        })
        .unwrap();

    let entry = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mixed.js");
    let ir = rt.compile_file(entry).unwrap();
    for ty in [Type::Number, Type::String] {
        assert!(
            ir.functions
                .iter()
                .flat_map(|function| &function.blocks)
                .any(|block| {
                    matches!(block.terminator, Terminator::Guard { ty: actual, .. } if ty == actual)
                })
        );
    }

    let assembly = text::print(&ir);
    assert_eq!(text::parse(&assembly).unwrap(), ir);
    assert_eq!(
        rt.run_ir(ir, vela_front::ENTRY).unwrap(),
        Value::Number(42.0)
    );
    assert_eq!(&*output.borrow(), &["v3", "release!", "number fallback: 5"]);

    let declaration = rt.declaration("example").unwrap();
    assert!(declaration.contains("declare module \"example\""));
    assert!(declaration.contains("(arg0: string): void"));
    assert!(declaration.contains("export function capture("));
    assert!(
        rt.run_source(
            Path::new("main.ts"),
            r#"import { capture } from "example"; capture(3);"#
        )
        .unwrap_err()
        .to_string()
        .contains("The \"arg0\" argument must be of type string. Received type number (3)")
    );
}

#[test]
fn typed_and_untyped_arithmetic_agree() {
    let mut rt = Rt::new();
    for (args, expected) in [
        ("20, 22", Value::Number(42.0)),
        (r#""x", 1e21"#, Value::from("x1e+21")),
        (r#"-0, "x""#, Value::from("0x")),
        ("true, null", Value::Number(1.0)),
    ] {
        let ts = format!("function add(a: number, b: number) {{ return a + b; }} add({args});");
        let js = format!("function add(a, b) {{ return a + b; }} module.exports = add({args});");
        rt.set_options(Options {
            use_type_evidence: true,
        });
        assert_eq!(rt.run_source(Path::new("case.ts"), &ts).unwrap(), expected);
        assert_eq!(rt.run_source(Path::new("case.js"), &js).unwrap(), expected);
        rt.set_options(Options {
            use_type_evidence: false,
        });
        assert_eq!(rt.run_source(Path::new("case.ts"), &ts).unwrap(), expected);
    }
}

#[test]
fn closures_share_mutable_cells_and_keep_loop_iterations_distinct() {
    let source = r#"
        function make() {
            let i = 0;
            let first;
            let second;
            while (i < 2) {
                let current: number = i;
                function next() {
                    current = current + 1;
                    return current;
                }
                if (i < 1) { first = next; }
                else { second = next; }
                i = i + 1;
            }
            return () => first() + second();
        }
        const next = make();
        next() * 10 + next();
    "#;
    let module = vela_front::compile_source(
        Path::new("main.ts"),
        source,
        Options {
            use_type_evidence: true,
        },
    )
    .unwrap();
    let module = text::parse(&text::print(&module)).unwrap();
    assert_eq!(
        Rt::new().run_ir(module, vela_front::ENTRY).unwrap(),
        Value::Number(35.0)
    );
}

#[test]
fn verifier_rejects_a_wrong_fallback_type_and_unproven_number_operand() {
    let source = r#"
vela-ir 2
fn "add"
  slot ^0 %0 number annotation
  block ^0 %0 value
    guard number %0 then ^1 %0 else ^1 %0
  block ^1 %1 number
    %2 = number_add %1 %0
    %3 = box %2
    return %3
end
"#;
    let module = text::parse(source).unwrap();
    let errors = verify(&module).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("argument 0 has type Value"))
    );
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("undefined register %0"))
    );
    assert!(Rt::new().run_ir(module, "add").is_err());
}

#[test]
fn syntax_and_unsupported_features_report_errors() {
    let rt = Rt::new();
    let path = Path::new("example.js");
    let error = rt.run_source(path, "const invalid = ;").unwrap_err();
    assert!(error.to_string().starts_with("example.js:1:"));

    // An invalid regular expression literal is an early error, even where it never runs.
    let error = rt
        .run_source(path, "function f() { return 1; const x = /re(/; }")
        .unwrap_err();
    assert!(error.to_string().contains("SyntaxError: Invalid regular expression: /re(/"));
    let error = rt
        .run_source(path, "const f = () => x; f(); const x = 1;")
        .unwrap_err();
    assert!(error.to_string().contains("before initialization"), "{error}");
}
