//! The `vela` command line.

#[cfg(feature = "node")]
mod bare;
#[cfg(feature = "node")]
mod build;
mod config_file;
#[cfg(feature = "node")]
mod link;
#[cfg(feature = "node")]
pub mod native;
mod node_args;
mod package;
mod repl;
#[cfg(feature = "node")]
mod sea;
#[cfg(feature = "node")]
mod watch;

use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand, ValueHint};
use std::path::PathBuf;
use vela::diagnostic::Style;
use vela::lint::{Level, Lint, LintConfig, Selector};
use vela::{Error, Options, Rt, TargetConfig, Value};

/// Runs JavaScript and TypeScript.
#[derive(Parser)]
#[command(name = "vela", version, about, args_conflicts_with_subcommands = true, args_override_self = true)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    #[command(flatten, next_help_heading = "Node options")]
    direct: Direct,
}

#[derive(Args)]
struct Runtime {
    /// Limit live heap storage in MiB.
    #[arg(long, alias = "max_old_space_size", value_name = "MIB", value_parser = heap_mib)]
    max_old_space_size: Option<usize>,
    /// The same limit, by V8's other name for it.
    #[arg(long, alias = "max_heap_size", value_name = "MIB", value_parser = heap_mib)]
    max_heap_size: Option<usize>,
    /// Load a module before evaluating code.
    #[arg(short = 'r', long, value_name = "MODULE")]
    require: Vec<String>,
    /// Import an ES module after all --require preloads.
    #[arg(long, value_name = "MODULE")]
    import: Vec<String>,
    #[cfg(feature = "node")]
    /// Load environment variables from a file.
    #[arg(long, value_name = "FILE")]
    env_file: Vec<PathBuf>,
    #[cfg(feature = "node")]
    /// Load environment variables if the file exists.
    #[arg(long, value_name = "FILE")]
    env_file_if_exists: Vec<PathBuf>,
    #[cfg(feature = "node")]
    #[command(flatten)]
    watch: watch::Watch,
    /// How an uncaught error is reported: `detailed`, or `node` for exactly what Node
    /// prints; over `VELA_ERRORS`, then `package.json`'s `vela.errors`.
    #[arg(long, value_name = "STYLE", value_parser = ["detailed", "node"])]
    errors: Option<String>,
    /// Check syntax without executing the script.
    #[arg(short = 'c', long)]
    check: bool,
    #[cfg(feature = "node")]
    #[command(flatten)]
    flags: node_args::NodeFlags,
    #[cfg(feature = "node")]
    #[command(flatten)]
    test: node_args::TestFlags,
    #[cfg(feature = "node")]
    #[command(flatten)]
    bench: node_args::BenchFlags,
}

fn heap_mib(value: &str) -> Result<usize, String> {
    value.parse::<usize>().ok().and_then(|mib| mib.checked_mul(1 << 20)).ok_or_else(|| "expected a heap size in MiB".to_owned())
}

fn runtime_limits(heap: Option<usize>, steps: Option<u64>) -> vela::Limits {
    vela::Limits {
        // 0 is V8's word for its own choice.
        heap_bytes: heap.filter(|bytes| *bytes > 0).unwrap_or_else(|| usize::try_from(4_u64 << 30).unwrap_or(vela::Limits::default().heap_bytes)),
        steps: steps.unwrap_or(u64::MAX),
        ..vela::Limits::default()
    }
}

impl Runtime {
    /// The most bytes the heap may keep.
    fn heap(&self) -> Option<usize> {
        self.max_heap_size.or(self.max_old_space_size)
    }
}

#[cfg(feature = "node")]
impl Runtime {
    /// Whether two options exclude each other or one is not valid, which is said. If not, the time
    /// that `--process-timeout` gives the program runs from here on.
    fn conflicts(&self) -> bool {
        let timed = || match &self.flags.process_timeout {
            Some(duration) if !in_worker() => {
                vela_node::process_timeout::start(duration, self.flags.report_on_process_timeout.is_some()).err()
            }
            _ => None,
        };
        let Some(message) = self.flags.conflict().map(str::to_owned).or_else(timed) else { return false };
        eprintln!("{}: {message}", std::env::args().next().unwrap_or_default());
        true
    }

    fn values(&self) -> Vec<String> {
        let mut values = self.flags.values();
        values.extend(self.test.values());
        values.extend(self.bench.values());
        for (name, modules) in [("--require", &self.require), ("--import", &self.import)] {
            for module in modules {
                values.extend([name.into(), module.clone()]);
            }
        }
        if let Some(errors) = &self.errors {
            values.extend(["--errors".into(), errors.clone()]);
        }
        for (name, paths) in [("--env-file", &self.env_file), ("--env-file-if-exists", &self.env_file_if_exists)] {
            if let Some(path) = paths.last() {
                values.extend([name.into(), path.display().to_string()]);
            }
        }
        values
    }
}

#[derive(Args)]
struct Direct {
    /// Print the compatible Node version.
    #[arg(short = 'v')]
    node_version: bool,
    /// Evaluate JavaScript.
    #[arg(short = 'e', long, allow_hyphen_values = true, conflicts_with = "print")]
    #[cfg_attr(feature = "node", arg(conflicts_with_all = ["watch", "watch_path"]))]
    eval: Option<String>,
    /// Evaluate JavaScript and print the result.
    #[arg(long, allow_hyphen_values = true)]
    #[cfg_attr(feature = "node", arg(conflicts_with_all = ["watch", "watch_path"]))]
    print: Option<String>,
    /// Print the result of the code: that of -e, or what follows.
    // Its code comes as that of `-e` (node_args::with_print).
    #[arg(short = 'p', conflicts_with = "print")]
    #[cfg_attr(feature = "node", arg(conflicts_with_all = ["watch", "watch_path"]))]
    print_result: bool,
    /// Select the module format for evaluated code or stdin.
    #[arg(long, value_parser = ["module", "commonjs", "module-typescript", "commonjs-typescript"])]
    input_type: Option<String>,
    #[command(flatten)]
    loader: node_args::Loader,
    #[command(flatten)]
    runtime: Runtime,
    /// Script followed by its arguments, or arguments to evaluated code.
    #[arg(value_name = "FILE_OR_ARG", trailing_var_arg = true, help_heading = "Arguments")]
    args: Vec<String>,

    /// Run test files: those named, else those found in the working directory.
    #[arg(long, overrides_with = "no_test")]
    test: bool,
    #[arg(long, hide = true, overrides_with = "test")]
    no_test: bool,

    /// Take options from a JSON file, node.config.json if none is named.
    // Read before all this is parsed (config_file.rs).
    #[arg(long, aliases = ["config_file", "experimental-config-file", "experimental_config_file"], value_name = "FILE",
        num_args = 0..=1, require_equals = true, default_missing_value = "node.config.json")]
    config_file: Option<PathBuf>,
    #[arg(long = "experimental-default-config-file", alias = "experimental_default_config_file", hide = true)]
    default_config_file: bool,

    /// Make a single executable application as this JSON file says.
    #[cfg(feature = "node")]
    #[arg(long, value_name = "CONFIG")]
    build_sea: Option<String>,

    /// Run benchmark files: those named or matching a pattern.
    #[cfg(feature = "node")]
    #[arg(long)]
    bench: bool,

    // Accepted for child processes. These switches do not provide V8
    // tuning and are excluded from the suite's supported directives.
    #[arg(short = 'i', long, hide = true)]
    interactive: bool,
    #[arg(long, hide = true)]
    no_node_snapshot: bool,
    #[arg(long, alias = "stack_size", hide = true, require_equals = true)]
    stack_size: Option<u32>,
}

