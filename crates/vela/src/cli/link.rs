//! A link of the whole program: Vela's runtime library, the program's machine code as an object,
//! and the C of its native modules, linked by `cc` into a `vela` that the program is then put into.

use super::native::{Compiler, PARTS, Parts, full_name};
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use vela::Error;
use vela_ir::ffi::Signature;

const MACOS: bool = cfg!(target_os = "macos");
const LIBRARY: &str = "libvela_runtime.a";
/// The one without a compiler, which `--native=only` takes if it is there.
const ONLY: &str = "libvela_runtime_only.a";

/// What others find in an executable on Linux: addons Node-API and libuv's functions, and Vela the
/// program's machine code and modules. The rest stays hidden: what is seen there is taken by an
/// addon before its own of the same name, as of SQLite or zlib.
const SEEN: &str = "napi_*; node_api_*; uv_*; vela_*;";

/// What addons ask of the executable they are loaded into, as `build.rs` has Vela's own export it.
const EXPORTS: &str = include_str!("../../exports.txt");

/// A C library of the program, and its name.
pub(super) struct Module {
    name: String,
    parts: Parts,
}

impl Module {
    /// How JavaScript calls its functions.
    pub(super) fn signatures(&self) -> &[Signature] {
        &self.parts.signatures
    }

    /// The one whose library `file` is, if it is that of a native module.
    pub(super) fn of(file: &Path) -> Result<Option<Self>, Error> {
        let Some(folder) = file.parent() else { return Ok(None) };
        let Ok(text) = std::fs::read(folder.join(PARTS)) else { return Ok(None) };
        let parts: Parts = serde_json::from_slice(&text).map_err(|error| format!("{}: {error}", folder.join(PARTS).display()))?;
        if file.file_name().is_none_or(|name| name != parts.library.as_str()) {
            return Ok(None);
        }
        // Its folder under `.vela/native` of its package is the name, which may have slashes.
        let Some(own) = folder.ancestors().find(|at| at.ends_with(".vela/native")) else { return Ok(None) };
        let (Some(root), Ok(plain)) = (own.ancestors().nth(2), folder.strip_prefix(own)) else { return Ok(None) };
        Ok(Some(Self { name: full_name(root, &plain.to_string_lossy()), parts }))
    }
}

/// `$VELA_RUNTIME_LIBRARY`, or the one installed with this `vela`: for `only` that without a
/// compiler, where it is installed.
pub(super) fn runtime_library(only: bool) -> Result<PathBuf, Error> {
    if let Some(named) = std::env::var_os("VELA_RUNTIME_LIBRARY") {
        let named = PathBuf::from(named);
        return if named.is_file() { Ok(named) } else { Err(format!("no file {}, which VELA_RUNTIME_LIBRARY names", named.display()).into()) };
    }
    let vela = std::env::current_exe()?.canonicalize()?;
    let folder = vela.parent().unwrap_or(Path::new("/"));
    let names = [only.then_some(ONLY), Some(LIBRARY)];
    let mut places = names.into_iter().flatten().flat_map(|name| [folder.join("../lib").join(name), folder.join(name)]);
    places.find(|place| place.is_file()).ok_or_else(|| {
        format!(
            "a link of the whole program needs {LIBRARY}, which is not beside {}: make it with `cargo build --release -p vela-runtime`, or name it in VELA_RUNTIME_LIBRARY",
            vela.display()
        )
        .into()
    })
}

