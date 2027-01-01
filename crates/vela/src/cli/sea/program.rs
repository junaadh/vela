//! `vela build`: a program with everything it loads in one executable.

use super::{Base, this_executable};
use crate::cli::link;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Component, Path, PathBuf};
#[cfg(feature = "jit")]
use vela::asked::{Reason, Unknown};
use vela::diagnostic::{Style, render};
use vela::lint::{Group, Level, LintConfig, Selector};
use vela::{Error, LoaderConfig, Rt};
use vela_sys::embedded::application::File;
use vela_sys::embedded::{self, Application, Extension, Kind, ROOT, Tree};

/// What to make, and of what.
#[derive(clap::Args)]
pub struct Program {
    /// The program's main file, or the names of executables in the build file that package.json names
    /// (`"vela": { "build": "./build.ts" }`): all of them if there is nothing here.
    #[arg(value_name = "FILE_OR_NAME", value_hint = clap::ValueHint::FilePath)]
    what: Vec<String>,
    /// Build this package of the workspace.
    #[arg(short = 'p', long = "package", value_name = "NAME", conflicts_with_all = ["output", "include", "node_options", "conditions", "runtime"])]
    package: Vec<String>,
    /// Run a step of the build file, and what it needs.
    #[arg(long, value_name = "NAME", conflicts_with_all = ["output", "include", "node_options", "conditions", "runtime"])]
    step: Vec<String>,
    /// Generate the build file's modules and run its steps, and build no executable.
    #[arg(long, conflicts_with_all = ["output", "include", "node_options", "conditions", "runtime"])]
    prepare: bool,
    /// Build for release, which the build file is told: with machine code unless it says otherwise.
    #[arg(long, conflicts_with_all = ["output", "include", "node_options", "conditions", "runtime"])]
    release: bool,
    /// Give an option of the build file a value.
    #[arg(long, value_name = "NAME=VALUE", conflicts_with_all = ["output", "include", "node_options", "conditions", "runtime"])]
    set: Vec<String>,
    /// What `vela build --release` of a build file adds: its options are constants.
    #[arg(long, hide = true)]
    constant_options: bool,
    /// Refuse code made from text as `--native=only` does, which no program can be built with yet.
    #[arg(long, hide = true)]
    refuse_code_from_text: bool,
    /// Where to write the executable; the name of the main file without its extension.
    #[arg(short, long, value_name = "FILE", value_hint = clap::ValueHint::FilePath)]
    output: Option<PathBuf>,
    /// Add a file, or a folder with all in it, that the program finds by a computed name.
    #[arg(long, value_name = "PATH", value_hint = clap::ValueHint::AnyPath)]
    include: Vec<PathBuf>,
    /// Options the program runs with, as in NODE_OPTIONS, which it does not read.
    #[arg(long, value_name = "OPTIONS", allow_hyphen_values = true)]
    node_options: Option<String>,
    /// Conditions for the `exports` of packages, here and when the program runs.
    #[arg(short = 'C', long, value_name = "CONDITION")]
    conditions: Vec<String>,
    /// Make machine code now of what has it, and not when it is hot. The interpreter runs the rest;
    /// with `only`, a program with such a rest is not built.
    #[cfg(feature = "jit")]
    #[arg(long, value_name = "only", num_args = 0..=1, require_equals = true, default_missing_value = "true", hide_possible_values = true, conflicts_with = "runtime")]
    native: Option<Native>,
    /// With `--native=only`, build also what is not all machine code: the interpreter runs the rest.
    #[cfg(feature = "jit")]
    #[arg(long, hide = true)]
    allow_interpreter: bool,
    /// Link Vela's runtime library, the program's machine code and its C into one executable.
    #[arg(long, conflicts_with = "runtime")]
    link_whole: bool,
    /// What `vela build` of a package adds for each library without a runtime that it uses: the library's main
    /// file, and the file that is read in place of it.
    #[arg(long, hide = true, num_args = 2, value_names = ["FILE", "BY"], action = clap::ArgAction::Append)]
    stand_in: Vec<PathBuf>,
    /// Make a library for C of what the file exports, with no runtime in it: a strict part of TypeScript
    /// (docs/bare.md). `--output` ends in .a (unless given), .o, .c, or .so or .dylib.
    #[arg(long, conflicts_with_all = ["include", "node_options", "link_whole", "runtime", "release", "prepare", "set", "step", "package"])]
    no_runtime: bool,
    /// The `vela` that runs the program, for another system: this one unless given.
    #[arg(long, value_name = "VELA", value_hint = clap::ValueHint::FilePath)]
    runtime: Option<PathBuf>,
}

