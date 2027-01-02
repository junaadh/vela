//! `vela build --no-runtime`: what a file exports as a library for C, by the system's C compiler (see
//! [vela_front::bare]).

use super::native::Compiler;
use serde::Deserialize;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use vela::diagnostic::{Style, render};
use vela::{Error, LoaderConfig};
use vela_front::bare::Made;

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
    let output = match output {
        Some(output) => output.to_owned(),
        None => PathBuf::from(format!("lib{}.a", main.file_stem().unwrap_or_default().to_string_lossy())),
    };
    // Said before the rest, as the program is not to blame.
    Form::of(&output)?;
    let made = compiled(&main, conditions, style)?;
    is_library(&made, &main)?;
    write(&made, &output)?;
    Ok(0)
}

/// The C of `main`, or what is wrong, which is told.
fn compiled(main: &Path, conditions: &[String], style: Style) -> Result<Made, Error> {
    let loader = LoaderConfig { conditions: conditions.to_vec(), ..LoaderConfig::default() };
    vela_front::bare::compile(main, &loader).map_err(|problems| {
        for problem in &problems {
            eprintln!("{}\n", render(problem, style));
        }
        let count = problems.len();
        format!("{} cannot be without a runtime: {count} {}", main.display(), if count == 1 { "problem" } else { "problems" }).into()
    })
}

impl Form {
    fn of(output: &Path) -> Result<Self, Error> {
        Ok(match output.extension().and_then(|extension| extension.to_str()) {
            Some("a") => Form::Static,
            Some("o") => Form::Object,
            Some("c") => Form::Source,
            Some("so" | "dylib") => Form::Shared,
            _ => return Err(format!("{}: a library for C ends in .a, .o, .c, .so or .dylib", output.display()).into()),
        })
    }
}

/// A library leaves it to the program to have a `main`.
fn is_library(made: &Made, main: &Path) -> Result<(), Error> {
    if made.starts { Err(format!("{} exports main, where a program starts, and this is a library: name the program in executables of build.ts", main.display()).into()) } else { Ok(()) }
}

/// For the C compiler: what a number is must not hang on the machine, so no operation is made of two.
const FLAGS: [&str; 3] = ["-std=c11", "-ffp-contract=off", "-fno-math-errno"];

/// What tells the C compiler to leave the registers for fractions alone.
const WITHOUT_FRACTIONS: [&str; 4] = ["-mgeneral-regs-only", "-mno-sse", "-msoft-float", "-mno-fp"];

/// Writes `made` as `output`, and its header beside it.
fn write(made: &Made, output: &Path) -> Result<(), Error> {
    let form = Form::of(output)?;
    if let Some(folder) = output.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let named = output.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let header = output.with_file_name(format!("{}.h", named.strip_prefix("lib").filter(|_| matches!(form, Form::Static | Form::Shared)).unwrap_or(&named)));
    if form == Form::Source {
        std::fs::write(output, &made.code)?;
    } else {
        let folder = tempfile::Builder::new().prefix("vela-bare-").tempdir()?;
        let source = folder.path().join("program.c");
        std::fs::write(&source, &made.code)?;
        let compiler = Compiler::find(folder.path())?;
        let mut arguments: Vec<OsString> = FLAGS.into_iter().chain(["-O3", "-fPIC", "-fvisibility=hidden"]).map(OsString::from).collect();
        let object = folder.path().join("program.o");
        let last = std::path::absolute(output)?;
        if form == Form::Shared {
            arguments.extend(["-shared".into(), "-o".into(), last.into(), source.into(), "-lm".into()]);
            compiler.run(&arguments)?;
        } else {
            let to = if form == Form::Object { &last } else { &object };
            arguments.extend(["-c".into(), "-o".into(), to.into(), source.into()]);
            compiler.run(&arguments)?;
        }
        if form == Form::Static {
            let _ = std::fs::remove_file(output);
            let program = std::env::var_os("AR").unwrap_or_else(|| "ar".into());
            let run = std::process::Command::new(&program).arg("rcs").arg(output).arg(&object).output();
            let run = run.map_err(|error| format!("cannot run `{}`: {error}", program.to_string_lossy()))?;
            if !run.status.success() {
                return Err(String::from_utf8_lossy(&run.stderr).into_owned().into());
            }
        }
    }
    std::fs::write(&header, &made.header)?;
    let size = std::fs::metadata(output)?.len();
    let names: Vec<&str> = made.functions.iter().map(|function| function.name.as_str()).collect();
    println!("{}: {} for C, {size} bytes, and {}", output.display(), names.join(", "), header.display());
    Ok(())
}

