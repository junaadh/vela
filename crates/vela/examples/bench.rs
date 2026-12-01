//! Throughput benchmark: each workload runs long enough that per-call setup is noise.
//! Reports nanoseconds per loop iteration (or per call for `fib_rec`).
use std::hint::black_box;
use std::path::Path;
use std::time::Instant;
use vela::{Options, Rt};
use vela_vm::{Limits, Program};

const WORKLOADS: &[(&str, u64, &str)] = &[
    (
        "num_loop",
        1_000_000,
        r#"
function run(n: number) {
    let s: number = 0;
    let i: number = 0;
    while (i < n) {
        s = s + i * 2;
        i = i + 1;
    }
    return s;
}
run(1000000);
"#,
    ),
    (
        "fib_rec",
        // calls made by fib(22)
        57_313,
        r#"
function fib(n: number): number {
    if (n < 2) { return n; }
    return fib(n - 1) + fib(n - 2);
}
fib(22);
"#,
    ),
    (
        "closure_call",
        200_000,
        r#"
function run(n: number) {
    let total: number = 0;
    const step = (x: number) => x + 3;
    let i: number = 0;
    while (i < n) {
        total = step(total);
        i = i + 1;
    }
    return total;
}
run(200000);
"#,
    ),
    (
        "str_concat",
        100_000,
        r#"
function run(n: number) {
    let last = "";
    let i: number = 0;
    while (i < n) {
        last = "item-" + i;
        i = i + 1;
    }
    return last;
}
run(100000);
"#,
    ),
];

fn main() -> Result<(), vela::Error> {
    let mut rt = Rt::new();
    rt.set_limits(Limits {
        steps: u64::MAX,
        ..Default::default()
    });
    let filter = std::env::args().nth(1);
    for &(name, iterations, source) in WORKLOADS {
        if filter.as_deref().is_some_and(|f| !name.contains(f)) {
            continue;
        }
        for use_type_evidence in [false, true] {
            let ir = vela_front::compile_source(
                Path::new("bench.ts"),
                source,
                Options { use_type_evidence },
            )?;
            let program = Program::new(ir)?;
            let expected = rt.call(&program, vela_front::ENTRY, &[])?;
            let mut best = f64::INFINITY;
            for _ in 0..5 {
                let start = Instant::now();
                let value = black_box(rt.call(&program, vela_front::ENTRY, &[])?);
                best = best.min(start.elapsed().as_secs_f64());
                assert_eq!(value, expected);
            }
            println!(
                "{name:<13} types={:<5} {:>8.2} ns/iter  ({:.2} ms total)",
                use_type_evidence,
                best * 1e9 / iterations as f64,
                best * 1e3,
            );
        }
    }
    Ok(())
}
