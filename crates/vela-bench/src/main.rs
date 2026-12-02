//! Vela with specialization disabled, with inference alone, and with correct or wrong
//! annotations, against embedded QuickJS and V8's interpreter (`node --jitless`).
//!
//! ```sh
//! cargo run --release -p vela-bench            # every workload
//! cargo run --release -p vela-bench -- fib     # workloads whose name contains "fib"
//! ```
//!
//! Times are the best of five runs, in nanoseconds per iteration (per call for `fib_rec`).
//! Each workload is one call into the engine that runs long enough (10^6 to 10^7 iterations)
//! for per-call setup to be noise. Counters come from one extra run with counting turned on.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;
use vela::{Limits, Options, Program, Rt, Stats, Value};

struct Workload {
    name: &'static str,
    /// Iterations (or calls) the entry call performs, used to normalize times and counters.
    count: u64,
    /// The main TypeScript file; the entry call is appended to it.
    main: &'static str,
    /// Other files the main file imports, by file name.
    deps: &'static [(&'static str, &'static str)],
    call: &'static str,
    /// Edits that make the annotations wrong without changing what the program computes.
    wrong: &'static [(&'static str, &'static str)],
}

const WORKLOADS: &[Workload] = &[
    Workload {
        name: "num_loop",
        count: 10_000_000,
        main: include_str!("../workloads/num_loop.ts"),
        deps: &[],
        call: "run(10000000)",
        wrong: &[("run(n: number)", "run(n: string)")],
    },
    Workload {
        name: "fib_rec",
        // calls made by fib(27)
        count: 635_621,
        main: include_str!("../workloads/fib_rec.ts"),
        deps: &[],
        call: "fib(27)",
        wrong: &[("fib(n: number)", "fib(n: string)")],
    },
    Workload {
        name: "closure_call",
        count: 2_000_000,
        main: include_str!("../workloads/closure_call.ts"),
        deps: &[],
        call: "run(2000000)",
        wrong: &[("(x: number)", "(x: string)")],
    },
    Workload {
        name: "str_concat",
        count: 1_000_000,
        main: include_str!("../workloads/str_concat.ts"),
        deps: &[],
        call: "run(1000000)",
        wrong: &[("run(n: number)", "run(n: string)")],
    },
    Workload {
        name: "ts_calls_js",
        count: 2_000_000,
        main: include_str!("../workloads/ts_calls_js.ts"),
        deps: &[("scale.js", include_str!("../workloads/scale.js"))],
        call: "run(2000000)",
        wrong: &[("run(n: number)", "run(n: string)")],
    },
    Workload {
        name: "str_build",
        count: 10_000,
        main: include_str!("../workloads/str_build.ts"),
        deps: &[],
        call: "run(10000)",
        wrong: &[("run(n: number)", "run(n: string)")],
    },
];

#[derive(Clone, Copy, PartialEq)]
enum Config {
    Untyped,
    Inferred,
    Typed,
    Wrong,
}

impl Config {
    const ALL: [Config; 4] = [
        Config::Untyped,
        Config::Inferred,
        Config::Typed,
        Config::Wrong,
    ];

    fn label(self) -> &'static str {
        match self {
            Config::Untyped => "no types",
            Config::Inferred => "inferred",
            Config::Typed => "types",
            Config::Wrong => "wrong types",
        }
    }
}

type Error = Box<dyn std::error::Error>;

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

/// Writes the workload's files for `config` and returns the main file's path.
fn write_files(workload: &Workload, config: Config, dir: &Path) -> Result<PathBuf, Error> {
    let mut main = if config == Config::Inferred {
        strip_annotations(workload.main)
    } else {
        workload.main.to_owned()
    };
    if config == Config::Wrong {
        for &(from, to) in workload.wrong {
            if !main.contains(from) {
                return Err(
                    format!("{}: wrong-types edit {from:?} not found", workload.name).into(),
                );
            }
            main = main.replace(from, to);
        }
    }
    main.push_str(workload.call);
    main.push_str(";\n");
    for &(name, source) in workload.deps {
        std::fs::write(dir.join(name), source)?;
    }
    let path = dir.join(format!("{}.ts", workload.name));
    std::fs::write(&path, main)?;
    Ok(path)
}

fn run_vela(workload: &Workload, config: Config, dir: &Path) -> Result<(Measured, Stats), Error> {
    let mut rt = Rt::new();
    rt.set_limits(Limits {
        steps: u64::MAX,
        ..Default::default()
    });
    rt.set_options(Options {
        use_type_evidence: config != Config::Untyped,
    });
    let path = write_files(workload, config, dir)?;
    let program = Program::new(rt.compile_file(&path)?)?;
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

/// The workload as one plain JavaScript script: dependencies first, without types, imports or
/// `export`, and without the entry call.
fn plain_script(workload: &Workload) -> String {
    let mut script = String::new();
    for &(_, source) in workload.deps {
        script.push_str(&strip(source));
    }
    script.push_str(&strip(workload.main));
    script
}

fn strip(source: &str) -> String {
    let mut out = String::new();
    for line in source.lines() {
        if line.trim_start().starts_with("import ") {
            continue;
        }
        let line = line.replacen("export ", "", 1);
        out.push_str(&line);
        out.push('\n');
    }
    strip_annotations(&out)
}

// The benchmark fixtures only use these three primitive annotation spellings.
fn strip_annotations(source: &str) -> String {
    source
        .replace(": number", "")
        .replace(": string", "")
        .replace(": boolean", "")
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

fn node_version() -> Option<String> {
    let output = Command::new("node").arg("--version").output().ok()?;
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
    let output = Command::new("node").arg("--jitless").arg(&path).output()?;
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

/// `String(value)` for the values these workloads return.
fn js_string(value: &Value) -> String {
    match value {
        Value::Undefined => "undefined".into(),
        Value::Null => "null".into(),
        Value::Boolean(b) => b.to_string(),
        Value::Number(n) if n.fract() == 0.0 && n.abs() < 1e21 => format!("{n:.0}"),
        Value::Number(n) => n.to_string(),
        Value::String(units) => String::from_utf16_lossy(units),
        Value::Function => "function".into(),
    }
}
