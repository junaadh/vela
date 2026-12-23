//! Vela with specialization disabled, with inference alone, and with correct or wrong
//! annotations, against embedded QuickJS and V8's interpreter (`node --jitless`).
//!
//! ```sh
//! cargo run --release -p vela-bench            # every workload
//! cargo run --release -p vela-bench -- fib     # workloads whose name contains "fib"
//! ```
//!
//! For Vela alone with statistics and saved baselines, use the Criterion bench instead
//! (`benches/workloads.rs`).
//!
//! Times are the best of five runs, in nanoseconds per iteration (per call for `fib_rec`).
//! Each workload is one call into the engine that runs long enough (10^6 to 10^7 iterations)
//! for per-call setup to be noise. Counters come from one extra run with counting turned on.

use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;
use std::time::Instant;
use vela::Stats;
use vela_bench::{Config, Error, WORKLOADS, Workload, compile, js_string, plain_script, runtime};

struct Measured {
    ns: f64,
    result: String,
}

fn main() -> Result<(), Error> {
    let filter = std::env::args().nth(1);
    let dir = std::env::temp_dir().join(format!("vela-bench-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let outcome = run_all(filter.as_deref(), &dir);
    let _ = std::fs::remove_dir_all(&dir);
    outcome
}

fn run_all(filter: Option<&str>, dir: &Path) -> Result<(), Error> {
    let node = node_version();
    let mut times = String::new();
    let mut counters = String::new();
    writeln!(
        times,
        "{:<13} {:>10} {:>10} {:>10} {:>12} {:>10} {:>13}",
        "ns/iter", "no types", "inferred", "types", "wrong types", "quickjs", "node jitless"
    )?;
    writeln!(
        counters,
        "{:<13} {:<12} {:>9} {:>9} {:>9} {:>9} {:>9} {:>14}",
        "per iter", "config", "insns", "typed", "generic", "guards", "calls", "guard failures"
    )?;

    for workload in WORKLOADS {
        if filter.is_some_and(|f| !workload.name.contains(f)) {
            continue;
        }
        eprintln!("running {}...", workload.name);
        let mut vela = Vec::new();
        for config in Config::ALL {
            let (measured, stats) = run_vela(workload, config, dir)?;
            let per = |n: u64| n as f64 / workload.count as f64;
            writeln!(
                counters,
                "{:<13} {:<12} {:>9.2} {:>9.2} {:>9.2} {:>9.2} {:>9.2} {:>14}",
                workload.name,
                config.label(),
                per(stats.instructions),
                per(stats.typed_ops),
                per(stats.generic_ops),
                per(stats.guards),
                per(stats.calls + stats.host_calls),
                stats.guard_failures,
            )?;
            vela.push(measured);
        }
        for measured in &vela[1..] {
            if measured.result != vela[0].result {
                return Err(format!(
                    "{}: result {} differs from untyped {}",
                    workload.name, measured.result, vela[0].result
                )
                .into());
            }
        }
        let quickjs = run_quickjs(workload)?;
        check(workload, "quickjs", &quickjs, &vela[0])?;
        let node = match node {
            Some(_) => {
                let measured = run_node(workload, dir)?;
                check(workload, "node", &measured, &vela[0])?;
                format!("{:>13.2}", measured.ns / workload.count as f64)
            }
            None => format!("{:>13}", "-"),
        };
        let per = |m: &Measured| m.ns / workload.count as f64;
        writeln!(
            times,
            "{:<13} {:>10.2} {:>10.2} {:>10.2} {:>12.2} {:>10.2} {node}",
            workload.name,
            per(&vela[0]),
            per(&vela[1]),
            per(&vela[2]),
            per(&vela[3]),
            per(&quickjs),
        )?;
    }

    println!("{times}");
    println!("{counters}");
    match node {
        Some(version) => println!("node {version} with --jitless"),
        None => println!("node not found; skipped the V8 interpreter column"),
    }
    Ok(())
}

fn check(
    workload: &Workload,
    engine: &str,
    measured: &Measured,
    vela: &Measured,
) -> Result<(), Error> {
    if measured.result == vela.result {
        Ok(())
    } else {
        Err(format!(
            "{}: {engine} returned {}, Vela returned {}",
            workload.name, measured.result, vela.result
        )
        .into())
    }
}

fn run_vela(workload: &Workload, config: Config, dir: &Path) -> Result<(Measured, Stats), Error> {
    let rt = runtime(config);
    let program = compile(&rt, workload, config, dir)?;
    let call = || rt.call(&program, vela::ENTRY, &[]);
    let result = js_string(&call()?);
    let mut best = f64::INFINITY;
    for _ in 0..5 {
        let start = Instant::now();
        let value = std::hint::black_box(call()?);
        best = best.min(start.elapsed().as_secs_f64());
        debug_assert_eq!(js_string(&value), result);
    }
    rt.set_counting(true);
    call()?;
    let stats = rt.stats();
    rt.set_counting(false);
    Ok((
        Measured {
            ns: best * 1e9,
            result,
        },
        stats,
    ))
}

fn run_quickjs(workload: &Workload) -> Result<Measured, Error> {
    use rquickjs::{Context, FromJs, Runtime, convert::Coerced};
    let runtime = Runtime::new()?;
    let context = Context::full(&runtime)?;
    context.with(|ctx| -> Result<Measured, Error> {
        let describe = |error: rquickjs::Error| -> Error {
            let detail = ctx.catch();
            format!("quickjs: {error}: {detail:?}").into()
        };
        ctx.eval::<(), _>(plain_script(workload))
            .map_err(describe)?;
        let mut best = f64::INFINITY;
        let mut result = String::new();
        for _ in 0..5 {
            let start = Instant::now();
            let value: rquickjs::Value = ctx.eval(workload.call).map_err(describe)?;
            best = best.min(start.elapsed().as_secs_f64());
            result = Coerced::<String>::from_js(&ctx, value).map_err(describe)?.0;
        }
        Ok(Measured {
            ns: best * 1e9,
            result,
        })
    })
}

/// Homebrew's Node where there is one: the one on the `PATH` may be an older one.
fn node() -> &'static str {
    let installed = "/opt/homebrew/bin/node";
    if Path::new(installed).exists() { installed } else { "node" }
}

fn node_version() -> Option<String> {
    let output = Command::new(node()).arg("--version").output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn run_node(workload: &Workload, dir: &Path) -> Result<Measured, Error> {
    let script = format!(
        "{}\nlet best = Infinity, result;\nfor (let k = 0; k < 5; k++) {{\n    const start = process.hrtime.bigint();\n    result = {};\n    best = Math.min(best, Number(process.hrtime.bigint() - start));\n}}\nconsole.log(best + \" \" + String(result));\n",
        plain_script(workload),
        workload.call
    );
    let path = dir.join(format!("{}.node.js", workload.name));
    std::fs::write(&path, script)?;
    let output = Command::new(node()).arg("--jitless").arg(&path).output()?;
    if !output.status.success() {
        return Err(format!("node: {}", String::from_utf8_lossy(&output.stderr)).into());
    }
    let stdout = String::from_utf8(output.stdout)?;
    let (ns, result) = stdout
        .trim()
        .split_once(' ')
        .ok_or("node: unexpected output")?;
    Ok(Measured {
        ns: ns.parse()?,
        result: result.to_string(),
    })
}