#[derive(Subcommand)]
enum Command {
    /// Start an interactive TypeScript and JavaScript session.
    Repl,
    /// Run a package.json script, or a file with its lints shown.
    #[command(args_override_self = true)]
    Run {
        /// Stop after this many steps (calls, loop iterations and what regular expressions
        /// try); no limit unless given.
        #[arg(long, value_name = "STEPS")]
        max_steps: Option<u64>,
        #[command(flatten)]
        compile: Compile,
        #[command(flatten, next_help_heading = "Node options")]
        runtime: Runtime,
        /// Arguments passed to the script after --.
        #[arg(last = true, help_heading = "Arguments")]
        args: Vec<String>,
    },
    /// Run an installed executable from node_modules/.bin.
    #[command(trailing_var_arg = true)]
    X {
        #[arg(required = true, value_name = "BIN_OR_ARG")]
        args: Vec<String>,
    },
    /// Make one executable of a program: its files, its bytecode and Vela itself.
    #[cfg(feature = "node")]
    #[command(alias = "compile")]
    Build(sea::program::Program),
    /// Make a C library and its module, as `vela:build_run` asks.
    #[cfg(feature = "node")]
    #[command(hide = true)]
    NativeModule { asked: String },
    /// Makes the library without a runtime that a package is, as `vela build` asks of itself.
    #[cfg(feature = "node")]
    #[command(hide = true)]
    LibraryModule { asked: String },
    /// Makes an executable without a runtime, as `vela build` asks of itself.
    #[cfg(feature = "node")]
    #[command(hide = true)]
    BareExecutable { asked: String },
    /// Print what Vela makes of a file, for work on Vela.
    Dump {
        /// Which form of the program.
        #[arg(value_enum)]
        form: Form,
        #[command(flatten)]
        compile: Compile,
    },
    /// Run IR text, from `dump ir`.
    #[command(hide = true)]
    RunIr {
        #[arg(value_hint = ValueHint::FilePath)]
        file: PathBuf,
        /// The function to call.
        #[arg(default_value = vela_front::ENTRY)]
        entry: String,
    },
    /// List every lint and lint group, with its default level.
    Lints,
    /// Print a shell completion script: `vela completions zsh > ~/.zfunc/_vela`.
    Completions { shell: clap_complete::Shell },
}

/// What `vela dump` prints.
#[derive(Clone, Copy, clap::ValueEnum)]
enum Form {
    /// The intermediate code, as text that `run-ir` reads.
    Ir,
    /// What the interpreter runs.
    Bytecode,
    /// The functions that have no machine code for all they do, and what in them has none.
    #[cfg(feature = "jit")]
    Native,
}

/// A source file to compile, and how.
#[derive(Args)]
struct Compile {
    /// A `.js` or `.ts` file.
    #[arg(value_hint = ValueHint::FilePath)]
    file: PathBuf,
    /// Ignore type annotations and inference: run only the generic code.
    #[arg(long)]
    no_types: bool,
    /// Follow this Node release's semantics, the newest the range allows (`22`,
    /// `^24.14`); over `package.json`'s `vela.node`, then `engines.node`.
    #[arg(long, value_name = "RANGE", help_heading = "Node options")]
    node: Option<String>,
    /// Follow this TypeScript release's semantics; over `package.json`'s
    /// `vela.typescript`, then its `typescript` dependency.
    #[arg(long, value_name = "RANGE")]
    typescript: Option<String>,
    /// Allow a lint or group: never report it (`vela lints` lists them).
    #[arg(
        short = 'A',
        long = "allow",
        value_name = "LINT",
        hide_possible_values = true
    )]
    allow: Vec<Selector>,
    /// Warn on a lint or group.
    #[arg(
        short = 'W',
        long = "warn",
        value_name = "LINT",
        hide_possible_values = true
    )]
    warn: Vec<Selector>,
    /// Deny a lint or group: it stops the compile (`-D warnings` denies every warning).
    #[arg(
        short = 'D',
        long = "deny",
        value_name = "LINT",
        hide_possible_values = true
    )]
    deny: Vec<Selector>,
    #[command(flatten, next_help_heading = "Node options")]
    loader: node_args::Loader,
}

/// Whether `error` was a worker's program that does not compile, and its parent was told.
#[cfg(feature = "node")]
fn told_parent(error: &Error) -> bool {
    if !in_worker() {
        return false;
    }
    let name = worker_code().filter(|(_, module)| !module).map(|_| "[worker eval]");
    let Some(error) = vela::diagnostic::node_error(error.as_ref(), name) else { return false };
    let stack = if error.placed { error.place + &error.title } else { error.title };
    let body = serde_json::json!([error.class, error.message, stack, error.code, error.url]);
    vela_node::tell_uncompiled(&body.to_string()).is_ok()
}

fn report_error(error: &Error, style: Style) {
    #[cfg(feature = "node")]
    if told_parent(error) {
        return;
    }
    eprintln!("{}", vela::diagnostic::render(error.as_ref(), style));
}

/// How uncaught errors are reported: `flag`, else `VELA_ERRORS`, else `vela.errors` of
/// the `package.json` nearest to `file`.
fn error_style(flag: Option<&str>, file: Option<&std::path::Path>) -> Result<vela::diagnostic::Errors, String> {
    let (from, name) = if let Some(name) = flag {
        ("--errors", name.to_owned())
    } else if let Some(name) = std::env::var("VELA_ERRORS").ok().filter(|name| !name.is_empty()) {
        ("VELA_ERRORS", name)
    } else if let Some(name) = file.and_then(vela_front::target::package_errors) {
        ("package.json: `vela.errors`", name)
    } else {
        return Ok(Default::default());
    };
    name.parse().map_err(|message| format!("{from}: {message}"))
}

fn unsettled(error: &Error) -> bool {
    matches!(
        error.downcast_ref::<vela::RunError>().map(vela::RunError::inner),
        Some(vela::RunError::Fault(vela::Fault::UnsettledTopLevelAwait))
    )
}

/// Writes the diagnostic report of a run whose heap was full, when `--report-on-fatalerror` asks for it.
#[cfg(feature = "node")]
fn report_full_heap(rt: &Rt, error: &Error) {
    let Some(error) = error.downcast_ref::<vela::RunError>() else { return };
    if matches!(error.inner(), vela::RunError::HeapLimit)
        && let Some((heap, limit)) = rt.heap_statistics()
    {
        vela_node::report::out_of_memory(heap, limit, vela_node::report::stack_lines(error.frames()));
    }
}

/// Reports what ended a run whose 'exit' left `code`. Node only warns of a module still
/// awaiting, and says nothing when the program chose a code itself.
fn report_failure(error: &Error, code: i32, style: Style) {
    if !unsettled(error) || code == 13 && !style.quiet {
        report_error(error, style);
    }
}

fn exit_from_result(res: Result<i32, Error>, style: Style) -> std::process::ExitCode {
    match res {
        // As Node's exit codes: the low byte.
        Ok(code) => std::process::ExitCode::from(code as u8),
        // `process.exit(code)`: what it says is not an error.
        Err(error) if let Some(code) = error.downcast_ref::<vela::RunError>().and_then(vela::RunError::exit_code) => {
            std::process::ExitCode::from(code as u8)
        }
        // The program was told of already.
        #[cfg(feature = "node")]
        Err(_) if vela_node::process_timeout::expired() => std::process::ExitCode::from(vela_node::process_timeout::EXIT_CODE),
        Err(error) => {
            report_failure(&error, 13, style);
            // Node's code for a main module still awaiting at its top level.
            if unsettled(&error) { std::process::ExitCode::from(13) } else { std::process::ExitCode::FAILURE }
        }
    }
}