#[cfg(feature = "jit")]
#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum Native {
    True,
    Only,
}

impl Program {
    pub fn node_options(&self) -> Option<&str> {
        self.node_options.as_deref()
    }

    /// The main file, unless it is for the build file to say what is built. A path is a file, and so
    /// is a name that a file has.
    fn file(&self) -> Option<&Path> {
        let [what] = &*self.what else { return None };
        let file = Path::new(what);
        (file.components().nth(1).is_some() || file.is_file()).then_some(file)
    }

    /// Whether the executable refuses code made from text, whatever its options say.
    fn refuses_code(&self) -> bool {
        self.only() || self.refuse_code_from_text
    }

    /// Whether the executable runs without the interpreter's dispatch loop.
    fn only(&self) -> bool {
        #[cfg(feature = "jit")]
        return self.native == Some(Native::Only);
        #[cfg(not(feature = "jit"))]
        false
    }

    /// Whether something was said of the one executable that is made of a file.
    fn says_how(&self) -> bool {
        self.output.is_some() || !self.include.is_empty() || self.node_options.is_some() || !self.conditions.is_empty() || self.runtime.is_some() || self.native() || self.link_whole || self.no_runtime
    }

    fn native(&self) -> bool {
        #[cfg(feature = "jit")]
        return self.native.is_some();
        #[cfg(not(feature = "jit"))]
        false
    }
}

/// The options the application runs with: those given, and where it is to `refuse` code made
/// from text, as with `--native=only`, which has no interpreter for it, the one that does. The
/// last of an option counts.
fn application_options(mut options: Vec<String>, refuse: bool) -> Vec<String> {
    if refuse {
        options.push("--disallow-code-generation-from-strings".into());
    }
    options
}

/// Whether the options given for the application refuse code made from text. The last counts.
fn refuses_code_from_text(options: &[String]) -> bool {
    let said = options.iter().rev().find_map(|option| match option.as_str() {
        "--disallow-code-generation-from-strings" => Some(true),
        "--no-disallow-code-generation-from-strings" => Some(false),
        _ => None,
    });
    said.unwrap_or(false)
}

/// What the options an application runs with mean for which of the library it can reach.
#[cfg(feature = "jit")]
struct Given {
    /// An option that loads a module before the program.
    loads: Option<&'static str>,
    frozen: bool,
}

#[cfg(feature = "jit")]
fn given(options: &[String]) -> Result<Given, Error> {
    let matches = crate::cli::direct_parser().try_get_matches_from(options)?;
    let has = |id: &str| matches.value_source(id) == Some(clap::parser::ValueSource::CommandLine);
    let loads = [("require", "--require"), ("import", "--import"), ("experimental_loader", "--experimental-loader")];
    Ok(Given { loads: loads.into_iter().find(|&(id, _)| has(id)).map(|(_, option)| option), frozen: has("frozen_intrinsics") })
}

/// What is at a path, all links resolved.
enum Item {
    File,
    Folder,
    /// A link, and where it leads.
    Link(PathBuf),
}

/// The files of a program at their real places, and the links that lead to them.
#[derive(Default)]
struct Places(BTreeMap<PathBuf, Item>);

