use std::ffi::OsStr;
use std::path::Path;
use vela::{Error, Options, Rt, Value};

fn main() -> std::process::ExitCode {
    if let Err(error) = run() {
        use std::io::IsTerminal;
        let style = vela::diagnostic::Style {
            color: std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none(),
        };
        eprintln!("{}", vela::diagnostic::render(error.as_ref(), style));
        std::process::ExitCode::FAILURE
    } else {
        std::process::ExitCode::SUCCESS
    }
}

fn run() -> Result<(), Error> {
    let usage = "usage: vela run [--no-types] <file.js|file.ts>\n       vela emit-ir [--no-types] <file.js|file.ts>\n       vela dis [--no-types] <file.js|file.ts>\n       vela run-ir <file.vir> [entry]";
    let mut args = std::env::args_os().skip(1);
    let command = args.next().ok_or(usage)?;
    let mut path = args.next().ok_or(usage)?;
    let mut rt = Rt::new();
    if command != "run-ir" && path == "--no-types" {
        rt.set_options(Options {
            use_type_evidence: false,
        });
        path = args.next().ok_or(usage)?;
    }
    let path = Path::new(&path);
    let result = match command.to_str() {
        Some("run") if args.next().is_none() => rt.run(path)?,
        Some("emit-ir") if args.next().is_none() => {
            print!("{}", vela_ir::text::print(&rt.compile_file(path)?));
            return Ok(());
        }
        Some("dis") if args.next().is_none() => {
            let program = vela::Program::new(rt.compile_file(path)?)?;
            print!("{}", program.disassemble());
            return Ok(());
        }
        Some("run-ir") => {
            let entry = args.next();
            let entry = entry
                .as_deref()
                .unwrap_or_else(|| OsStr::new(vela_front::ENTRY));
            if args.next().is_some() {
                return Err(usage.into());
            }
            rt.run_ir(
                vela_ir::text::parse(&std::fs::read_to_string(path)?)?,
                entry.to_str().ok_or("entry name must be Unicode")?,
            )?
        }
        _ => return Err(usage.into()),
    };
    if result != Value::Undefined {
        println!("{}", String::from_utf16_lossy(&result.to_utf16()));
    }
    Ok(())
}
