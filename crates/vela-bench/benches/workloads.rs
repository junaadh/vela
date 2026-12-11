//! Vela's workloads under Criterion: every configuration, plus embedded QuickJS.
//!
//! ```sh
//! cargo bench -p vela-bench                              # everything
//! cargo bench -p vela-bench -- fib_rec                   # one workload
//! cargo bench -p vela-bench -- --save-baseline before    # keep a baseline...
//! cargo bench -p vela-bench -- --baseline before         # ...and compare a change to it
//! cargo bench -p vela-bench --no-default-features        # the `match` loop instead
//! ```
//!
//! One sample is one entry call, which runs the workload's whole loop (10^4 to 10^7
//! iterations). Throughput is in those iterations, so Criterion's "elem/s" is iterations
//! per second; the time per iteration is the reported time divided by `count`.
//! `node --jitless` and the instruction counters stay in the `vela-bench` binary.

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use std::hint::black_box;
use std::time::Duration;
use vela_bench::{Config, WORKLOADS, compile, js_string, plain_script, runtime};

fn workloads(c: &mut Criterion) {
    let dir = std::env::temp_dir().join(format!("vela-criterion-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    for workload in WORKLOADS {
        let mut group = c.benchmark_group(workload.name);
        group.throughput(Throughput::Elements(workload.count));
        // Each sample runs milliseconds of work: few samples are enough.
        group.sample_size(20);
        group.warm_up_time(Duration::from_secs(1));
        group.measurement_time(Duration::from_secs(4));
        let mut expected = None;
        for config in Config::ALL {
            let rt = runtime(config);
            let program = compile(&rt, workload, config, &dir).expect("compile");
            let call = || rt.call(&program, vela::ENTRY, &[]).expect("run");
            // Every configuration must compute what the untyped one does.
            let result = js_string(&call());
            let expected = expected.get_or_insert_with(|| result.clone());
            assert_eq!(&result, expected, "{}: {} differs", workload.name, config.label());
            group.bench_function(BenchmarkId::new("vela", config.label()), |b| {
                b.iter(|| black_box(call()))
            });
        }
        bench_quickjs(&mut group, workload, expected.as_deref().unwrap_or_default());
        group.finish();
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn bench_quickjs(
    group: &mut criterion::BenchmarkGroup<'_, criterion::measurement::WallTime>,
    workload: &vela_bench::Workload,
    expected: &str,
) {
    use rquickjs::{Context, FromJs, Runtime, convert::Coerced};
    let runtime = Runtime::new().expect("quickjs runtime");
    let context = Context::full(&runtime).expect("quickjs context");
    context.with(|ctx| {
        ctx.eval::<(), _>(plain_script(workload)).expect("quickjs script");
        let value: rquickjs::Value = ctx.eval(workload.call).expect("quickjs call");
        let result = Coerced::<String>::from_js(&ctx, value).expect("quickjs result").0;
        assert_eq!(result, expected, "{}: quickjs differs", workload.name);
        group.bench_function("quickjs", |b| {
            b.iter(|| black_box(ctx.eval::<rquickjs::Value, _>(workload.call).expect("quickjs call")))
        });
    });
}

criterion_group!(benches, workloads);
criterion_main!(benches);