/// Has `rt` keep compiled code between runs, and use what is there: in the directory
/// `NODE_COMPILE_CACHE` names, else in one of Vela's for the program with main file `main`.
fn keep_code(rt: &mut Rt, main: Option<&std::path::PathBuf>) {
    #[cfg(feature = "node")]
    if let Some(dir) = std::env::var("NODE_COMPILE_CACHE").ok().filter(|dir| !dir.is_empty()) {
        let is_set = |name| std::env::var(name).is_ok_and(|value| value == "1");
        rt.compile_cache(&dir, is_set("NODE_COMPILE_CACHE_PORTABLE"), is_set("NODE_COMPILE_CACHE_READONLY"));
        return;
    }
    // Vela's own cache is written nowhere the program was not granted.
    #[cfg(feature = "node")]
    if vela_node::permission::enabled() {
        return;
    }
    if let (Some(dir), Some(main)) = (code_cache_dir(), main) {
        rt.cache_code(&dir, main);
    }
}

/// Where compiled code is kept between runs: in the folder `VELA_CODE_CACHE` names, or in Vela's own.
fn code_cache_dir() -> Option<std::path::PathBuf> {
    let folder = vela_sys::fs::own_cache()?;
    Some(if std::env::var_os("VELA_CODE_CACHE").is_some_and(|named| !named.is_empty()) { folder } else { folder.join("code") })
}

/// The command line without the program: a worker's comes from its parent.
fn given_args() -> Vec<String> {
    #[cfg(feature = "node")]
    if let Some(args) = vela_node::with_start(|start| start.args.clone()) {
        return args;
    }
    std::env::args().skip(1).collect()
}

/// The parser of the direct command line, for some of it.
fn direct_parser() -> clap::Command {
    Direct::augment_args(clap::Command::new("flags").disable_help_flag(true).no_binary_name(true).args_override_self(true))
}

/// The options that come before `args`, those of the command line: `NODE_OPTIONS`, or in its absence
/// what a `--config-file` and the files of `--env-file` have for it, and then the config file's own.
/// The error is Node's text.
/// `ignores`: an application that takes nothing from `NODE_OPTIONS`.
fn given_options(args: &[String], ignores: bool) -> Result<Vec<String>, String> {
    // A worker's environment has them already.
    #[cfg(feature = "node")]
    let filed = if in_worker() { Default::default() } else { vela_node::dotenv::from_args(args)? };
    let config = config_file::Config::read(args, direct_parser)?.unwrap_or_default();
    // A worker is told an empty one when its parent has none.
    let from_env = match told("__VELA_NODE_OPTIONS") {
        Some(told) => (!told.is_empty()).then(|| told.into()),
        None => std::env::var_os("NODE_OPTIONS"),
    }
    .filter(|_| !ignores);
    let mut options = match from_env {
        Some(given) => node_args::env_arguments(&given.to_string_lossy(), direct_parser)?,
        None => {
            #[allow(unused_mut)]
            let mut given = config.node_options;
            #[cfg(feature = "node")]
            if let Some(more) = filed.get("NODE_OPTIONS") {
                given.extend(node_args::split_node_options(more)?);
            }
            node_args::arguments(&given, true, direct_parser)?
        }
    };
    #[cfg(feature = "node")]
    vela_node::set_env_files(filed);
    options.extend(node_args::arguments(&config.flags, false, direct_parser)?);
    Ok(options)
}

/// What this worker's parent told it as `name`.
fn told(_name: &str) -> Option<String> {
    #[cfg(feature = "node")]
    return vela_node::told(_name);
    #[cfg(not(feature = "node"))]
    None
}

fn in_worker() -> bool {
    #[cfg(feature = "node")]
    return vela_node::with_start(|_| ()).is_some();
    #[cfg(not(feature = "node"))]
    false
}

/// The code of a worker that runs no file, and whether it is a module.
fn worker_code() -> Option<(String, bool)> {
    #[cfg(feature = "node")]
    return vela_node::with_start(|start| start.source.clone().map(|source| (source.text, source.module)))?;
    #[cfg(not(feature = "node"))]
    None
}

/// The module that imports `url`, which a file's is relative to the working folder.
fn import_of(url: &str) -> String {
    let scheme = url.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic()) && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    });
    let from = if scheme || url.starts_with(['/', '.']) { "" } else { "./" };
    format!("import {:?};\n", format!("{from}{url}"))
}

/// Runs the command line this process was given, or the application in its executable.
pub fn main() -> std::process::ExitCode {
    let code = run_main();
    #[cfg(feature = "node")]
    vela_node::process_timeout::stopping();
    #[cfg(feature = "node")]
    vela_node::finish_channels();
    #[cfg(feature = "pairs")]
    eprint!("{}", vela_vm::pairs::report(40));
    code
}

