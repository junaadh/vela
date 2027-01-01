//! A package's C: its sources compiled, the `.d.ts` checked against the header by the C compiler,
//! and one shared library linked that exports what the `.d.ts` declares.

use serde::Deserialize;
use std::collections::hash_map::DefaultHasher;
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;
use vela::Error;
use vela::diagnostic::{Style, render};
use vela_ir::ffi::{Element, Signature, Type};

const MACOS: bool = cfg!(target_os = "macos");

/// What `native['#name']` of a build file says. Paths are from the package's folder.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Module {
    pub header: Option<PathBuf>,
    /// `.c`, `.m`, `.S` and `.s` files; the file's name can have `*`.
    pub sources: Vec<String>,
    pub link: Link,
    pub level: Option<Level>,
    pub lto: Option<bool>,
    pub strip: Option<bool>,
    /// For the C compiler, when it compiles.
    pub flags: Vec<String>,
    /// For the order of the build, which is settled by now.
    pub needs: Vec<String>,
    pub macos: Option<Box<Module>>,
    pub linux: Option<Box<Module>>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Link {
    pub libraries: Vec<String>,
    pub frameworks: Vec<Framework>,
    pub pkg_config: Vec<String>,
    pub objects: Vec<PathBuf>,
    pub search_paths: Vec<PathBuf>,
    /// A linker script, which only Linux's linker takes.
    pub script: Option<PathBuf>,
    pub args: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Framework {
    Name(String),
    /// One of your own: `path` is the `.framework`, or the folder it is in.
    Own {
        name: String,
        #[serde(default)]
        path: Option<PathBuf>,
        #[serde(default)]
        weak: bool,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    None,
    Speed,
    Size,
}

impl Module {
    /// The common settings with this system's: lists joined, the common first, and of single values
    /// the system's.
    fn here(&self) -> Result<Module, Error> {
        let mut all = self.clone();
        let (macos, linux) = (all.macos.take(), all.linux.take());
        let Some(system) = (if MACOS { macos } else { linux }) else { return Ok(all) };
        if system.macos.is_some() || system.linux.is_some() {
            return Err("`macos` and `linux` are not said inside one another".into());
        }
        let system = *system;
        all.header = system.header.or(all.header);
        all.level = system.level.or(all.level);
        all.lto = system.lto.or(all.lto);
        all.strip = system.strip.or(all.strip);
        all.sources.extend(system.sources);
        all.flags.extend(system.flags);
        let (link, more) = (&mut all.link, system.link);
        link.libraries.extend(more.libraries);
        link.frameworks.extend(more.frameworks);
        link.pkg_config.extend(more.pkg_config);
        link.objects.extend(more.objects);
        link.search_paths.extend(more.search_paths);
        link.args.extend(more.args);
        link.script = more.script.or(link.script.take());
        Ok(all)
    }
}

/// `option` with a path after it, as one argument.
fn joined(option: &str, path: &Path) -> OsString {
    let mut argument = OsString::from(option);
    argument.push(path);
    argument
}

/// What a link of the whole program takes of a C library, written beside it.
#[derive(Deserialize, serde::Serialize)]
pub(super) struct Parts {
    /// The library's file, which the program then has no need of.
    pub library: String,
    pub objects: Vec<PathBuf>,
    /// For the linker: the libraries, frameworks and scripts.
    pub arguments: Vec<String>,
    /// The functions that JavaScript calls.
    pub functions: Vec<String>,
    /// How they are called: the code for that is made with the program's, when it is linked whole.
    #[serde(default)]
    pub signatures: Vec<Signature>,
}

pub(super) const PARTS: &str = "link.json";

/// The C compiler, `$CC` or `cc`.
pub(super) struct Compiler {
    program: String,
    /// What `$CC` says after the program.
    first: Vec<String>,
    version: String,
    /// Where it runs, so that a relative path in a flag is from the package's folder.
    root: PathBuf,
}

impl Compiler {
    pub(super) fn find(root: &Path) -> Result<Self, Error> {
        let named = std::env::var("CC").unwrap_or_default();
        let mut words = named.split_whitespace().map(str::to_owned);
        let program = words.next().unwrap_or_else(|| "cc".into());
        let mut compiler = Self { program, first: words.collect(), version: String::new(), root: root.to_owned() };
        compiler.version = compiler.run(&["--version".into()])?;
        Ok(compiler)
    }

    /// One that makes code for another machine: `$CC`, or the first of `cc` and `clang` that is a clang.
    pub(super) fn for_other_machine(root: &Path) -> Result<Self, Error> {
        let usual = Self::find(root);
        if std::env::var_os("CC").is_some() || usual.as_ref().is_ok_and(Self::is_clang) {
            return usual;
        }
        let mut clang = Self { program: "clang".into(), first: Vec::new(), version: String::new(), root: root.to_owned() };
        clang.version = clang.run(&["--version".into()]).map_err(|_| "the C compiler here makes code for this machine only: install clang, or name one for the target in CC")?;
        Ok(clang)
    }

    /// Whether it can be told what machine to make code for.
    pub(super) fn is_clang(&self) -> bool {
        self.version.contains("clang")
    }

    /// Runs it. What it says when it fails is the error, as it wrote it.
    pub(super) fn run(&self, arguments: &[OsString]) -> Result<String, Error> {
        let mut command = Command::new(&self.program);
        command.args(&self.first).args(arguments).current_dir(&self.root);
        run(command)
    }
}

fn run(mut command: Command) -> Result<String, Error> {
    let program = command.get_program().to_string_lossy().into_owned();
    let output = command.output().map_err(|error| format!("cannot run `{program}`: {error}"))?;
    if !output.status.success() {
        let mut said = String::from_utf8_lossy(&output.stderr).into_owned();
        said.push_str(&String::from_utf8_lossy(&output.stdout));
        return Err(said.into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// What `pkg-config` prints, in words; a backslash keeps what follows it.
fn words(text: &str) -> Vec<OsString> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => word.extend(chars.next()),
            c if c.is_whitespace() => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word).into());
                }
            }
            c => word.push(c),
        }
    }
    if !word.is_empty() {
        words.push(word.into());
    }
    words
}