/// The symbols that an object defines for others, without those that another definition may replace.
fn defined(object: &Path) -> Result<Vec<String>, Error> {
    let mut command = Command::new(std::env::var_os("NM").unwrap_or_else(|| "nm".into()));
    command.args(if MACOS { &["-g", "-U", "-m"][..] } else { &["-g", "--defined-only"][..] }).arg(object);
    let output = command.output().map_err(|error| format!("cannot run `nm`: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let strong = |line: &&str| {
        if MACOS {
            return !line.contains(" weak ") && !line.contains("(common)");
        }
        line.split_whitespace().nth_back(1).is_some_and(|kind| !matches!(kind, "W" | "V" | "C" | "u"))
    };
    let name = |line: &str| {
        let name = line.split_whitespace().last()?;
        Some(if MACOS { name.strip_prefix('_')? } else { name }.to_owned())
    };
    Ok(text.lines().filter(strong).filter_map(name).collect())
}

/// Two modules that define one symbol cannot be in one executable, and the linker names files only.
fn distinct(modules: &[Module]) -> Result<(), Error> {
    let mut by: HashMap<String, (&str, &Path)> = HashMap::new();
    for module in modules {
        // A static library gives the linker only what is asked of it.
        for object in module.parts.objects.iter().filter(|object| object.extension().is_some_and(|extension| extension == "o")) {
            for symbol in defined(object)? {
                let (name, file) = *by.entry(symbol.clone()).or_insert((&module.name, object));
                if name != module.name && file != object {
                    return Err(format!(
                        "`{symbol}` is defined by both {name} and {}, and one executable can have it once: rename one, or build with optimize.link 'separate'",
                        module.name
                    )
                    .into());
                }
            }
        }
    }
    Ok(())
}

/// Links a `vela` in `folder` with `object`, the program's machine code, and `modules` in it.
pub(super) fn link(runtime: PathBuf, modules: &[Module], object: Option<&[u8]>, folder: &Path) -> Result<PathBuf, Error> {
    distinct(modules)?;
    let compiler = Compiler::find(&std::env::current_dir()?)?;
    let underscore = if MACOS { "_" } else { "" };
    let asked = |symbol: &str| OsString::from(format!("-Wl,-u,{underscore}{symbol}"));
    let executable = folder.join("vela");
    // What is found by its name while the program runs: the rest is not exported, so that what
    // nothing uses is left out.
    let mut exported = String::from(EXPORTS);
    let mut export = |symbol: &str| exported.extend([underscore, symbol, "\n"]);
    let mut arguments: Vec<OsString> = vec!["-o".into(), executable.clone().into()];
    if let Some(object) = object {
        let file = folder.join("program.o");
        std::fs::write(&file, object)?;
        arguments.push(file.into());
        arguments.push(asked(vela_sys::native_table::TABLE));
        export(vela_sys::native_table::TABLE);
    }
    // By which the program finds a module's functions here and not in its file.
    if !modules.is_empty() {
        let source = folder.join("modules.c");
        let markers: Vec<String> = modules.iter().map(|module| crate::linked_marker(&module.name)).collect();
        markers.iter().for_each(|marker| export(marker));
        let markers: String = markers.iter().map(|marker| format!("const char {marker} = 1;\n")).collect();
        std::fs::write(&source, markers)?;
        arguments.push(source.into());
    }
    let mut taken: Vec<&Path> = Vec::new();
    for module in modules {
        for object in &module.parts.objects {
            // One that two modules link is one.
            if !taken.contains(&object.as_path()) {
                taken.push(object);
                arguments.push(object.into());
            }
        }
        // Asked for, so that they are taken from a static library and are not stripped.
        arguments.extend(module.parts.functions.iter().map(|function| asked(function)));
        module.parts.functions.iter().for_each(|function| export(function));
    }
    let mut scripts: Vec<&str> = Vec::new();
    for argument in modules.iter().flat_map(|module| &module.parts.arguments) {
        // The linker takes a script once, which two modules may name.
        if argument.starts_with("-Wl,-T,") {
            if scripts.contains(&argument.as_str()) {
                continue;
            }
            scripts.push(argument);
        }
        arguments.push(argument.into());
    }
    arguments.push(runtime.into());
    let system: &[&str] = if MACOS {
        let file = folder.join("exports.txt");
        std::fs::write(&file, exported)?;
        // In two arguments: a comma in the path would end it.
        arguments.extend(["-Xlinker".into(), "-exported_symbols_list".into(), "-Xlinker".into(), file.into()]);
        // `-x`: no names of functions that are not exported, which only a debugger shows.
        &["-liconv", "-Wl,-dead_strip", "-Wl,-x"]
    } else {
        let seen = folder.join("seen");
        let functions: String = modules.iter().flat_map(|module| &module.parts.functions).map(|function| format!(" {function};")).collect();
        std::fs::write(&seen, format!("{{ {SEEN}{functions} }};\n"))?;
        arguments.extend(["-Xlinker", "--dynamic-list", "-Xlinker"].map(OsString::from));
        arguments.push(seen.into());
        &["-Wl,--gc-sections", "-ldl", "-lpthread", "-lm", "-lrt"]
    };
    arguments.extend(system.iter().map(OsString::from));
    compiler.run(&arguments).map_err(|error| format!("the link of the whole program failed:\n{error}"))?;
    Ok(executable)
}