fn run_main() -> std::process::ExitCode {
    use std::io::IsTerminal;
    #[cfg(feature = "node")]
    vela_node::started();
    // First, while there is one thread: a worker's environment comes with it.
    #[cfg(feature = "node")]
    if let Err(error) = vela_node::take_start() {
        eprintln!("vela: a worker did not get its start: {error}");
        return std::process::ExitCode::FAILURE;
    }
    #[cfg(all(unix, feature = "node"))]
    vela_sys::signal::reset();
    let mut style = Style {
        color: std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none(),
        ..Style::default()
    };
    #[cfg(feature = "node")]
    let started = match sea::started() {
        Ok(application) => application.filter(|application| !sea::is_vela(application)),
        Err(problem) => {
            eprintln!("vela: {problem}");
            return std::process::ExitCode::FAILURE;
        }
    };
    #[cfg(feature = "node")]
    let ignores = started.is_some_and(|application| application.extension != vela_sys::embedded::Extension::Env);
    // A worker's command line is its parent's.
    #[cfg(feature = "node")]
    let application = started.filter(|_| !in_worker());
    #[cfg(feature = "node")]
    let is_application = application.is_some();
    #[cfg(not(feature = "node"))]
    let (is_application, ignores) = (false, false);
    let raw_args = given_args();
    #[cfg(feature = "node")]
    let raw_args = match application {
        None => raw_args,
        Some(application) => match sea::arguments(application, raw_args, |options| node_args::env_arguments(options, direct_parser)) {
            Ok(args) => args,
            Err(message) => {
                eprintln!("{}: {message}", std::env::args().next().unwrap_or_default());
                return std::process::ExitCode::from(9);
            }
        },
    };
    let command = Cli::command().arg_required_else_help(std::io::stdin().is_terminal());
    let direct = is_application || raw_args.first().is_some_and(|arg| arg != "help" && command.find_subcommand(arg).is_none());
    let line = if direct { node_args::with_print(&raw_args, direct_parser) } else { raw_args.clone() };
    let explicit = !is_application && raw_args.first().is_some_and(|arg| arg == "run");
    let invocation = &raw_args[usize::from(explicit)..];
    let program = std::env::args().next().unwrap_or_else(|| "vela".into());
    #[cfg(feature = "node")]
    vela_node::reached(vela_node::Milestone::NodeStart);
    if let [name, args @ ..] = invocation
        && (explicit || direct)
        && !is_application
    {
        match package::script(name, args, explicit) {
            Ok(None) => {}
            Ok(Some(code)) => return exit_from_result(Ok(code), style),
            Err(error) => return exit_from_result(Err(error), style),
        }
    }
    // Node reads NODE_OPTIONS first, with the direct command line's own parser, and the
    // command line after it. A worker's is its parent's, which it was told apart from its
    // environment. It goes for whatever runs a program in this process: `vela run file` and
    // `vela repl` take what their own options have of it.
    let repl = !is_application && raw_args.first().is_some_and(|arg| arg == "repl");
    let from_env = if raw_args.is_empty() || direct || explicit || repl {
        match given_options(if direct { &line } else if explicit { invocation } else { &[] }, ignores) {
            Ok(arguments) => arguments,
            Err(message) => {
                eprintln!("{program}: {message}");
                return std::process::ExitCode::from(9);
            }
        }
    } else {
        Vec::new()
    };
    #[cfg(feature = "node")]
    let run_env = if explicit || repl { run_exec_argv(&from_env) } else { Vec::new() };
    #[cfg(not(feature = "node"))]
    let run_env: Vec<String> = Vec::new();
    let mut merged = vec![program.clone()];
    if raw_args.is_empty() || direct {
        merged.extend(from_env);
        merged.extend(line);
    } else {
        merged.extend(raw_args.iter().cloned());
        if explicit {
            merged.splice(2..2, run_env.iter().cloned());
        }
    }
    let matches = command.try_get_matches_from(merged).unwrap_or_else(|err| {
        if direct && err.use_stderr() {
            let unknown = err.get(clap::error::ContextKind::InvalidArg).filter(|_| err.kind() == clap::error::ErrorKind::UnknownArgument);
            match unknown {
                // Node's text, then what the parser suggests.
                Some(option) => {
                    let text = err.to_string();
                    let option = option.to_string();
                    let given = raw_args.iter().find(|arg| arg.split_once('=').is_some_and(|(name, _)| name == option));
                    let option = given.unwrap_or(&option);
                    eprint!("{program}: bad option: {option}\n{}", text.split_once('\n').map_or("", |(_, rest)| rest));
                }
                None => {
                    let _ = err.print();
                }
            }
            std::process::exit(9);
        }
        err.exit()
    });
    let lints = lint_settings(&matches);
    let mut cli = Cli::from_arg_matches(&matches).unwrap_or_else(|err| err.exit());
    let reporting = match &mut cli.command {
        None => Some((&mut cli.direct.runtime.errors, cli.direct.args.first().map(std::path::Path::new))),
        Some(Command::Run { runtime, compile, .. }) => Some((&mut runtime.errors, Some(compile.file.as_path()))),
        _ => None,
    };
    if let Some((errors, file)) = reporting {
        match error_style(errors.as_deref(), file) {
            Ok(vela::diagnostic::Errors::Node) => {
                style.errors = vela::diagnostic::Errors::Node;
                *errors = Some("node".into());
            }
            Ok(vela::diagnostic::Errors::Detailed) => {}
            Err(message) => {
                eprintln!("vela: {message}");
                return std::process::ExitCode::from(9);
            }
        }
    }
    #[cfg(feature = "node")]
    {
        let startup = match &cli.command {
            None if !cli.direct.node_version => Some((
                &cli.direct.runtime,
                cli.direct.args.first().map(std::path::Path::new),
                cli.direct.args.get(1..).unwrap_or_default(),
            )),
            Some(Command::Run { runtime, compile, args, .. }) => Some((
                runtime,
                Some(compile.file.as_path()),
                args.as_slice(),
            )),
            _ => None,
        };
        if let Some((runtime, file, args)) = startup {
            // The supervisor's child reads the same NODE_OPTIONS, and a worker never
            // watches.
            let supervised = std::env::var_os(watch::CHILD).is_some() || in_worker();
            // The test runner does its own watching.
            let testing = matches.subcommand().is_none() && (cli.direct.test || cli.direct.bench);
            if runtime.watch.enabled() && !supervised && !testing {
                return exit_from_result(runtime.watch.run(file, &raw_args, args), style);
            }
            if let Some(seed) = runtime.flags.random_seed {
                vela_ir::RANDOM_SEED.store(seed, std::sync::atomic::Ordering::Relaxed);
            }
            #[cfg(feature = "jit")]
            if runtime.flags.jitless.is_some() {
                vela::JITLESS.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            if runtime.flags.allow_natives_syntax.is_some() || told("__VELA_NATIVES_SYNTAX").is_some() {
                vela_ir::NATIVES_SYNTAX.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }
    let result = match cli.command {
        Some(command) => run(command, lints, style, invocation, &run_env),
        None => run_node_compat(cli.direct, &raw_args, style),
    };
    exit_from_result(result, style)
}

fn check_syntax(entry_file: Option<PathBuf>, input_type: Option<&str>) -> Result<i32, Error> {
    let (path, source) = match entry_file {
        Some(path) if path.as_os_str() != "-" => {
            let path = vela_front::resolve_main(&path);
            let source = std::fs::read_to_string(&path)?;
            (path, source)
        }
        _ => {
            let name = match input_type {
                Some("module") => "[stdin].mjs",
                Some("module-typescript") => "[stdin].mts",
                Some("commonjs-typescript") => "[stdin].cts",
                _ => "[stdin].cjs",
            };
            (PathBuf::from(name), std::io::read_to_string(std::io::stdin())?)
        }
    };
    // Reported as any code that does not compile.
    vela_front::check_syntax(&path, source)?;
    Ok(0)
}

/// What evaluated code is, as a file's extension: what `--input-type` says, else as Node's
/// `evalTypeScript` takes it: CommonJS, else a module if only that parses, else either with
/// types.
fn eval_extension(code: &str, input_type: Option<&str>) -> &'static str {
    let parses = |name: &str| vela_front::check_syntax(std::path::Path::new(name), code.into()).is_ok();
    match input_type {
        Some("module") => return "mjs",
        Some("module-typescript") => return "mts",
        Some("commonjs") => return "cjs",
        _ if parses("[eval].cjs") => return "cjs",
        Some("commonjs-typescript") => return "cts",
        _ => {}
    }
    ["mjs", "cts", "mts"].into_iter().find(|ext| parses(&format!("[eval].{ext}"))).unwrap_or("cjs")
}

/// The program of `-e`, `-p`, stdin and `--test`: `startMain` of the bootstrap says what runs.
const MAIN_STUB: &str = "void globalThis.__velaRunMain();\n";

fn run_node_compat(direct: Direct, raw: &[String], style: Style) -> Result<i32, Error> {
    #[cfg(feature = "node")]
    let style = Style {
        quiet: direct.runtime.flags.no_warnings.is_some() || std::env::var("NODE_NO_WARNINGS").is_ok_and(|value| value == "1"),
        ..style
    };
    if direct.node_version {
        println!("{}", vela::NODE_VERSION);
        return Ok(0);
    }
    #[cfg(feature = "node")]
    if direct.runtime.conflicts() {
        return Ok(9);
    }
    #[cfg(feature = "node")]
    if let Some(config) = &direct.build_sea {
        return Ok(sea::build(config));
    }
    // The application whose main script Vela's library runs.
    #[cfg(feature = "node")]
    let application = vela_sys::embedded::application().ok().flatten().filter(|application| !in_worker() && !sea::is_vela(application));
    #[cfg(feature = "node")]
    let embeds = application.is_some_and(sea::embeds);
    #[cfg(not(feature = "node"))]
    let embeds = false;
    let print_eval = direct.print_result || direct.print.is_some();
    if direct.runtime.check && (print_eval || direct.eval.is_some()) {
        eprintln!("{}: either --check or --eval can be used, not both", std::env::args().next().unwrap_or_default());
        return Ok(9);
    }
    // Node's checks of `--test` and `--bench` (EnvironmentOptions::CheckOptions).
    #[cfg(feature = "node")]
    let (bench, watches) = (direct.bench, direct.runtime.watch.enabled());
    #[cfg(not(feature = "node"))]
    let (bench, watches) = (false, false);
    if direct.test || bench {
        let runner = if bench { "--bench" } else { "--test" };
        let other = [
            (bench && direct.test, "--test"),
            (direct.runtime.check, "--check"),
            (print_eval || direct.eval.is_some(), "--eval"),
            (direct.interactive, "--interactive"),
            (bench && watches, "--watch"),
        ];
        if let Some((_, name)) = other.iter().find(|(given, _)| *given) {
            eprintln!("{}: either {runner} or {name} can be used, not both", std::env::args().next().unwrap_or_default());
            return Ok(9);
        }
    }
    #[cfg(feature = "node")]
    {
        let refused = if bench && direct.runtime.bench.bench_samples == Some(0) {
            Some("--bench-samples must be greater than 0")
        } else if direct.runtime.flags.experimental_bench.is_none() && (bench || !direct.runtime.bench.values().is_empty()) {
            Some("--experimental-bench is required to use --bench or related options")
        } else {
            None
        };
        if let Some(message) = refused {
            eprintln!("{}: {message}", std::env::args().next().unwrap_or_default());
            return Ok(9);
        }
    }
    // A worker of a test file runs its own script.
    let test = cfg!(feature = "node") && direct.test && !in_worker();
    let bench = bench && !in_worker();
    // Vela's library finds the files to run.
    let runner = test || bench;
    let eval_code = direct.print.or(direct.eval);
    // Not for the worker of `module.register`'s hooks, which runs Vela's own, nor a web worker,
    // whose `type` says it.
    let input_type = direct.input_type.filter(|_| told("__VELA_HOOKS_WORKER").is_none() && told("__VELA_WEB_WORKER").is_none());

    #[cfg(feature = "node")]
    let loader_values = direct.loader.values();
    let node_args::Loader { conditions, package_map, no_addons, preserve_symlinks, preserve_symlinks_main } = direct.loader;
    // Clap leaves the entire script tail intact. Use its length to preserve
    // the original spelling and grouping of options in process.execArgv.
    let mut script_args = direct.args.into_iter();
    let own = raw.len() - script_args.len();
    #[cfg(feature = "node")]
    {
        let evaluates = eval_code.is_some() || direct.interactive;
        let evaluates = if in_worker() { told("__VELA_EVALUATES").is_some() } else { evaluates };
        let first = script_args.as_slice().first().filter(|_| !in_worker()).map_or("", String::as_str);
        enable_permissions(&direct.runtime.flags, &direct.runtime.require, (!evaluates).then_some(first));
    }
    // A `Worker` with `eval` or a `data:` URL has code, not a file.
    let worker_code = worker_code();
    // Vela's library checks the syntax, as Node's does: the file stays in `process.argv`.
    // A TypeScript one is parsed here, as TypeScript: Node's check reads it as JavaScript.
    let typescript = input_type.as_deref().is_some_and(|kind| kind.ends_with("typescript"))
        || script_args.as_slice().first().is_some_and(|file| {
            let ext = std::path::Path::new(file).extension().and_then(|ext| ext.to_str());
            matches!(ext, Some("ts" | "mts" | "cts" | "tsx"))
        });
    let check = cfg!(feature = "node") && direct.runtime.check && !in_worker() && !typescript;
    let mut entry_file = if eval_code.is_none() && !runner && !check && !embeds && worker_code.is_none() {
        script_args.next().map(PathBuf::from)
    } else {
        None
    };
    if direct.runtime.check && !check {
        return check_syntax(entry_file.filter(|file| !file.as_os_str().is_empty()), input_type.as_deref());
    }
    let worker_module = worker_code.as_ref().is_some_and(|&(_, module)| module);
    let worker_eval = worker_code.is_some() && !worker_module;
    // With `--entry-url` as well.
    #[cfg(feature = "node")]
    let url = entry_file.take_if(|_| direct.runtime.flags.entry_url.is_some() && !in_worker()).map(|url| url.display().to_string());
    #[cfg(not(feature = "node"))]
    let url: Option<String> = None;
    // One that says no more than a file's path is that file.
    if let Some(url) = &url {
        let path = url.strip_prefix("file://").unwrap_or(url);
        entry_file = Some(PathBuf::from(path)).filter(|file| !path.contains(['%', '?', '#']) && file.is_file());
    }
    let imports_main = worker_module || (url.is_some() && entry_file.is_none());
    let worker_code = worker_code.or_else(|| url.as_ref().filter(|_| imports_main).map(|url| (import_of(url), true)));
    let (eval_code, mut entry_file) = match worker_code {
        Some((code, _)) => (Some(code), None),
        None => (eval_code, entry_file),
    };
    // Node's internal/main/eval_stdin.js: `-`, or nothing to run and stdin not a terminal.
    // An empty name is no file either; `process.argv` has both.
    let stand_in = entry_file.take_if(|file| file.as_os_str() == "-" || file.as_os_str().is_empty());
    let dash = stand_in.as_ref().is_some_and(|file| !file.as_os_str().is_empty());
    let from_stdin = eval_code.is_none()
        && !runner
        && !check
        && !embeds
        && !direct.interactive
        && (dash || (entry_file.is_none() && !std::io::IsTerminal::is_terminal(&std::io::stdin())));
    let (eval_code, entry_file) = if from_stdin {
        let mut code = Vec::new();
        std::io::Read::read_to_end(&mut std::io::stdin(), &mut code)?;
        (Some(String::from_utf8_lossy(&code).into_owned()), None)
    } else {
        (eval_code, entry_file)
    };
    #[cfg(feature = "node")]
    let expose_internals = direct.runtime.flags.expose_internals.is_some();
    #[cfg(feature = "node")]
    let gates = direct.runtime.flags.gates();
    #[cfg(feature = "node")]
    let no_require_module = direct.runtime.flags.refuses_required_modules();
    // Node's SelectLoadMode: `-i` without a script starts Node's REPL, after which the
    // `-e` source, if any, runs. The bootstrap starts it when told `--interactive`.
    let node_repl = cfg!(feature = "node") && direct.interactive && entry_file.is_none();
    // The REPL refuses `--input-type`; its bootstrap runs only beside a CommonJS entry.
    let input = if imports_main { Some("module") } else { input_type.as_deref().filter(|_| !node_repl) };
    let ext = eval_code.as_deref().map_or("cjs", |code| eval_extension(code, input));
    #[cfg(feature = "node")]
    {
        let mut flags = direct.runtime.values();
        flags.extend(loader_values);
        if check {
            flags.extend(["--check".into(), "true".into(), "--vela-eval-script".into(), "true".into()]);
        }
        if embeds {
            flags.extend(["--vela-embedded".into(), "true".into(), "--vela-eval-script".into(), "true".into()]);
        }
        if test {
            flags.extend(["--test".into(), "true".into()]);
            if direct.runtime.watch.enabled() {
                flags.extend(["--watch".into(), "true".into()]);
            }
        }
        if let Some(config) = direct.config_file.or(direct.default_config_file.then(|| config_file::DEFAULT.into())) {
            flags.extend(["--config-file".into(), config.display().to_string()]);
        }
        if bench {
            flags.extend(["--bench".into(), "true".into()]);
        }
        if node_repl {
            flags.extend(["--interactive".into(), "true".into()]);
        }
        if let Some(input_type) = &input_type {
            flags.extend(["--input-type".into(), input_type.clone()]);
        }
        if print_eval {
            flags.extend(["--print".into(), "true".into()]);
        }
        // CommonJS `-e` / `-p` / stdin run as Node's global script, not as a `.cjs` entry.
        if eval_code.is_some() {
            if ext == "cjs" {
                flags.extend(["--vela-eval-script".into(), "true".into()]);
                flags.extend([
                    "--vela-eval-name".into(),
                    if from_stdin {
                        "[stdin]".into()
                    } else if worker_eval {
                        "[worker eval]".into()
                    } else {
                        "[eval]".into()
                    },
                ]);
            }
        } else if node_repl {
            flags.extend(["--vela-eval-script".into(), "true".into()]);
            flags.extend(["--vela-eval-name".into(), "[eval]".into()]);
        }
        vela_node::set_node_flags(flags);
        let opts = &raw[..own];
        let end = own - usize::from(opts.last().is_some_and(|s| s == "--"));
        vela_node::set_exec_argv(raw[..end].iter().map(|arg| config_file::spelled(arg)).collect(), eval_code.clone().filter(|_| !imports_main));
    }
    let mut eval_source: Option<String> = None;
    #[cfg(feature = "node")]
    let eval_code = if node_repl { Some(eval_code.unwrap_or_default()) } else { eval_code };
    let file_to_run = if runner || check || embeds {
        eval_source = Some(MAIN_STUB.into());
        std::env::current_dir()
            .unwrap_or_else(|_| std::env::temp_dir())
            .join(format!("[test{}", vela::diagnostic::EVAL_WRAPPER))
    } else if let Some(code) = eval_code {
        let name = if from_stdin { "stdin" } else { "eval" };
        // Node runs `-e` code as `[eval]` in the working directory: `require('./x')`
        // and `node_modules` are found from there.
        // A deleted working directory leaves the temporary one, as before.
        // The script itself runs after preloads (`internal/main/eval_string`).
        // Code that does not parse is compiled as it is, for the compiler's own report.
        let script_eval = cfg!(feature = "node")
            && ext == "cjs"
            && vela_front::check_syntax(std::path::Path::new("[eval].cjs"), code.clone()).is_ok();
        let dir = std::env::current_dir().unwrap_or_else(|_| std::env::temp_dir());
        // The module's name for the program has no extension.
        let (path, shown) = if imports_main {
            let path = dir.join(vela_front::ENTRY_EVAL);
            (path.clone(), path)
        } else if script_eval {
            let path = dir.join(format!("[{name}{}", vela::diagnostic::EVAL_WRAPPER));
            (path.clone(), path)
        } else if matches!(ext, "mjs" | "mts") {
            (dir.join(format!("{}.{ext}", vela_front::EVALUATED)), dir.join(vela_front::EVALUATED))
        } else {
            let path = dir.join(format!("[{name}].{ext}"));
            (path.clone(), path)
        };
        let mut full_code = String::new();
        if script_eval {
            full_code.push_str(MAIN_STUB);
        } else if print_eval {
            if let Some(expr) = vela_front::print_expression(&path, &code)? {
                full_code.push_str(&code[..expr.start]);
                full_code.push_str("console.log((");
                full_code.push_str(&code[expr.clone()]);
                full_code.push_str("))");
                full_code.push_str(&code[expr.end..]);
            } else {
                full_code.push_str(&code);
                full_code.push_str("\n;console.log(undefined);");
            }
        } else {
            full_code.push_str(&code);
        }
        vela_vm::note_eval_source(&shown.display().to_string(), &full_code.as_str().into(), vela_vm::Shift::default());
        eval_source = Some(full_code);
        path
    } else if let Some(file) = entry_file {
        file
    } else {
        return repl::run(style, &(direct.runtime.require, direct.runtime.import));
    };

    let heap = direct.runtime.heap();
    // `--import` is for the test files, not the runner. Without processes of their own they
    // load it, and what `--require` names, once the root test exists (`run()` does it).
    #[cfg(feature = "node")]
    let (require, import) = match direct.runtime.test.test_isolation.as_deref() {
        Some("none") if test => (Vec::new(), Vec::new()),
        // Each imports them for itself.
        _ if runner => (direct.runtime.require, Vec::new()),
        // The worker of `module.register`'s hooks is not where the program runs.
        _ if told("__VELA_HOOKS_WORKER").is_some() => (direct.runtime.require, Vec::new()),
        _ => (direct.runtime.require, direct.runtime.import),
    };
    #[cfg(not(feature = "node"))]
    let (require, import) = (direct.runtime.require, direct.runtime.import);
    let mut rt = Rt::new();
    rt.set_limits(runtime_limits(heap, None));
    let mut lints = LintConfig::new();
    lints.set(Selector::Group(vela::lint::Group::All), Level::Allow);
    rt.set_lints(lints);
    rt.set_target(TargetConfig::new());
    rt.set_loader(vela::LoaderConfig {
        #[cfg(feature = "node")]
        on_load: watch::reporter().or_else(vela_node::dependency_reporter),
        require,
        import,
        #[cfg(feature = "node")]
        hooks: !test && !direct.runtime.flags.experimental_loader.is_empty() && told("__VELA_HOOKS_WORKER").is_none(),
        #[cfg(feature = "node")]
        frozen_intrinsics: direct.runtime.flags.frozen_intrinsics.is_some(),
        conditions,
        package_map,
        #[cfg(feature = "node")]
        expose_internals,
        #[cfg(feature = "node")]
        gates,
        #[cfg(feature = "node")]
        no_require_module,
        #[cfg(feature = "node")]
        no_addons: no_addons || vela_node::permission::refuses_addons(),
        #[cfg(not(feature = "node"))]
        no_addons,
        preserve_symlinks,
        preserve_symlinks_main,
        ..Default::default()
    });
    #[cfg(feature = "node")]
    let embedded = vela_sys::embedded::application().ok().flatten();
    #[cfg(feature = "node")]
    if let Some(application) = embedded {
        rt.embedded_code(application.code);
        // SAFETY: `vela build` put it there as `embeddable_native` gave it, or linked in what
        // `embeddable_object` did.
        #[cfg(feature = "jit")]
        unsafe {
            let jit = if application.only { vela::Jit::built_only() } else { vela::Jit::asked() };
            // Also when its code is not for this Vela: none is made instead.
            if application.only {
                rt.set_jit(jit);
            }
            if !rt.linked_native(jit) {
                rt.embedded_native(jit, application.native)
            }
        };
    }
    #[cfg(not(feature = "node"))]
    let embedded: Option<()> = None;
    if embedded.is_none() {
        keep_code(&mut rt, eval_source.is_none().then_some(&file_to_run));
    }
    let compiled = match &eval_source {
        Some(source) => rt.compile_source(&file_to_run, source),
        None => rt.compile_to_run(&file_to_run),
    };
    for diagnostic in rt.take_diagnostics() {
        eprintln!("{}\n", vela::diagnostic::render_lint(&diagnostic, style));
    }
    let result = match compiled {
        Ok(compiled) => {
            #[cfg(feature = "node")]
            {
                let mut argv = vec![
                    std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default(),
                ];
                if application.is_some_and(|application| application.kind != vela_sys::embedded::Kind::Program) {
                    // Node repeats the name it was run by.
                    argv.push(std::env::args().next().unwrap_or_default());
                } else if worker_eval {
                    argv.push("[worker eval]".into());
                } else if let Some(url) = url {
                    argv.push(url);
                } else if let Some(name) = stand_in {
                    argv.push(name.display().to_string());
                } else if eval_source.is_none() {
                    argv.push(
                        std::path::absolute(&file_to_run)
                            .unwrap_or_else(|_| file_to_run.clone())
                            .display()
                            .to_string(),
                    );
                }
                argv.extend(script_args);
                vela_node::set_argv(argv);
            }
            let ran = rt.run_compiled(compiled);
            #[cfg(feature = "node")]
            {
                vela_node::sqlite::end(ran.is_ok());
                if let Err(error) = &ran {
                    report_full_heap(&rt, error);
                }
            }
            match ran {
                Ok(_) => Ok(rt.exit_code().unwrap_or(0)),
                Err(error) if error.downcast_ref::<vela::RunError>().and_then(vela::RunError::exit_code).is_none() => {
                    if let Some(code) = rt.exit_code() {
                        report_failure(&error, code, style);
                        Ok(code)
                    } else {
                        Err(error)
                    }
                }
                Err(error) => Err(error),
            }
        }
        Err(err) => Err(err),
    };
    result
}

/// Turns Node's permission model on when `flags` ask for it. As in Node the program may read `entry`
/// and what `--require` names; no entry (`None`) is code from the command line or a REPL, and an
/// empty one the working folder.
#[cfg(feature = "node")]
fn enable_permissions(flags: &node_args::NodeFlags, require: &[String], entry: Option<&str>) {
    use vela_node::permission::{self, Scope};
    if flags.permission.is_none() && flags.permission_audit.is_none() {
        return;
    }
    let mut read = flags.allow_fs_read.clone();
    if let Some(entry) = entry {
        read.extend(require.iter().cloned());
        read.push(entry.to_owned());
    }
    let granted = [
        (&flags.allow_addons, Scope::Addon),
        (&flags.allow_child_process, Scope::ChildProcess),
        (&flags.allow_ffi, Scope::Ffi),
        (&flags.allow_inspector, Scope::Inspector),
        (&flags.allow_net, Scope::Net),
        (&flags.allow_openssl_store, Scope::OpensslStore),
        (&flags.allow_wasi, Scope::Wasi),
        (&flags.allow_worker, Scope::WorkerThreads),
    ];
    permission::enable(permission::Options {
        audit: flags.permission_audit.is_some(),
        read,
        write: flags.allow_fs_write.clone(),
        granted: granted.into_iter().filter(|(flag, _)| flag.is_some()).map(|(_, scope)| scope).collect(),
        // A worker's is the one to the thread that made it, not one of its process.
        channel: if in_worker() { vela_node::told("__VELA_CHANNEL_FD") } else { std::env::var("NODE_CHANNEL_FD").ok() }
            .and_then(|fd| fd.parse().ok()),
    });
    vela_front::guard_files(permission::may_load);
}

/// `-A`, `-W` and `-D` in the order given: a later one overrides an earlier one, as in
/// rustc.
fn lint_settings(matches: &clap::ArgMatches) -> LintConfig {
    let mut config = LintConfig::new();
    let Some((_, matches)) = matches.subcommand() else {
        return config;
    };
    let mut settings = Vec::new();
    for (id, level) in [
        ("allow", Level::Allow),
        ("warn", Level::Warn),
        ("deny", Level::Deny),
    ] {
        let Ok(Some(values)) = matches.try_get_many::<Selector>(id) else {
            continue;
        };
        let Some(indices) = matches.indices_of(id) else {
            continue;
        };
        settings.extend(
            values
                .copied()
                .zip(indices)
                .map(|(selector, at)| (at, selector, level)),
        );
    }
    settings.sort_by_key(|&(at, ..)| at);
    for (_, selector, level) in settings {
        config.set(selector, level);
    }
    config
}

/// Preserve the original spelling of Node options, excluding the file,
/// script arguments and compiler-only switches such as --no-types.
#[cfg(feature = "node")]
fn run_exec_argv(invocation: &[String]) -> Vec<String> {
    let mut parser = Runtime::augment_args(node_args::loader_options());
    let mut options = Vec::new();
    let mut args = invocation.iter().take_while(|s| s.as_str() != "--").peekable();
    while let Some(arg) = args.next() {
        if !arg.starts_with('-') {
            continue;
        }
        if parser.try_get_matches_from_mut([arg]).is_ok() {
            options.push(arg.clone());
        } else if let Some(&value) = args.peek()
            && parser.try_get_matches_from_mut([arg, value]).is_ok()
        {
            options.extend([arg.clone(), value.clone()]);
            args.next();
        }
    }
    options
}

fn run(
    command: Command,
    lints: LintConfig,
    style: Style,
    invocation: &[String],
    env_options: &[String],
) -> Result<i32, Error> {
    #[cfg(feature = "node")]
    let mut expose_internals = false;
    #[cfg(feature = "node")]
    let mut gates = vela::Gates::default();
    #[cfg(feature = "node")]
    let mut no_require_module = false;
    let mut hooks = false;
    let mut heap_size = None;
    let mut steps = None;
    let mut preloads = (Vec::new(), Vec::new());
    let (compile, action) = match command {
        Command::X { args } => return package::binary(&args[0], &args[1..]),
        Command::Repl => {
            #[cfg(feature = "node")]
            let preloads = {
                let mut parser = Runtime::augment_args(node_args::loader_options());
                let runtime = Runtime::from_arg_matches(&parser.try_get_matches_from_mut(env_options)?)?;
                vela_node::set_node_flags(runtime.values());
                enable_permissions(&runtime.flags, &runtime.require, None);
                (runtime.require, runtime.import)
            };
            #[cfg(not(feature = "node"))]
            let preloads = (Vec::new(), Vec::new());
            return repl::run(style, &preloads);
        }
        Command::Run { compile, max_steps, runtime, args } => {
            if runtime.check {
                return check_syntax(Some(compile.file), None);
            }
            #[cfg(feature = "node")]
            {
                if runtime.conflicts() {
                    return Ok(9);
                }
                expose_internals = runtime.flags.expose_internals.is_some();
                gates = runtime.flags.gates();
                no_require_module = runtime.flags.refuses_required_modules();
                hooks = !runtime.flags.experimental_loader.is_empty();
                vela_node::set_node_flags([runtime.values(), compile.loader.values()].concat());
                vela_node::set_exec_argv(run_exec_argv(invocation), None);
                enable_permissions(&runtime.flags, &runtime.require, Some(&compile.file.display().to_string()));
            }
            heap_size = runtime.heap();
            steps = max_steps;
            preloads = (runtime.require, runtime.import);
            (compile, Action::Run(args))
        }
        #[cfg(feature = "node")]
        Command::Build(program) => {
            let options = match program.node_options() {
                Some(options) => node_args::env_arguments(options, direct_parser)?,
                None => Vec::new(),
            };
            return sea::program::compile(&program, options, style);
        }
        #[cfg(feature = "node")]
        Command::NativeModule { asked } => return native::module(&asked, style),
        #[cfg(feature = "node")]
        Command::LibraryModule { asked } => return bare::module(&asked, style),
        #[cfg(feature = "node")]
        Command::BareExecutable { asked } => return bare::executable(&asked, style),
        Command::Dump { form, compile } => (compile, Action::Dump(form)),
        Command::RunIr { file, entry } => {
            let rt = Rt::new();
            let module = vela_ir::text::parse(&std::fs::read_to_string(file)?)?;
            print_result(rt.run_ir(module, &entry)?);
            return Ok(0);
        }
        Command::Lints => {
            print_lints();
            return Ok(0);
        }
        Command::Completions { shell } => {
            clap_complete::generate(shell, &mut Cli::command(), "vela", &mut std::io::stdout());
            return Ok(0);
        }
    };
    let mut rt = Rt::new();
    // As `node` runs: no step budget unless asked for (embedders keep `Limits`' default).
    rt.set_limits(runtime_limits(heap_size, steps));
    if compile.no_types {
        rt.set_options(Options {
            use_type_evidence: false,
        });
    }
    rt.set_lints(lints);
    let mut target = TargetConfig::new();
    if let Some(range) = &compile.node {
        target.node(range).map_err(|message| format!("--node: {message}"))?;
    }
    if let Some(range) = &compile.typescript {
        target.typescript(range).map_err(|message| format!("--typescript: {message}"))?;
    }
    rt.set_target(target);
    rt.set_loader(vela::LoaderConfig {
        #[cfg(feature = "node")]
        on_load: watch::reporter().or_else(vela_node::dependency_reporter),
        require: preloads.0,
        import: preloads.1,
        #[cfg(feature = "node")]
        hooks,
        conditions: compile.loader.conditions,
        package_map: compile.loader.package_map,
        #[cfg(feature = "node")]
        no_require_module,
        #[cfg(feature = "node")]
        no_addons: compile.loader.no_addons || vela_node::permission::refuses_addons(),
        #[cfg(not(feature = "node"))]
        no_addons: compile.loader.no_addons,
        #[cfg(feature = "node")]
        expose_internals,
        #[cfg(feature = "node")]
        gates,
        preserve_symlinks: compile.loader.preserve_symlinks,
        preserve_symlinks_main: compile.loader.preserve_symlinks_main,
        ..Default::default()
    });
    if matches!(action, Action::Run(_)) {
        keep_code(&mut rt, Some(&compile.file));
    }
    #[cfg(feature = "jit")]
    if matches!(action, Action::Dump(Form::Native)) {
        let graph = rt.graph(&std::path::absolute(&compile.file)?, &[])?;
        for problem in &graph.problems {
            eprintln!("{}\n", vela::diagnostic::render(&**problem, style));
        }
        print!("{}", left_out(&rt.left_out(&graph)?));
        return Ok(0);
    }
    let compiled = match action {
        Action::Run(_) => rt.compile_to_run(&compile.file),
        Action::Dump(_) => rt.compile(&compile.file),
    };
    for diagnostic in rt.take_diagnostics() {
        eprintln!("{}\n", vela::diagnostic::render_lint(&diagnostic, style));
    }
    let compiled = compiled?;
    match action {
        Action::Run(args) => {
            // Node's `process.argv`: the program, then the entry file's absolute path.
            #[cfg(feature = "node")]
            vela_node::set_argv(vec![
                std::env::current_exe().map(|path| path.display().to_string()).unwrap_or_default(),
                std::path::absolute(&compile.file).unwrap_or_else(|_| compile.file.clone()).display().to_string(),
            ].into_iter().chain(args).collect());
            let print_value = !compiled.entry_commonjs;
            let ran = rt.run_compiled(compiled);
            #[cfg(feature = "node")]
            {
                vela_node::sqlite::end(ran.is_ok());
                if let Err(error) = &ran {
                    report_full_heap(&rt, error);
                }
            }
            match ran {
                Ok(result) if print_value => print_result(result),
                Ok(_) => {}
                // A throw nothing caught, after Node's 'exit': with the code it left.
                Err(error) if error.downcast_ref::<vela::RunError>().and_then(vela::RunError::exit_code).is_none() => {
                    let Some(code) = rt.exit_code() else {
                        return Err(error);
                    };
                    report_failure(&error, code, style);
                    return Ok(code);
                }
                Err(error) => return Err(error),
            }
            // What Node's 'exit' left in `process.exitCode`.
            return Ok(rt.exit_code().unwrap_or(0));
        }
        Action::Dump(Form::Ir) => print!("{}", vela_ir::text::print(&compiled.into_module())),
        Action::Dump(Form::Bytecode) => print!("{}", vela::Program::new(compiled.into_module())?.disassemble()),
        #[cfg(feature = "jit")]
        Action::Dump(Form::Native) => unreachable!("it is done before"),
    }
    Ok(0)
}

/// What `vela dump native` prints: each of the program's functions with something that has no machine code, and
/// under it the instructions that do, with the lines they are on. Of Vela's own library, how many.
#[cfg(feature = "jit")]
pub(crate) fn left_out(vela::ProgramLeftOut { functions, library, asked }: &vela::ProgramLeftOut) -> String {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fmt::Write;
    let mut text = String::new();
    for left in functions {
        let file = left.place.as_ref().map(|(file, ..)| file.strip_prefix("file://").unwrap_or(file)).unwrap_or_default();
        // What an instruction was made for, and not written as, has no line.
        let mut lines = BTreeMap::<&str, BTreeSet<u32>>::new();
        for (instruction, place) in &left.instructions {
            lines.entry(instruction).or_default().extend(place.map(|(line, _)| line).filter(|&line| line > 0));
        }
        let name = if left.function.is_empty() { "(no name)" } else { &left.function };
        let _ = write!(text, "{name} {file}");
        let _ = match lines.values().flatten().min() {
            Some(line) => writeln!(text, ":{line}"),
            None => writeln!(text),
        };
        for (instruction, lines) in lines {
            let lines: Vec<String> = lines.iter().map(u32::to_string).collect();
            let _ = writeln!(text, "  {instruction}{}{}", if lines.is_empty() { "" } else { " on " }, lines.join(", "));
        }
    }
    if text.is_empty() {
        text.push_str("There is machine code for all of the program's functions.\n");
    }
    if *library > 0 {
        let _ = writeln!(text, "And {library} functions of Vela's own library that it can reach have no machine code for all they do.");
        // What keeps the rest of the library out of it cannot be told then.
        if let Some(why) = asked.unknown.iter().find(|unknown| !unknown.reason.globals_only()) {
            let _ = writeln!(text, "It can reach any module of it, by {} at {}:{}:{}.", why.reason, why.file.display(), why.line, why.column);
        }
    }
    text
}

enum Action {
    Run(Vec<String>),
    Dump(Form),
}

/// The lints and groups, as `rustc -W help` lists them.
fn print_lints() {
    let width = Selector::all()
        .iter()
        .map(|s| s.name().len())
        .max()
        .unwrap_or(0);
    println!("Lints, with their default level:\n");
    for &lint in Lint::ALL {
        let mut notes = Vec::new();
        if let Some(flag) = lint.tsconfig() {
            notes.push(format!("tsconfig: {flag}"));
        }
        if lint.typescript_only() {
            notes.push(".ts only".into());
        }
        let notes = if notes.is_empty() {
            String::new()
        } else {
            format!(" ({})", notes.join(", "))
        };
        println!(
            "  {:width$}  {:5}  {}{notes}",
            lint.name(),
            lint.default_level().name(),
            lint.description(),
        );
    }
    println!("\nGroups:\n");
    for selector in Selector::all() {
        if let Selector::Group(group) = selector {
            let members: Vec<&str> = match group {
                vela::lint::Group::All | vela::lint::Group::Warnings => Vec::new(),
                _ => group.lints().map(Lint::name).collect(),
            };
            let members = if members.is_empty() {
                String::new()
            } else {
                format!(": {}", members.join(", "))
            };
            println!(
                "  {:width$}  {}{members}",
                group.name(),
                group.description()
            );
        }
    }
}

fn print_result(result: Value) {
    if result != Value::Undefined {
        println!("{}", String::from_utf16_lossy(&result.to_utf16()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "node")]
    #[test]
    fn suite_flags_cannot_start_a_supervisor_or_skip_execution() {
        let mut parser = node_args::runtime_options();
        for arg in ["--watch", "--watch-path=.", "--check", "--import=./pre.mjs"] {
            assert!(parser.try_get_matches_from_mut([arg]).is_err());
        }
        assert!(parser.try_get_matches_from_mut(["--no-warnings"]).is_ok());
    }

    #[test]
    fn commands_without_lint_flags_do_not_panic() {
        for args in [
            vec!["vela", "run-ir", "program.vir"],
            vec!["vela", "lints"],
            vec!["vela", "repl"],
            vec!["vela", "completions", "zsh"],
        ] {
            let matches = Cli::command().try_get_matches_from(args).unwrap();
            lint_settings(&matches);
        }
    }
}