fn pkg_config(packages: &[String], what: &str) -> Result<Vec<OsString>, Error> {
    if packages.is_empty() {
        return Ok(Vec::new());
    }
    let program = std::env::var_os("PKG_CONFIG").unwrap_or_else(|| "pkg-config".into());
    let output = Command::new(&program).arg(what).args(packages).output().map_err(|error| {
        let program = program.to_string_lossy();
        format!(
            "link.pkgConfig names {}, but `{program}` cannot be run ({error}): install pkg-config, or set PKG_CONFIG",
            packages.join(", ")
        )
    })?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    Ok(words(&String::from_utf8_lossy(&output.stdout)))
}

/// A file as it was when something was made of it.
fn state(path: &Path) -> Option<(u128, u64)> {
    let metadata = std::fs::metadata(path).ok()?;
    let changed = metadata.modified().ok()?.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    Some((changed.as_nanos(), metadata.len()))
}

/// The files of a `-MMD` dependency file.
fn dependencies(text: &str) -> Vec<PathBuf> {
    let text = text.replace("\\\r\n", " ").replace("\\\n", " ");
    let Some((_, files)) = text.lines().next().and_then(|line| line.split_once(": ")) else { return Vec::new() };
    let mut out = Vec::new();
    let mut file = String::new();
    let mut chars = files.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if matches!(chars.peek(), Some(' ' | '#' | '\\')) => file.extend(chars.next()),
            '$' if chars.peek() == Some(&'$') => file.extend(chars.next()),
            ' ' => {
                if !file.is_empty() {
                    out.push(std::mem::take(&mut file).into());
                }
            }
            c => file.push(c),
        }
    }
    if !file.is_empty() {
        out.push(file.into());
    }
    out
}