impl Places {
    /// Adds what `path` leads to and each link on the way: where that is.
    fn add(&mut self, path: &Path) -> io::Result<PathBuf> {
        let mut real = PathBuf::new();
        for part in std::path::absolute(path)?.components() {
            match part {
                Component::CurDir => {}
                Component::ParentDir => {
                    real.pop();
                }
                Component::Prefix(_) | Component::RootDir => real.push(part),
                Component::Normal(name) => {
                    real.push(name);
                    if real.symlink_metadata()?.is_symlink() {
                        let to = match self.0.get(&real) {
                            Some(Item::Link(to)) => to.clone(),
                            _ => real.canonicalize()?,
                        };
                        // What a link leads to can be behind others, which the program has no use for.
                        self.0.insert(std::mem::replace(&mut real, to.clone()), Item::Link(to));
                    }
                }
            }
        }
        let item = if real.is_dir() { Item::Folder } else { Item::File };
        self.0.entry(real.clone()).or_insert(item);
        Ok(real)
    }

    /// The folder that all files are in.
    fn root(&self) -> PathBuf {
        let mut folders = self.0.iter().filter(|(_, item)| matches!(item, Item::File)).filter_map(|(path, _)| path.parent());
        let first = folders.next().unwrap_or(Path::new("/")).to_owned();
        folders.fold(first, |root, folder| root.ancestors().find(|root| folder.starts_with(root)).map(Path::to_owned).unwrap_or_default())
    }
}

