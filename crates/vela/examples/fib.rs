use std::hint::black_box;
use std::path::Path;
use std::time::{Duration, Instant};
use vela::{Options, Rt, Value};
use vela_ir::{Op, Terminator};
use vela_vm::Program;

const SOURCE: &str = r#"
function fib(n: number) {
    let a: number = 0;
    let b: number = 1;
    let i = 0;
    while (i < n) {
        let next = a + b;
        a = b;
        b = next;
        i = i + 1;
    }
    return a;
}
fib(70);
"#;

fn measure(iterations: u32, mut operation: impl FnMut()) -> Duration {
    let start = Instant::now();
    for _ in 0..iterations {
        operation();
    }
    start.elapsed() / iterations
}

fn main() -> Result<(), vela::Error> {
    let rt = Rt::new();
    let mut addition_sites = 0;
    for use_type_evidence in [false, true] {
        let compile = || {
            vela_front::compile_source(Path::new("fib.ts"), SOURCE, Options { use_type_evidence })
                .unwrap()
        };
        let ir = compile();
        let guards = ir
            .functions
            .iter()
            .flat_map(|function| &function.blocks)
            .filter(|block| matches!(block.terminator, Terminator::Guard { .. }))
            .count();
        if !use_type_evidence {
            addition_sites = ir
                .functions
                .iter()
                .flat_map(|function| &function.blocks)
                .flat_map(|block| &block.instructions)
                .filter(|instruction| matches!(instruction.op, Op::JsAdd(..)))
                .count();
        }
        let program = Program::new(ir)?;
        let call = || rt.call(&program, vela_front::ENTRY, &[]).unwrap();
        assert_eq!(call(), Value::Number(190_392_490_709_135.0));
        let steady = measure(2_000, || {
            black_box(call());
        });
        let startup = measure(500, || {
            black_box(Program::new(compile()).unwrap());
        });
        let throughput = 1.0 / steady.as_secs_f64();
        println!(
            "evidence={use_type_evidence} compile+verify={startup:?} run={steady:?} ({throughput:.0}/s) guards={guards} js_add sites={addition_sites}"
        );
    }

    let mut rt = Rt::new();
    rt.module("bench")
        .function("echo", |value: &str| value.len() as f64)?;
    let compile = |name, source| {
        Program::new(
            vela_front::compile_source(Path::new(name), source, Options::default()).unwrap(),
        )
        .unwrap()
    };
    let host = compile("host.ts", r#"import { echo } from "bench"; echo("hello");"#);
    let baseline = compile("baseline.ts", r#""hello"; 5;"#);
    for (label, program) in [("host call", &host), ("baseline run", &baseline)] {
        assert_eq!(
            rt.call(program, vela_front::ENTRY, &[])?,
            Value::Number(5.0)
        );
        let duration = measure(20_000, || {
            black_box(rt.call(program, vela_front::ENTRY, &[]).unwrap());
        });
        println!("{label}={duration:?}");
    }
    Ok(())
}