/// What a stamp says of an object: what made it, and each file it read.
fn stamp(key: u64, files: &[PathBuf]) -> Option<String> {
    let mut text = format!("{key:x}\n");
    for file in files {
        let (changed, length) = state(file)?;
        writeln!(text, "{changed} {length} {}", file.display()).ok()?;
    }
    Some(text)
}

/// Whether the object with this stamp is still what `key` and its files make.
fn fresh(stamped: &Path, key: u64) -> bool {
    let Ok(text) = std::fs::read_to_string(stamped) else { return false };
    let files: Vec<PathBuf> = text.lines().skip(1).filter_map(|line| line.splitn(3, ' ').nth(2)).map(PathBuf::from).collect();
    stamp(key, &files).is_some_and(|now| now == text)
}

/// Makes `object` of a source, unless nothing it was made of has changed. `source` writes the file
/// to compile and names it.
fn compile(
    compiler: &Compiler,
    flags: &[OsString],
    object: &Path,
    of: impl Hash,
    source: impl FnOnce() -> Result<PathBuf, Error>,
) -> Result<(), Error> {
    let mut hasher = DefaultHasher::new();
    (&compiler.program, &compiler.first, &compiler.version, flags, of).hash(&mut hasher);
    std::env::var_os("SDKROOT").hash(&mut hasher);
    let key = hasher.finish();
    let stamped = object.with_extension("stamp");
    if object.exists() && fresh(&stamped, key) {
        return Ok(());
    }
    let _ = std::fs::remove_file(&stamped);
    let source = source()?;
    let depends = object.with_extension("d");
    let started = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?.as_nanos();
    let mut arguments = flags.to_vec();
    arguments.extend(["-MMD".into(), "-MF".into(), depends.clone().into(), "-c".into(), source.into()]);
    arguments.extend(["-o".into(), object.into()]);
    compiler.run(&arguments)?;
    let files: Vec<_> = dependencies(&std::fs::read_to_string(&depends)?).iter().map(|file| compiler.root.join(file)).collect();
    // A file changed while it was being compiled leaves no stamp: the next build reads it again.
    if files.iter().all(|file| state(file).is_some_and(|(changed, _)| changed < started))
        && let Some(text) = stamp(key, &files)
    {
        std::fs::write(stamped, text)?;
    }
    Ok(())
}

/// The sources a pattern names, in order.
pub(super) fn sources(root: &Path, pattern: &str) -> Result<Vec<PathBuf>, Error> {
    let path = root.join(pattern);
    let found = match (path.parent(), path.file_name().and_then(OsStr::to_str)) {
        (Some(folder), Some(name)) if name.contains('*') => {
            let mut found = Vec::new();
            for entry in std::fs::read_dir(folder).map_err(|error| format!("{pattern}: {error}"))? {
                let entry = entry?;
                if entry.file_name().to_str().is_some_and(|file| matches(name, file)) {
                    found.push(entry.path());
                }
            }
            if found.is_empty() {
                return Err(format!("no source matches {pattern}").into());
            }
            found.sort();
            found
        }
        _ => vec![path],
    };
    for file in &found {
        if !file.extension().is_some_and(|extension| ["c", "m", "S", "s"].iter().any(|known| extension == *known)) {
            return Err(format!("{}: a source is C (.c), Objective-C (.m) or assembly (.S, .s)", file.display()).into());
        }
    }
    Ok(found)
}

/// Whether `name` is one `pattern` with `*`s means. A hidden file is only if the pattern says so.
fn matches(pattern: &str, name: &str) -> bool {
    if name.starts_with('.') && !pattern.starts_with('.') {
        return false;
    }
    let mut parts = pattern.split('*');
    let Some(mut rest) = name.strip_prefix(parts.next().unwrap_or_default()) else { return false };
    let mut parts = parts.peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            return rest.ends_with(part);
        }
        let Some(at) = rest.find(part) else { return false };
        rest = &rest[at + part.len()..];
    }
    rest.is_empty()
}

