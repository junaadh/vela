//! `vela build --no-runtime`: what a file exports as a library for C, by the system's C compiler (see
//! [vela_front::bare]).

use super::native::Compiler;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use vela::diagnostic::{Style, render};
use vela::{Error, LoaderConfig};

/// What is made, by the end of its name.
#[derive(PartialEq, Eq)]
enum Form {
    Static,
    Object,
    Source,
    Shared,
}

/// Makes `output`, or `lib<name>.a` here, and the header beside it, of the file `main`.
pub fn build(main: &Path, output: Option<&Path>, conditions: &[String], style: Style) -> Result<i32, Error> {
    let main = std::path::absolute(main)?;
    let stem = main.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let output = match output {
        Some(output) => output.to_owned(),
        None => PathBuf::from(format!("lib{stem}.a")),
    };
    let form = match output.extension().and_then(|extension| extension.to_str()) {
        Some("a") => Form::Static,
        Some("o") => Form::Object,
        Some("c") => Form::Source,
        Some("so" | "dylib") => Form::Shared,
        _ => return Err(format!("--output {}: a library for C ends in .a, .o, .c, .so or .dylib", output.display()).into()),
    };
    let loader = LoaderConfig { conditions: conditions.to_vec(), ..LoaderConfig::default() };
    let made = match vela_front::bare::compile(&main, &loader) {
        Ok(made) => made,
        Err(problems) => {
            for problem in &problems {
                eprintln!("{}\n", render(problem, style));
            }
            let count = problems.len();
            return Err(format!("{} cannot be without a runtime: {count} {}", main.display(), if count == 1 { "problem" } else { "problems" }).into());
        }
    };
    if let Some(folder) = output.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let named = output.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let header = output.with_file_name(format!("{}.h", named.strip_prefix("lib").filter(|_| matches!(form, Form::Static | Form::Shared)).unwrap_or(&named)));
    if form == Form::Source {
        std::fs::write(&output, &made.code)?;
    } else {
        let folder = tempfile::Builder::new().prefix("vela-bare-").tempdir()?;
        let source = folder.path().join("program.c");
        std::fs::write(&source, &made.code)?;
        let compiler = Compiler::find(folder.path())?;
        // What a number is must not hang on the machine: no operation is made of two.
        let mut arguments: Vec<OsString> = ["-std=c11", "-O3", "-fPIC", "-ffp-contract=off", "-fno-math-errno", "-fvisibility=hidden"].map(OsString::from).into();
        let object = folder.path().join("program.o");
        let last = std::path::absolute(&output)?;
        if form == Form::Shared {
            arguments.extend(["-shared".into(), "-o".into(), last.into(), source.into(), "-lm".into()]);
            compiler.run(&arguments)?;
        } else {
            let to = if form == Form::Object { &last } else { &object };
            arguments.extend(["-c".into(), "-o".into(), to.into(), source.into()]);
            compiler.run(&arguments)?;
        }
        if form == Form::Static {
            let _ = std::fs::remove_file(&output);
            let program = std::env::var_os("AR").unwrap_or_else(|| "ar".into());
            let made = std::process::Command::new(&program).arg("rcs").arg(&output).arg(&object).output();
            let made = made.map_err(|error| format!("cannot run `{}`: {error}", program.to_string_lossy()))?;
            if !made.status.success() {
                return Err(String::from_utf8_lossy(&made.stderr).into_owned().into());
            }
        }
    }
    std::fs::write(&header, &made.header)?;
    let size = std::fs::metadata(&output)?.len();
    println!("{}: {} for C, {} bytes, and {}", output.display(), made.functions.join(", "), size, header.display());
    Ok(0)
}