/// `path` in the tree of files, whose root is `root`.
fn within(path: &Path, root: &Path) -> Option<String> {
    let path = path.strip_prefix(root).ok()?;
    Some(path.components().map(|part| part.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"))
}

pub fn compile(program: &Program, mut options: Vec<String>, style: Style) -> Result<i32, Error> {
    #[cfg(feature = "jit")]
    if program.allow_interpreter && program.native != Some(Native::Only) {
        return Err("--allow-interpreter is for --native=only".into());
    }
    let Some(file) = program.file() else {
        if program.says_how() {
            return Err("options such as --output are for a file, `vela build app.ts`: the build file says them of its executables".into());
        }
        return crate::cli::build::packages(&crate::cli::build::Asked {
            packages: &program.package,
            names: &program.what,
            steps: &program.step,
            set: &program.set,
            release: program.release,
            prepare: program.prepare,
        });
    };
    if program.release || program.prepare || !program.set.is_empty() || !program.step.is_empty() || !program.package.is_empty() {
        return Err("--release, --set, --step, --prepare and --package are for a build file, and not for a file".into());
    }
    let main = vela_front::resolve_main(file);
    if !main.is_file() {
        return Err(format!("no file {}", file.display()).into());
    }
    if let Some(gone) = program.include.iter().find(|path| !path.exists()) {
        return Err(format!("--include: no file or folder {}", gone.display()).into());
    }
    if program.no_runtime {
        if program.native() {
            return Err("--no-runtime and --native: without a runtime all is machine code already".into());
        }
        return crate::cli::bare::build(&main, program.output.as_deref(), &program.conditions, style);
    }
    let output = match &program.output {
        Some(output) => output.clone(),
        None => PathBuf::from(main.file_stem().unwrap_or_default()).with_extension(std::env::consts::EXE_EXTENSION),
    };
    if output.is_dir() {
        return Err(format!("{} is a folder: name the executable with --output", output.display()).into());
    }
    options.extend(program.conditions.iter().map(|condition| format!("--conditions={condition}")));
    // A function compiled ahead runs where code made from text is refused, which is for what
    // `--native=only` adds: a program that is given the option throws, as it does in Node.
    let functions_ahead = (program.constant_options || program.native()) && !refuses_code_from_text(&options);
    let options = application_options(options, program.refuses_code());

    for pair in program.stand_in.chunks_exact(2) {
        let text = std::fs::read_to_string(&pair[1]).map_err(|error| format!("{}: {error}", pair[1].display()))?;
        vela_front::files::stand_in(pair[0].canonicalize()?, text);
    }
    let mut rt = Rt::new();
    let mut loader = LoaderConfig { conditions: program.conditions.clone(), option_constants: program.constant_options, functions_ahead, ..Default::default() };
    // What the options say of how it starts: `--node-options` takes none that start it otherwise.
    #[cfg(feature = "jit")]
    if program.native == Some(Native::Only) {
        let said = given(&options)?;
        if let Some(option) = said.loads {
            return Err(format!("--native=only: {} is not built, as it runs with {option}, whose modules are not looked at", output.display()).into());
        }
        loader.frozen_intrinsics = said.frozen;
    }
    rt.set_loader(loader.clone());
    let main = std::path::absolute(main)?;
    let graph = rt.graph(&main, &program.include)?;
    for problem in &graph.problems {
        eprintln!("{}\n", render(&**problem, style));
    }

    // How many functions have no machine code for all they do: the program's, and the library's.
    #[cfg(feature = "jit")]
    let mut interpreted = (0, 0);
    #[cfg(feature = "jit")]
    if program.native == Some(Native::Only) {
        let left = rt.left_out(&graph)?;
        // It compiles code from text while the program runs.
        if let Some(name) = ["node:vm", "node:repl"].into_iter().find(|&name| left.asked.modules.contains(name)) {
            return Err(format!("--native=only: {} is not built, as it uses {name}, which runs code made from text", output.display()).into());
        }
        // The calls of `Function`, by file: those whose functions are compiled ahead need no word.
        let calls: Vec<_> = graph.modules.iter().map(|(path, is_commonjs)| (path, vela_front::made::places(&loader, path, *is_commonjs))).collect();
        let places = || calls.iter().flat_map(|(path, places)| places.iter().map(move |place| (*path, place)));
        let told = |unknown: &&Unknown| matches!(unknown.reason, Reason::Eval | Reason::FunctionText);
        for made in left.asked.unknown.iter().filter(told) {
            let ahead = places().any(|(path, place)| functions_ahead && place.compiled && *path == made.file && place.line == made.line && place.column == made.column);
            if !ahead {
                eprintln!("warning: {} at {}:{}:{} throws an EvalError with --native=only\n  make the code in a step of the build file, and import it\n", made.reason, made.file.display(), made.line, made.column);
            }
        }
        // Texts that are written out, whose functions are not compiled ahead all the same.
        for (path, place) in places().filter(|(_, place)| !(functions_ahead && place.compiled)) {
            if !left.asked.unknown.iter().filter(told).any(|unknown| unknown.file == *path && unknown.line == place.line) {
                eprintln!("warning: a call of Function at {}:{}:{} is not compiled ahead, and throws an EvalError with --native=only\n  make the code in a step of the build file, and import it\n", path.display(), place.line, place.column);
            }
        }
        interpreted = (left.functions.len(), left.library);
        if interpreted != (0, 0) && !program.allow_interpreter {
            return Err(format!("--native=only: {} is not built, as not all of it has machine code\n\n{}", output.display(), crate::cli::left_out(&left)).into());
        }
    }

    let mut places = Places::default();
    let main = places.add(&main)?;
    for path in &graph.files {
        places.add(path)?;
    }
    let root = places.root();
    let mut names = BTreeSet::new();
    let mut contents = Vec::new();
    let mut links = Vec::new();
    let mut linked = Vec::new();
    for (path, item) in &places.0 {
        // A C library that is linked in is not a file of the program.
        if program.link_whole
            && matches!(item, Item::File)
            && let Some(module) = link::Module::of(path)?
        {
            linked.push(module);
            continue;
        }
        // The rest is above the program, where it does not look.
        let Some(name) = within(path, &root).filter(|name| !name.is_empty()) else { continue };
        match item {
            Item::File => contents.push((name, vela_front::files::stands_in(path).map_or_else(|| std::fs::read(path), |text| Ok(text.into_bytes())).map_err(|error| format!("{}: {error}", path.display()))?)),
            Item::Folder => drop(names.insert(name)),
            Item::Link(to) => links.extend(within(to, &root).map(|to| (name, to))),
        }
    }
    let mut files: Vec<(&str, File)> = names.iter().map(|name| (name.as_str(), File::Folder)).collect();
    files.extend(contents.iter().map(|(name, content)| (name.as_str(), File::Content(content))));
    files.extend(links.iter().map(|(name, to)| (name.as_str(), File::Link(to))));
    let name = |path: &Path| within(path, &root).ok_or_else(|| format!("{} is not among the program's files", path.display()));
    let main = name(&main)?;
    let mut modules = Vec::with_capacity(graph.modules.len());
    for (path, is_commonjs) in &graph.modules {
        modules.push((Path::new(ROOT).join(name(&places.add(path)?)?), *is_commonjs));
    }
    let mut application = Application {
        kind: Kind::Program,
        extension: Extension::None,
        mounts: true,
        only: program.only(),
        main: &main,
        options: options.iter().map(String::as_str).collect(),
        files,
        ..Default::default()
    };
    // Looked for first: without it nothing need be compiled.
    let runtime = match program.link_whole {
        true => Some(link::runtime_library(program.only())?),
        false => None,
    };
    let signatures: Vec<_> = linked.iter().flat_map(|module| module.signatures().iter().cloned()).collect();
    let code = match program.runtime {
        // Its compiled code would be another's.
        Some(_) => Code::default(),
        None => {
            // Only such a program has no other way to run the library: its code is much more than the rest.
            #[cfg(feature = "compile")]
            let library = if program.native == Some(Native::Only) { rt.native_library(&graph)? } else { Library::default() };
            #[cfg(not(feature = "compile"))]
            let library = Library::default();
            compiled(&application, &modules, loader, program.native(), program.link_whole, &library, &signatures)?
        }
    };
    application.code = &code.bytecode;
    application.native = &code.native;
    // The machine code of each WebAssembly module among the files. Another runtime's is its own.
    #[cfg_attr(not(all(feature = "compile", feature = "node")), allow(unused_mut))]
    let mut modules_ahead = Vec::new();
    #[cfg(all(feature = "compile", feature = "node"))]
    if program.native() && program.runtime.is_none() {
        for (_, content) in contents.iter().filter(|(_, content)| content.starts_with(b"\0asm")) {
            if let Some((hash, code)) = vela_node::precompile_webassembly(content)
                && !modules_ahead.iter().any(|(other, _)| *other == hash)
            {
                modules_ahead.push((hash, code));
            }
        }
    }
    application.wasm = modules_ahead.iter().map(|(hash, code): &([u8; 32], Vec<u8>)| (&hash[..], &code[..])).collect();
    // Only an executable that is linked whole can be without a compiler.
    if program.only() && program.link_whole {
        for (file, line, column) in &graph.wasm_made {
            eprintln!("warning: WebAssembly made at {}:{line}:{column} from bytes that are not a .wasm file of the program is a CompileError in an executable without a compiler\n  import the module, or name its file with --include\n", file.display());
        }
    }
    // Kept until the executable is read.
    let folder;
    let executable = match &program.runtime {
        Some(runtime) => runtime.clone(),
        None => match runtime {
            Some(runtime) => {
                folder = tempfile::Builder::new().prefix("vela-link-").tempdir()?;
                link::link(runtime, &linked, code.object.as_deref(), folder.path())?
            }
            None => this_executable()?,
        },
    };
    let written = Base::read(&executable).and_then(|base| base.write(&application, &output));
    // `--build-sea` says so of itself.
    written.map_err(|problem| problem.trim_start_matches("Error: ").to_owned())?;
    let size: usize = contents.iter().map(|(_, content)| content.len()).sum();
    println!("{}: {} files, {} KiB, and {} KiB of bytecode", output.display(), contents.len(), size.div_ceil(1024), code.bytecode.len().div_ceil(1024));
    if !modules_ahead.is_empty() {
        let size: usize = modules_ahead.iter().map(|(_, code)| code.len()).sum();
        println!("{} WebAssembly modules as machine code, {} KiB", modules_ahead.len(), size.div_ceil(1024));
    }
    if program.native() {
        let size = code.object.as_ref().map_or(code.native.len(), Vec::len);
        println!("{} functions and loops as machine code, {} KiB", code.loops, size.div_ceil(1024));
    }
    #[cfg(feature = "jit")]
    if program.allow_interpreter {
        let (own, library) = interpreted;
        println!("{} functions still need the interpreter: {own} of the program, and {library} of Vela's library", own + library);
    }
    Ok(0)
}

#[derive(Default)]
struct Code {
    bytecode: Vec<u8>,
    native: Vec<u8>,
    /// The same for a linker, when the whole program is linked.
    object: Option<Vec<u8>>,
    loops: usize,
}

#[cfg(feature = "compile")]
type Library = vela::NativeLibrary;
#[cfg(not(feature = "compile"))]
type Library = ();

/// The compiled code of `modules`, made where the application will have them, and with `native`
/// the machine code of their functions and loops, and of `library`: as an object if `whole`.
fn compiled(application: &Application, modules: &[(PathBuf, bool)], loader: LoaderConfig, native: bool, whole: bool, library: &Library, signatures: &[vela_ir::ffi::Signature]) -> Result<Code, Error> {
    // This process makes one application, and what is mounted stays.
    let application = Application::read(application.bytes().leak())?;
    embedded::mount(Tree::new(application.files.iter().copied()));
    let mut rt = Rt::new();
    rt.set_loader(loader);
    let mut lints = LintConfig::new();
    lints.set(Selector::Group(Group::All), Level::Allow);
    rt.set_lints(lints);
    let (bytecode, roots) = rt.embeddable_code(modules)?;
    let mut code = Code { bytecode, ..Default::default() };
    #[cfg(feature = "compile")]
    if native {
        vela_vm::tier::enter_everywhere(application.only);
        const NONE: &str = "--native: there is no machine code for this processor";
        if whole {
            let (object, loops) = rt.embeddable_object(&roots, library, signatures).ok_or(NONE)?;
            (code.object, code.loops) = (Some(object), loops);
        } else {
            (code.native, code.loops) = rt.embeddable_native_with(&roots, library, signatures).ok_or(NONE)?;
        }
    }
    #[cfg(not(feature = "compile"))]
    {
        let _ = (whole, roots, library, signatures, &mut code);
        if native {
            return Err("--native: this executable has no compiler".into());
        }
    }
    Ok(code)
}

#[cfg(all(test, feature = "jit"))]
mod tests {
    use super::*;

    #[test]
    fn only_refuses_code_made_from_text() {
        let given = || vec!["--no-warnings".to_owned()];
        let only = application_options(given(), true);
        assert_eq!(only, ["--no-warnings", "--disallow-code-generation-from-strings"]);
        assert_eq!(application_options(given(), false), given());
    }

    #[test]
    fn the_last_option_says_whether_code_from_text_is_refused() {
        let options = |list: &[&str]| list.iter().map(|option| (*option).to_owned()).collect::<Vec<_>>();
        let (refuse, allow) = ("--disallow-code-generation-from-strings", "--no-disallow-code-generation-from-strings");
        assert!(refuses_code_from_text(&options(&[allow, refuse])));
        assert!(!refuses_code_from_text(&options(&[refuse, allow])));
        assert!(!refuses_code_from_text(&[]));
    }

    #[test]
    fn what_the_options_mean_for_the_library() {
        let said = |options: &[&str]| given(&options.iter().map(|option| option.to_string()).collect::<Vec<_>>()).unwrap();
        assert!(said(&["--no-warnings"]).loads.is_none() && !said(&["--no-warnings"]).frozen);
        assert!(said(&["--frozen-intrinsics"]).frozen);
        for option in ["--require=./a.js", "--import=./a.mjs", "--experimental-loader=./a.mjs"] {
            assert!(said(&[option]).loads.is_some_and(|name| option.starts_with(name)), "{option}");
        }
    }

    #[test]
    fn the_application_takes_the_option_of_only() {
        let options = application_options(Vec::new(), true);
        assert!(crate::cli::direct_parser().try_get_matches_from(options).is_ok());
    }
}