/// The declaration as the `.d.ts` says it.
fn declared(signature: &Signature) -> String {
    fn written(of: &Type) -> String {
        let or_null = |text: String, nullable: bool| if nullable { format!("{text} | null") } else { text };
        match of {
            Type::Void => "void".into(),
            Type::Bool => "boolean".into(),
            Type::I8 => "i8".into(),
            Type::U8 => "u8".into(),
            Type::I16 => "i16".into(),
            Type::U16 => "u16".into(),
            Type::I32 => "i32".into(),
            Type::U32 => "u32".into(),
            Type::I64 => "i64".into(),
            Type::U64 => "u64".into(),
            Type::Isize => "isize".into(),
            Type::Usize => "usize".into(),
            Type::F32 => "f32".into(),
            Type::F64 => "f64".into(),
            Type::Text { nullable } => or_null("string".into(), *nullable),
            Type::View { element, nullable } => {
                let class = match element {
                    Element::I8 => "Int8Array",
                    Element::U8 => "Uint8Array",
                    Element::U8Clamped => "Uint8ClampedArray",
                    Element::I16 => "Int16Array",
                    Element::U16 => "Uint16Array",
                    Element::I32 => "Int32Array",
                    Element::U32 => "Uint32Array",
                    Element::I64 => "BigInt64Array",
                    Element::U64 => "BigUint64Array",
                    Element::F32 => "Float32Array",
                    Element::F64 => "Float64Array",
                };
                or_null(class.into(), *nullable)
            }
            Type::Pointer { to, nullable } => or_null(format!("Ptr<'{to}'>"), *nullable),
        }
    }
    let parameters: Vec<_> = signature.parameters.iter().map(|p| format!("{}: {}", p.name, written(&p.of))).collect();
    format!("{}({}): {}", signature.name, parameters.join(", "), written(&signature.result))
}

/// The C types a header may say for `of`, the usual one first. `pointee` spells a pointer's type.
fn c_types(of: &Type, result: bool, pointee: &dyn Fn(&str) -> String) -> Vec<String> {
    let one = |name: &str| vec![name.to_owned()];
    let pointers = |to: &[&str]| to.iter().flat_map(|to| [format!("{to} *"), format!("const {to} *")]).collect();
    // `int64_t` is `long` on one system and `long long` on another, both of 64 bits on each.
    let signed = ["long long", "long"];
    let unsigned = ["unsigned long long", "unsigned long"];
    match of {
        Type::Void => one("void"),
        Type::Bool => one("_Bool"),
        Type::I8 => one("int8_t"),
        Type::U8 => one("uint8_t"),
        Type::I16 => one("int16_t"),
        Type::U16 => one("uint16_t"),
        Type::I32 => one("int32_t"),
        Type::U32 => one("uint32_t"),
        Type::I64 => signed.map(str::to_owned).into(),
        Type::U64 => unsigned.map(str::to_owned).into(),
        Type::Isize => one("ptrdiff_t"),
        Type::Usize => one("size_t"),
        Type::F32 => one("float"),
        Type::F64 => one("double"),
        Type::Text { .. } if result => pointers(&["char"]),
        Type::Text { .. } => one("const char *"),
        Type::View { element, .. } => {
            let elements: &[&str] = match element {
                Element::I8 => &["int8_t", "char", "void"],
                Element::U8 | Element::U8Clamped => &["uint8_t", "char", "void"],
                Element::I16 => &["int16_t", "void"],
                Element::U16 => &["uint16_t", "void"],
                Element::I32 => &["int32_t", "void"],
                Element::U32 => &["uint32_t", "void"],
                Element::I64 => &["long long", "long", "void"],
                Element::U64 => &["unsigned long long", "unsigned long", "void"],
                Element::F32 => &["float", "void"],
                Element::F64 => &["double", "void"],
            };
            pointers(elements)
        }
        Type::Pointer { to, .. } => pointers(&[&pointee(to)]),
    }
}