/// What `vela:build_run` asks for: the library that the package in the working directory is.
#[derive(Deserialize)]
struct Asked {
    main: PathBuf,
    /// For C; none when it is made only for the packages that depend on it.
    outputs: Vec<PathBuf>,
    /// What `main` exports besides functions, each by its name and its value in JavaScript.
    constants: Vec<(String, String)>,
}

/// The name of it among the package's C libraries.
const LIBRARY: &str = "library";

/// Makes the library that `asked`, JSON, says: for C, and `.vela/gen/library.standin.js`, which other packages
/// read in place of its main file.
pub fn module(asked: &str, style: Style) -> Result<i32, Error> {
    let Asked { main, outputs, constants } = serde_json::from_str(asked).map_err(|error| format!("library: {error}"))?;
    let main = std::path::absolute(main)?;
    let made = compiled(&main, &[], style)?;
    is_library(&made, &main)?;
    for output in &outputs {
        write(&made, output)?;
    }
    if let Some(function) = made.functions.iter().find(|function| function.objects) {
        return Err(format!("{}: {} takes an object, which only C and the package itself can give it: export it from a file of its own", main.display(), function.name).into());
    }
    let folder = Path::new(".vela/native").join(LIBRARY);
    std::fs::create_dir_all(&folder)?;
    let (source, header, types) = (folder.join("program.c"), folder.join("library.h"), folder.join("library.d.ts"));
    for (path, text) in [(&source, &made.code), (&header, &made.header), (&types, &made.declarations)] {
        // One that is as it was is not compiled again.
        if std::fs::read(path).ok().as_deref() != Some(text.as_bytes()) {
            std::fs::write(path, text)?;
        }
    }
    let library = serde_json::json!({
        "name": format!("#{LIBRARY}"),
        "types": types,
        "module": {
            "header": header,
            "sources": [source],
            "flags": FLAGS,
            "level": "speed",
            "linux": { "link": { "libraries": ["m"] } },
        },
    });
    let code = super::native::module(&library.to_string(), style)?;
    if code != 0 {
        return Ok(code);
    }
    // It is read as the main file, and so imports from there.
    let root = std::env::current_dir()?;
    let depth = main.parent().and_then(|folder| folder.strip_prefix(&root).ok()).map_or(0, |folder| folder.components().count());
    let mut text = format!("// Made by `vela build`: calls the machine code of this package.\nimport * as library from './{}.vela/gen/{LIBRARY}.js';\n", "../".repeat(depth));
    for function in &made.functions {
        let (names, given): (Vec<String>, Vec<String>) = function
            .arrays
            .iter()
            .enumerate()
            .map(|(at, array)| (format!("a{at}"), if *array { format!("a{at}, a{at}.length") } else { format!("a{at}") }))
            .unzip();
        writeln!(text, "export function {0}({1}) {{ return library.{0}({2}); }}", function.name, names.join(", "), given.join(", "))?;
    }
    for (name, value) in &constants {
        writeln!(text, "export const {name} = {value};")?;
    }
    std::fs::write(Path::new(".vela/gen").join(format!("{LIBRARY}.standin.js")), text)?;
    Ok(0)
}

/// What `vela:build_run` asks for: an executable without a runtime, of the package in the working directory.
#[derive(Deserialize)]
struct Program {
    main: PathBuf,
    output: PathBuf,
    conditions: Vec<String>,
    sources: Vec<String>,
    entry: Option<String>,
    target: Option<String>,
    flags: Vec<String>,
    script: Option<PathBuf>,
    args: Vec<String>,
}

