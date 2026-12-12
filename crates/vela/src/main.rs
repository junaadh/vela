use std::ffi::OsStr;
use std::path::Path;
use vela::diagnostic::Style;
use vela::lint::{Level, LintConfig};
use vela::{Error, Options, Rt, Value};

fn main() -> std::process::ExitCode {
    use std::io::IsTerminal;
    let style = Style {
        color: std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none(),
    };
    if let Err(error) = run(style) {
        eprintln!("{}", vela::diagnostic::render(error.as_ref(), style));
        std::process::ExitCode::FAILURE
    } else {
        std::process::ExitCode::SUCCESS
    }
}

const USAGE: &str = "usage: vela run [options] <file.js|file.ts>
       vela emit-ir [options] <file.js|file.ts>
       vela dis [options] <file.js|file.ts>
       vela run-ir <file.vir> [entry]

options:
  --no-types      run without typed code
  -A <lint>       allow a lint or group (pedantic, unused, strict, all)
  -W <lint>       warn on it
  -D <lint>       deny it (`-D warnings` denies every warning)";

/// Prints the lints the last compile reported.
fn report(rt: &Rt, style: Style) {
    for diagnostic in rt.take_diagnostics() {
        eprintln!("{}\n", vela::diagnostic::render_lint(&diagnostic, style));
    }
}

fn run(style: Style) -> Result<(), Error> {
    let mut args = std::env::args_os().skip(1);
    let command = args.next().ok_or(USAGE)?;
    let mut rt = Rt::new();
    if command == "run-ir" {
        let path = args.next().ok_or(USAGE)?;
        let entry = args.next();
        let entry = entry
            .as_deref()
            .unwrap_or_else(|| OsStr::new(vela_front::ENTRY));
        if args.next().is_some() {
            return Err(USAGE.into());
        }
        let result = rt.run_ir(
            vela_ir::text::parse(&std::fs::read_to_string(path)?)?,
            entry.to_str().ok_or("entry name must be Unicode")?,
        )?;
        print_result(result);
        return Ok(());
    }
    let mut lints = LintConfig::new();
    let mut path = None;
    while let Some(arg) = args.next() {
        let arg = arg.to_str().ok_or("arguments must be Unicode")?.to_string();
        let level = match arg.as_str() {
            "--no-types" => {
                rt.set_options(Options {
                    use_type_evidence: false,
                });
                continue;
            }
            "-A" => Level::Allow,
            "-W" => Level::Warn,
            "-D" => Level::Deny,
            _ if path.is_none() && !arg.starts_with('-') => {
                path = Some(arg);
                continue;
            }
            _ => return Err(USAGE.into()),
        };
        let name = args.next().ok_or(USAGE)?;
        lints.set(name.to_str().ok_or("lint names are Unicode")?, level)?;
    }
    rt.set_lints(lints);
    let path = path.ok_or(USAGE)?;
    let path = Path::new(&path);
    let compiled = rt.compile_file(path);
    report(&rt, style);
    let module = compiled?;
    match command.to_str() {
        Some("run") => print_result(rt.run_ir(module, vela_front::ENTRY)?),
        Some("emit-ir") => print!("{}", vela_ir::text::print(&module)),
        Some("dis") => print!("{}", vela::Program::new(module)?.disassemble()),
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn print_result(result: Value) {
    if result != Value::Undefined {
        println!("{}", String::from_utf16_lossy(&result.to_utf16()));
    }
}