/// Every function type that a header may give `signature`. C has no way to take a function type
/// apart, so each is compared whole.
fn function_types(signature: &Signature, pointee: &dyn Fn(&str) -> String) -> Result<Vec<String>, Error> {
    let parameters: Vec<_> = signature.parameters.iter().map(|p| c_types(&p.of, false, pointee)).collect();
    let mut lists = vec![String::new()];
    for choices in &parameters {
        if lists.len().saturating_mul(choices.len()) > 1 << 16 {
            return Err(format!("`{}` has too many pointers to check against the header", signature.name).into());
        }
        lists = lists
            .iter()
            .flat_map(|list| choices.iter().map(move |choice| if list.is_empty() { choice.clone() } else { format!("{list}, {choice}") }))
            .collect();
    }
    let results = c_types(&signature.result, true, pointee);
    Ok(results
        .iter()
        .flat_map(|result| lists.iter().map(move |list| format!("{result}({})", if list.is_empty() { "void" } else { list })))
        .collect())
}

/// A C string literal of `text`.
fn literal(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The signatures of the `.d.ts` at `types`, checked against `header` by the compiler.
fn check(
    compiler: &Compiler,
    flags: &[OsString],
    folder: &Path,
    header: &Path,
    types: &Path,
    signatures: &[Signature],
) -> Result<(), Error> {
    let include = format!(
        "#include <stdbool.h>\n#include <stddef.h>\n#include <stdint.h>\n#include \"{}\"\n",
        header.display()
    );
    let file = folder.join("check.c");
    let written = || -> Result<PathBuf, Error> {
        // `Ptr<'Device'>` is the header's typedef `Device`, or else its `struct Device`.
        let mut names: Vec<&str> = signatures
            .iter()
            .flat_map(|signature| signature.parameters.iter().map(|p| &p.of).chain([&signature.result]))
            .filter_map(|of| match of {
                Type::Pointer { to, .. } => Some(to.as_str()),
                _ => None,
            })
            .collect();
        names.sort_unstable();
        names.dedup();
        // What is wrong with the header itself is said as it is, before any type is looked for.
        let probe = folder.join("probe.c");
        let tried = |text: String| -> Result<(), Error> {
            std::fs::write(&probe, text)?;
            let mut arguments = flags.to_vec();
            arguments.extend(["-fsyntax-only".into(), probe.clone().into()]);
            compiler.run(&arguments).map(drop)
        };
        tried(include.clone())?;
        let typedefs: Vec<&str> =
            names.into_iter().filter(|name| tried(format!("{include}extern {name} *vela_probe;\n")).is_ok()).collect();
        let pointee = |to: &str| if typedefs.contains(&to) { to.to_owned() } else { format!("struct {to}") };
        let mut text = include.clone();
        for signature in signatures {
            let name = &signature.name;
            let types_of = function_types(signature, &pointee)?;
            let compared: Vec<_> =
                types_of.iter().map(|of| format!("__builtin_types_compatible_p(__typeof__({name}), {of})")).collect();
            // What a C enum is to the compiler is easy to get wrong.
            let integers = signature.parameters.iter().map(|p| &p.of).chain([&signature.result]);
            let enums = integers.into_iter().any(|of| matches!(of, Type::I32 | Type::U32));
            let message = format!(
                "`{name}` is not as the header has it: {}:{} says `{}`, which in C is `{}`{}",
                types.display(),
                signature.line,
                declared(signature),
                types_of[0].replacen('(', &format!(" {name}("), 1),
                if enums { ". A C enum is `u32` if none of its values is negative, and `i32` if one is" } else { "" },
            );
            write!(
                text,
                "enum {{ vela_matches_{name} = {} }};\n_Static_assert(vela_matches_{name}, {});\n",
                compared.join(" ||\n    "),
                literal(&message)
            )?;
        }
        std::fs::write(&file, text)?;
        Ok(file.clone())
    };
    compile(compiler, flags, &folder.join("check.o"), (header, types, signatures), written).map_err(|error| {
        // A function the header does not have at all is not at its assertion.
        let said = error.to_string();
        let mut text = said.clone();
        for signature in signatures {
            // GCC has other quotes where the locale is one of UTF-8.
            if said.contains(&format!("'{}'", signature.name)) || said.contains(&format!("‘{}’", signature.name)) {
                let _ = write!(text, "\n{}:{} says `{}`", types.display(), signature.line, declared(signature));
            }
        }
        text.into()
    })
}

/// What the C library `plain` of the package in `root` is called in an executable, where packages can
/// have libraries of the same name.
pub(super) fn full_name(root: &Path, plain: &str) -> String {
    let manifest = std::fs::read(root.join("package.json")).ok().and_then(|text| serde_json::from_slice::<serde_json::Value>(&text).ok());
    let package = manifest.as_ref().and_then(|manifest| manifest.get("name")?.as_str()).unwrap_or_default();
    format!("{package}#{plain}")
}

/// What `vela:build_run` asks for: a C library with the name that the program imports.
#[derive(Deserialize)]
struct Asked {
    name: String,
    types: PathBuf,
    module: Module,
    level: Option<Level>,
    lto: Option<bool>,
    strip: Option<bool>,
}

/// Makes the C library that `asked`, JSON, says, of the package in the working directory, and the
/// module that calls it.
pub fn module(asked: &str, style: Style) -> Result<i32, Error> {
    let Asked { name, types, mut module, level, lto, strip } = serde_json::from_str(asked).map_err(|error| format!("native: {error}"))?;
    module.level = module.level.or(level);
    module.lto = module.lto.or(lto);
    module.strip = module.strip.or(strip);
    let types = types.strip_prefix(".").unwrap_or(&types);
    let source = std::fs::read_to_string(types).map_err(|error| format!("native['{name}']: {}: {error}", types.display()))?;
    let signatures = match vela_front::ffi::declarations(types, &source) {
        Ok(signatures) => signatures,
        Err(problems) => {
            for problem in problems {
                eprintln!("{}\n", render(&problem, style));
            }
            return Ok(1);
        }
    };
    let plain = name.trim_start_matches('#');
    let whole_name = full_name(&std::env::current_dir()?, plain);
    let folder = Path::new(".vela/native").join(plain);
    let library = build(&module, Path::new("."), &folder, types, &signatures).map_err(|error| format!("native['{name}']: {error}"))?;
    let library = library.file_name().unwrap_or_default().to_string_lossy().into_owned();
    // From the module's folder, which is deeper for a name with slashes.
    let up = "../".repeat(plain.split('/').count());
    let names: Vec<_> = signatures.iter().map(|signature| signature.name.as_str()).collect();
    // A text of JSON is one of JavaScript.
    let text = format!(
        "// Made by `vela build` from {}.
import {{ load }} from 'vela:foreign';
import {{ fileURLToPath }} from 'node:url';
export const {{ {} }} = load(fileURLToPath(new URL({}, import.meta.url)), {}, {});
",
        types.display(),
        names.join(", "),
        serde_json::to_string(&format!("{up}native/{plain}/{library}"))?,
        serde_json::to_string(&serde_json::to_string(&signatures)?)?,
        serde_json::to_string(&whole_name)?,
    );
    let path = Path::new(".vela/gen").join(format!("{plain}.js"));
    // One that is as it was stays, so that nothing which watches it runs again.
    if std::fs::read(&path).is_ok_and(|there| there == text.as_bytes()) {
        return Ok(0);
    }
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    std::fs::write(path, text)?;
    Ok(0)
}

/// The functions that a library exports, as `nm` lists them.
fn exported(library: &Path) -> Result<Vec<String>, Error> {
    let mut command = Command::new(std::env::var_os("NM").unwrap_or_else(|| "nm".into()));
    command.args(if MACOS { ["-g", "-U"] } else { ["-D", "--defined-only"] }).arg(library);
    let listed = run(command)?;
    let names = listed.lines().filter_map(|line| line.split_whitespace().last());
    Ok(names.filter_map(|name| if MACOS { name.strip_prefix('_') } else { Some(name) }).map(str::to_owned).collect())
}

/// Builds the shared library of `module`, which exports the `signatures` that the `.d.ts` at `types`
/// declares. `root` is the package's folder; `folder`, this module's own, holds what is made.
pub fn build(module: &Module, root: &Path, folder: &Path, types: &Path, signatures: &[Signature]) -> Result<PathBuf, Error> {
    let module = module.here()?;
    let root = std::path::absolute(root)?;
    let folder = std::path::absolute(folder)?;
    let link = &module.link;
    if MACOS && link.script.is_some() {
        return Err("link.script: Apple's linker takes no linker scripts; say it under `linux`".into());
    }
    if !MACOS && !link.frameworks.is_empty() {
        return Err("link.frameworks: only macOS has frameworks; say them under `macos`".into());
    }
    let Some(header) = &module.header else { return Err("a native module names its `header`".into()) };
    let header = root.join(header);
    let mut files = Vec::new();
    for pattern in &module.sources {
        files.extend(sources(&root, pattern)?);
    }
    std::fs::create_dir_all(&folder)?;
    let compiler = Compiler::find(&root)?;

    let mut flags: Vec<OsString> = vec!["-fPIC".into()];
    flags.push(
        match module.level.unwrap_or(Level::None) {
            Level::None => "-O0",
            Level::Speed => "-O3",
            Level::Size => "-Os",
        }
        .into(),
    );
    let lto = module.lto.unwrap_or(false);
    if lto {
        flags.push("-flto".into());
    }
    let mut frameworks: Vec<OsString> = Vec::new();
    for framework in &link.frameworks {
        let (name, path, weak) = match framework {
            Framework::Name(name) => (name, None, false),
            Framework::Own { name, path, weak } => (name, path.as_ref(), *weak),
        };
        if let Some(path) = path {
            let mut path = root.join(path);
            if path.extension().is_some_and(|extension| extension == "framework") {
                path.pop();
            }
            flags.push(joined("-F", &path));
        }
        frameworks.extend([if weak { "-weak_framework" } else { "-framework" }.into(), name.into()]);
    }
    flags.extend(pkg_config(&link.pkg_config, "--cflags")?);
    flags.extend(module.flags.iter().map(OsString::from));

    check(&compiler, &flags, &folder, &header, types, signatures)?;

    let mut objects = Vec::new();
    for file in &files {
        let mut hasher = DefaultHasher::new();
        file.hash(&mut hasher);
        let stem = file.file_stem().unwrap_or_default().to_string_lossy();
        let object = folder.join(format!("{stem}-{:016x}.o", hasher.finish()));
        compile(&compiler, &flags, &object, file, || Ok(file.clone()))?;
        objects.push(object);
    }

    let stem = header.file_stem().unwrap_or_default().to_string_lossy();
    let name = format!("lib{stem}.{}", if MACOS { "dylib" } else { "so" });
    let library = folder.join(&name);
    // Linked beside and moved over: a library that a program has open is not written into.
    let made = folder.join(format!("{name}.new"));
    let exports = folder.join("exports");
    let mut list = String::new();
    if MACOS {
        for signature in signatures {
            writeln!(list, "_{}", signature.name)?;
        }
    } else {
        list.push_str("{\n");
        if !signatures.is_empty() {
            list.push_str("global:\n");
        }
        for signature in signatures {
            writeln!(list, "{};", signature.name)?;
        }
        list.push_str("local: *;\n};\n");
    }
    std::fs::write(&exports, list)?;

    // What a link with these has, of a library or of the whole program.
    let mut linked: Vec<OsString> = Vec::new();
    linked.extend(link.search_paths.iter().map(|path| joined("-L", &root.join(path))));
    linked.extend(link.libraries.iter().map(|library| format!("-l{library}").into()));
    linked.extend(frameworks);
    linked.extend(pkg_config(&link.pkg_config, "--libs")?);
    if let Some(script) = &link.script {
        linked.push(joined("-Wl,-T,", &root.join(script)));
    }
    if MACOS && files.iter().any(|file| file.extension().is_some_and(|extension| extension == "m")) {
        linked.push("-lobjc".into());
    }
    linked.extend(link.args.iter().map(OsString::from));
    objects.extend(link.objects.iter().map(|object| root.join(object)));
    // Where its own frameworks are is in the flags, and on Linux whether the objects are only whole
    // after the link, which Apple's linker sees by itself.
    let linking = |flag: &&OsString| {
        let flag = flag.as_encoded_bytes();
        flag.starts_with(b"-F") || !MACOS && flag.starts_with(b"-flto")
    };
    let searched = flags.iter().filter(linking);
    let parts = Parts {
        library: name.clone(),
        objects: objects.clone(),
        arguments: searched.chain(&linked).map(|argument| argument.clone().into_string()).collect::<Result<_, _>>().map_err(|argument| format!("not UTF-8: {}", argument.display()))?,
        functions: signatures.iter().map(|signature| signature.name.clone()).collect(),
        signatures: signatures.to_vec(),
    };

    let mut arguments = flags;
    arguments.push(if MACOS { "-dynamiclib" } else { "-shared" }.into());
    arguments.extend(["-o".into(), made.clone().into()]);
    arguments.extend(objects.into_iter().map(PathBuf::into_os_string));
    if MACOS {
        arguments.push(format!("-Wl,-install_name,@rpath/{name}").into());
        arguments.extend(["-Xlinker", "-exported_symbols_list", "-Xlinker"].map(OsString::from));
        arguments.push(exports.clone().into());
    } else {
        arguments.push(format!("-Wl,-soname,{name}").into());
        arguments.push("-Wl,--no-undefined".into());
        // Its calls of its own functions stay in it, as on macOS, whatever the program has by their
        // names.
        arguments.push("-Wl,-Bsymbolic".into());
        arguments.extend(["-Xlinker", "--version-script", "-Xlinker"].map(OsString::from));
        arguments.push(exports.clone().into());
    }
    // Asked for, so that a static library's members are taken though no object calls them.
    let underscore = if MACOS { "_" } else { "" };
    arguments.extend(signatures.iter().map(|signature| format!("-Wl,-u,{underscore}{}", signature.name).into()));
    if module.strip.unwrap_or(false) {
        arguments.push(if MACOS { "-Wl,-x,-S" } else { "-Wl,-s" }.into());
    }
    arguments.extend(linked);
    if !MACOS {
        // macOS has the functions of <math.h> in the library that everything is linked with.
        arguments.push("-lm".into());
    }

    let missing = |names: Vec<&Signature>, said: &str| -> Error {
        let mut text = said.to_owned();
        for signature in names {
            let _ = write!(
                text,
                "\nthe library does not have `{}`, which {}:{} declares: define it in a source, or in a library that is linked in",
                signature.name,
                types.display(),
                signature.line
            );
        }
        text.into()
    };
    compiler.run(&arguments).map_err(|error| {
        let said = error.to_string();
        let named = signatures.iter().filter(|signature| {
            let symbol = format!("{underscore}{}", signature.name);
            said.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|word| word == symbol)
        });
        missing(named.collect(), &said)
    })?;
    let found = exported(&made)?;
    let lost: Vec<_> = signatures.iter().filter(|signature| !found.contains(&signature.name)).collect();
    if !lost.is_empty() {
        let _ = std::fs::remove_file(&made);
        return Err(missing(lost, "the library was linked, but:"));
    }
    std::fs::rename(&made, &library)?;
    std::fs::write(folder.join(PARTS), serde_json::to_vec(&parts)?)?;
    Ok(library)
}
