//! Run each mode in its own process when comparing peak resident memory.

use std::fs;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rquickjs::function::Func;
use rquickjs::module::{Declarations, Exports, ModuleDef};
use rquickjs::{Context, Ctx, Function, Module, Runtime};
use vela::{Options, Program, Rt, Value};

type Result<T> = std::result::Result<T, vela::Error>;

const MAIN: &str = include_str!("../workloads/telemetry/main.ts");
const SCORER: &str = include_str!("../workloads/telemetry/telemetry.js");
const BATCHES: u32 = 10_000;
const WIDTH: u32 = 32;

#[derive(Clone, Copy)]
enum Mode {
    Generic,
    Inferred,
    Typed,
    QuickJs,
}

impl Mode {
    fn label(self) -> &'static str {
        match self {
            Self::Generic => "vela-generic",
            Self::Inferred => "vela-inferred",
            Self::Typed => "vela-typed",
            Self::QuickJs => "quickjs",
        }
    }

    fn without_annotations(self) -> bool {
        matches!(self, Self::Inferred | Self::QuickJs)
    }
}

struct Fixture(PathBuf);

impl Fixture {
    fn new(mode: Mode) -> Result<Self> {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let dir =
            std::env::temp_dir().join(format!("vela-host-app-{}-{nonce}", std::process::id()));
        fs::create_dir(&dir)?;
        let fixture = Self(dir);
        let main = if mode.without_annotations() {
            MAIN.replace(": number", "")
        } else {
            MAIN.to_owned()
        };
        fs::write(fixture.0.join("main.ts"), main)?;
        fs::write(fixture.0.join("telemetry.js"), SCORER)?;
        Ok(fixture)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn weight(route: &str) -> f64 {
    match route {
        "api" => 72.0,
        "worker" => 161.0,
        "sync" => 215.0,
        _ => f64::NAN,
    }
}

struct TelemetryHost;

impl ModuleDef for TelemetryHost {
    fn declare(declarations: &Declarations<'_>) -> rquickjs::Result<()> {
        declarations.declare("weight")?;
        Ok(())
    }

    fn evaluate<'js>(_: &Ctx<'js>, exports: &Exports<'js>) -> rquickjs::Result<()> {
        exports.export("weight", Func::from(|route: String| weight(&route)))?;
        Ok(())
    }
}

struct Measurement {
    startup: Duration,
    steady: Duration,
    checksum: u64,
}

fn measure(
    startup: Duration,
    expected: u64,
    mut run: impl FnMut() -> Result<f64>,
) -> Result<Measurement> {
    let check = |actual| {
        if actual == expected as f64 {
            Ok(())
        } else {
            Err(format!(
                "expected telemetry checksum {expected}, got {actual}"
            ))
        }
    };
    check(run()?)?;
    let mut times = [Duration::ZERO; 5];
    for time in &mut times {
        let start = Instant::now();
        let result = black_box(run()?);
        *time = start.elapsed();
        check(result)?;
    }
    times.sort_unstable();
    Ok(Measurement {
        startup,
        steady: times[2],
        checksum: expected,
    })
}

fn benchmark(mode: Mode, batches: u32, width: u32) -> Result<Measurement> {
    let fixture = Fixture::new(mode)?;
    let expected = reference_checksum(batches, width);
    let start = Instant::now();
    match mode {
        Mode::QuickJs => quickjs(&fixture.0, start, batches, width, expected),
        _ => {
            let mut rt = Rt::new();
            rt.module("telemetry_host").function("weight", weight)?;
            rt.set_options(Options {
                use_type_evidence: !matches!(mode, Mode::Generic),
            });
            let ir = rt.compile_file(fixture.0.join("main.ts"))?;
            let entry = ir
                .functions
                .iter()
                .find(|function| function.name.ends_with(":run"))
                .ok_or("missing telemetry entry function")?
                .name
                .clone();
            let program = Program::new(ir)?;
            rt.call(&program, vela::ENTRY, &[])?;
            measure(start.elapsed(), expected, || {
                let args = [Value::Number(batches.into()), Value::Number(width.into())];
                match rt.call(&program, &entry, &args)? {
                    Value::Number(value) => Ok(value),
                    other => {
                        Err(format!("expected numeric telemetry checksum, got {other:?}").into())
                    }
                }
            })
        }
    }
}

fn quickjs(
    path: &Path,
    start: Instant,
    batches: u32,
    width: u32,
    expected: u64,
) -> Result<Measurement> {
    let runtime = Runtime::new()?;
    let context = Context::full(&runtime)?;
    context.with(|ctx| {
        let setup = || -> rquickjs::Result<Function<'_>> {
            Module::declare_def::<TelemetryHost, _>(ctx.clone(), "telemetry_host")?;
            Module::declare(
                ctx.clone(),
                "telemetry.js",
                fs::read(path.join("telemetry.js"))?,
            )?;
            let main = Module::declare(ctx.clone(), "main.js", fs::read(path.join("main.ts"))?)?;
            let (main, evaluation) = main.eval()?;
            evaluation.finish::<()>()?;
            main.namespace()?.get("run")
        };
        let describe = |error: rquickjs::Error| {
            if matches!(error, rquickjs::Error::Exception) {
                format!("QuickJS: {:?}", ctx.catch())
            } else {
                format!("QuickJS: {error}")
            }
        };
        let run = setup().map_err(describe)?;
        measure(start.elapsed(), expected, || {
            Ok(run.call((batches, width)).map_err(describe)?)
        })
    })
}

fn reference_checksum(batches: u32, width: u32) -> u64 {
    let mut checksum = 0;
    let mut sample = 0u8;
    let thresholds = [72, 161, 215];
    for batch in 0..batches {
        for _ in 0..width {
            sample = sample.wrapping_add(17);
            checksum += if sample < thresholds[batch as usize % 3] {
                1
            } else {
                3
            };
        }
    }
    checksum
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn peak_rss_bytes() -> std::io::Result<Option<u64>> {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    // The buffer is writable, and getrusage initializes it on success.
    let bytes = unsafe {
        if libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        usage.assume_init().ru_maxrss as u64
    };
    // Darwin reports bytes. Linux reports KiB.
    Ok(Some(if cfg!(target_os = "linux") {
        bytes * 1024
    } else {
        bytes
    }))
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn peak_rss_bytes() -> std::io::Result<Option<u64>> {
    Ok(None)
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mode = match args.next().as_deref() {
        Some("vela-generic") => Mode::Generic,
        Some("vela-inferred") => Mode::Inferred,
        Some("vela-typed") => Mode::Typed,
        Some("quickjs") => Mode::QuickJs,
        _ => return Err("usage: host_app <vela-generic|vela-inferred|vela-typed|quickjs>".into()),
    };
    if args.next().is_some() {
        return Err("expected one benchmark mode".into());
    }
    let measurement = benchmark(mode, BATCHES, WIDTH)?;
    let rate = f64::from(BATCHES) * f64::from(WIDTH) / measurement.steady.as_secs_f64();
    let rss = peak_rss_bytes()?.map_or_else(|| "unavailable".to_owned(), |bytes| bytes.to_string());
    println!(
        "{} startup={:?} median={:?} samples/s={rate:.0} peak_rss_bytes={rss} checksum={}",
        mode.label(),
        measurement.startup,
        measurement.steady,
        measurement.checksum,
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telemetry_workload_matches_reference_in_each_mode() -> Result<()> {
        for mode in [Mode::Generic, Mode::Inferred, Mode::Typed, Mode::QuickJs] {
            benchmark(mode, 9, 19)?;
        }
        Ok(())
    }
}