/// Makes the executable that `asked`, JSON, says: the functions of its main file, with its C and assembly.
pub fn executable(asked: &str, style: Style) -> Result<i32, Error> {
    let Program { main, output, conditions, sources, entry, target, flags, script, args } = serde_json::from_str(asked).map_err(|error| format!("executable: {error}"))?;
    let made = compiled(&std::path::absolute(&main)?, &conditions, style)?;
    if !made.starts && sources.is_empty() && entry.is_none() {
        return Err(format!("nothing in {} is where the program starts: export function main(): i32, or name the C or assembly that calls it in sources", main.display()).into());
    }
    // Not left to the C compiler: for x86 it calls functions for fractions, which are not there.
    if !made.fractions.is_empty() && flags.iter().any(|flag| WITHOUT_FRACTIONS.contains(&flag.as_str())) {
        for place in &made.fractions {
            eprintln!("{}\n", render(place, style));
        }
        return Err("the program is built without fractions, and has some: where these are".into());
    }
    let root = std::env::current_dir()?;
    let folder = tempfile::Builder::new().prefix("vela-bare-").tempdir()?;
    let program = folder.path().join("program.c");
    std::fs::write(&program, &made.code)?;
    // For its C and assembly: `#include "program.h"`.
    std::fs::write(folder.path().join("program.h"), &made.header)?;
    let mut files = vec![program];
    for pattern in &sources {
        files.extend(super::native::sources(&root, pattern)?);
    }

    let compiler = if target.is_some() { Compiler::for_other_machine(&root)? } else { Compiler::find(&root)? };
    let mut common: Vec<OsString> = FLAGS.into_iter().chain(["-O3", "-I"]).map(OsString::from).collect();
    common.push(folder.path().into());
    if let Some(target) = &target {
        // Another compiler is for one machine, which is the target then.
        if compiler.is_clang() {
            common.push(format!("--target={target}").into());
        }
        // Nothing of this system is under it.
        common.extend(["-ffreestanding".into(), "-fno-pic".into(), "-fno-stack-protector".into()]);
    }
    common.extend(flags.iter().map(OsString::from));
    let mut objects = Vec::with_capacity(files.len());
    for (at, file) in files.iter().enumerate() {
        let object = folder.path().join(format!("{at}.o"));
        let mut arguments = common.clone();
        arguments.extend(["-c".into(), "-o".into(), object.clone().into(), file.into()]);
        compiler.run(&arguments)?;
        objects.push(object);
    }

    let output = std::path::absolute(output)?;
    let script = script.map(|script| root.join(script));
    let said = args.iter().map(OsString::from);
    if let Some(target) = &target {
        let mut linker = linker(target)?;
        linker.args(["-static", "--gc-sections", "-o"]).arg(&output);
        if let Some(entry) = &entry {
            linker.args(["-e", entry]);
        }
        if let Some(script) = &script {
            linker.arg("-T").arg(script);
        }
        let run = linker.args(&objects).args(said).current_dir(&root).output()?;
        if !run.status.success() {
            return Err(String::from_utf8_lossy(&run.stderr).into_owned().into());
        }
    } else {
        let mut arguments: Vec<OsString> = vec!["-o".into(), output.clone().into()];
        arguments.extend(objects.into_iter().map(OsString::from));
        if let Some(entry) = &entry {
            // Apple's names have a line before them.
            arguments.push(format!("-Wl,-e,{}{entry}", if cfg!(target_os = "macos") { "_" } else { "" }).into());
        }
        if let Some(script) = script {
            arguments.extend(["-T".into(), script.into()]);
        }
        arguments.extend(said);
        arguments.push("-lm".into());
        compiler.run(&arguments)?;
    }
    println!("{}: {} bytes, without a runtime", output.strip_prefix(&root).unwrap_or(&output).display(), std::fs::metadata(&output)?.len());
    Ok(0)
}

/// A linker for `target`, which this system's may not be one for: `$LD`, LLVM's, or the target's own.
fn linker(target: &str) -> Result<std::process::Command, Error> {
    if let Some(named) = std::env::var_os("LD") {
        return Ok(std::process::Command::new(named));
    }
    let own = format!("{target}-ld");
    for name in ["ld.lld", &own] {
        if std::process::Command::new(name).arg("--version").output().is_ok_and(|output| output.status.success()) {
            return Ok(std::process::Command::new(name));
        }
    }
    // Rust brings LLVM's along.
    let sysroot = std::process::Command::new("rustc").args(["--print", "target-libdir"]).output().ok().filter(|output| output.status.success());
    let lld = sysroot.map(|output| PathBuf::from(String::from_utf8_lossy(&output.stdout).trim()).with_file_name("bin").join("rust-lld")).filter(|lld| lld.is_file());
    if let Some(lld) = lld {
        let mut linker = std::process::Command::new(lld);
        linker.args(["-flavor", "gnu"]);
        return Ok(linker);
    }
    Err(format!("there is no linker for {target}: install LLVM's (ld.lld), or name one in LD").into())
}
