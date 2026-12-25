//! The benchmark workloads, shared by the `vela-bench` binary (a table against QuickJS
//! and `node --jitless`, plus instruction counters) and the Criterion bench
//! (`cargo bench -p vela-bench`, statistics and saved baselines for before/after changes).

use std::path::{Path, PathBuf};
use vela::{Limits, Options, Program, Rt, Value};
use vela_front::strip::strip_types;

pub struct Workload {
    pub name: &'static str,
    /// Iterations (or calls) the entry call performs, used to normalize times and counters.
    pub count: u64,
    /// The main TypeScript file; the entry call is appended to it.
    pub main: &'static str,
    /// Other files the main file imports, by file name.
    pub deps: &'static [(&'static str, &'static str)],
    pub call: &'static str,
    /// Edits that make the annotations wrong without changing what the program computes.
    pub wrong: &'static [(&'static str, &'static str)],
}

pub const WORKLOADS: &[Workload] = &[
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
        name: "objects",
        count: 1_000_000,
        main: include_str!("../workloads/objects.ts"),
        deps: &[],
        call: "run(1000000)",
        wrong: &[("run(n: number)", "run(n: string)")],
    },
    Workload {
        name: "arrays",
        count: 1_000_000,
        main: include_str!("../workloads/arrays.ts"),
        deps: &[],
        call: "run(1000000)",
        wrong: &[("run(n: number)", "run(n: string)")],
    },
    Workload {
        name: "classes",
        count: 1_000_000,
        main: include_str!("../workloads/classes.ts"),
        deps: &[],
        call: "run(1000000)",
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
pub enum Config {
    Untyped,
    Inferred,
    Typed,
    Wrong,
}

impl Config {
    pub const ALL: [Config; 4] = [
        Config::Untyped,
        Config::Inferred,
        Config::Typed,
        Config::Wrong,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Config::Untyped => "no types",
            Config::Inferred => "inferred",
            Config::Typed => "types",
            Config::Wrong => "wrong types",
        }
    }
}

pub type Error = Box<dyn std::error::Error>;

/// A runtime set up for `config`, with no step limit.
pub fn runtime(config: Config) -> Rt {
    let mut rt = Rt::new();
    rt.set_limits(Limits {
        steps: u64::MAX,
        ..Default::default()
    });
    rt.set_options(Options {
        use_type_evidence: config != Config::Untyped,
    });
    rt
}

/// Writes the workload for `config` into `dir` and compiles it with `rt`.
pub fn compile(rt: &Rt, workload: &Workload, config: Config, dir: &Path) -> Result<Program, Error> {
    let path = write_files(workload, config, dir)?;
    Ok(Program::new(rt.compile_file(&path)?)?)
}

/// Writes the workload's files for `config` and returns the main file's path.
pub fn write_files(workload: &Workload, config: Config, dir: &Path) -> Result<PathBuf, Error> {
    let mut main = if config == Config::Inferred {
        strip_types(workload.main).map_err(|refused| refused.message)?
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

/// The workload as one plain JavaScript script: dependencies first, without types, imports or
/// `export`, and without the entry call.
pub fn plain_script(workload: &Workload) -> String {
    let mut script = String::new();
    for &(_, source) in workload.deps {
        script.push_str(&strip(source));
    }
    script.push_str(&strip(workload.main));
    script
}

fn strip(source: &str) -> String {
    let source = strip_types(source).expect("the workloads are valid TypeScript");
    let mut out = String::new();
    for line in source.lines() {
        if line.trim_start().starts_with("import ") {
            continue;
        }
        let line = line.replacen("export ", "", 1);
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// `String(value)` for the values these workloads return.
pub fn js_string(value: &Value) -> String {
    match value {
        Value::Undefined => "undefined".into(),
        Value::Null => "null".into(),
        Value::Boolean(b) => b.to_string(),
        Value::Number(n) if n.fract() == 0.0 && n.abs() < 1e21 => format!("{n:.0}"),
        Value::Number(n) => n.to_string(),
        Value::String(units) => String::from_utf16_lossy(units),
        Value::Function => "function".into(),
        Value::Object(_) => "[object Object]".into(),
        Value::Array(_) => String::from_utf16_lossy(&value.to_utf16()),
        Value::BigInt(n) => n.to_string(),
    }
}
