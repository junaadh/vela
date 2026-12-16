//! The `vela` command line.

mod package;
mod repl;

use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand, ValueHint};
use std::path::PathBuf;
use vela::diagnostic::Style;
use vela::lint::{Level, Lint, LintConfig, Selector};
use vela::{Error, Options, Rt, TargetConfig, Value};

/// Runs JavaScript and TypeScript.
#[derive(Parser)]
#[command(name = "vela", version, about, propagate_version = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Start an interactive TypeScript and JavaScript session.
    Repl,
    /// Run a package.json script or compile and run a file.
    Run(Compile),
    /// Run an installed executable from node_modules/.bin.
    #[command(trailing_var_arg = true)]
    X {
        #[arg(required = true, value_name = "BIN_OR_ARG")]
        args: Vec<String>,
    },
    /// Print a file's IR (text form).
    EmitIr(Compile),
    /// Print a file's bytecode.
    Dis(Compile),
    /// Run IR text, from `emit-ir`.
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

/// A source file to compile, and how.
#[derive(Args)]
struct Compile {
    /// A `.js` or `.ts` file.
    #[arg(value_hint = ValueHint::FilePath)]
    file: PathBuf,
    /// Ignore type annotations and inference: run only the generic code.
    #[arg(long)]
    no_types: bool,
    /// Stop after this many steps (calls and loop iterations); no limit unless given.
    #[arg(long, value_name = "STEPS")]
    max_steps: Option<u64>,
    /// Follow this Node release's semantics, the newest the range allows (`22`,
    /// `^24.14`); over `package.json`'s `vela.node`, then `engines.node`.
    #[arg(long, value_name = "RANGE")]
    node: Option<String>,
    /// Follow this TypeScript release's semantics; over `package.json`'s
    /// `vela.typescript`, then its `typescript` dependency.
    #[arg(long, value_name = "RANGE")]
    typescript: Option<String>,
    /// Another condition for packages' `exports` and `imports`, as Node's `--conditions`.
    #[arg(short = 'C', long = "conditions", value_name = "CONDITION")]
    conditions: Vec<String>,
    /// Know modules by the path they were found at, not the file a symbolic link leads
    /// to (Node's `--preserve-symlinks`).
    #[arg(long)]
    preserve_symlinks: bool,
    /// The same for the entry file (Node's `--preserve-symlinks-main`).
    #[arg(long)]
    preserve_symlinks_main: bool,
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
}

fn is_vela_subcommand(arg: &str) -> bool {
    matches!(
        arg,
        "repl" | "run" | "x" | "emit-ir" | "dis" | "run-ir" | "lints" | "completions" | "help"
            | "-h" | "--help" | "-V" | "--version"
    )
}

fn exit_from_result(res: Result<i32, Error>, style: Style) -> std::process::ExitCode {
    match res {
        // As Node's exit codes: the low byte.
        Ok(code) => std::process::ExitCode::from(code as u8),
        // `process.exit(code)`: what it says is not an error.
        Err(error) if let Some(code) = error.downcast_ref::<vela::RunError>().and_then(vela::RunError::exit_code) => {
            std::process::ExitCode::from(code as u8)
        }
        Err(error) => {
            eprintln!("{}", vela::diagnostic::render(error.as_ref(), style));
            // Node's code for a main module still awaiting at its top level.
            let unsettled = matches!(
                error.downcast_ref::<vela::RunError>(),
                Some(vela::RunError::Fault(vela::Fault::UnsettledTopLevelAwait))
            );
            if unsettled { std::process::ExitCode::from(13) } else { std::process::ExitCode::FAILURE }
        }
    }
}

fn main() -> std::process::ExitCode {
    use std::io::IsTerminal;
    let style = Style {
        color: std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none(),
    };
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let explicit = raw_args.first().is_some_and(|arg| arg == "run");
    let invocation = &raw_args[usize::from(explicit)..];
    if let [name, args @ ..] = invocation
        && (explicit || !is_vela_subcommand(name))
    {
        match package::script(name, args, explicit) {
            Ok(None) => {}
            Ok(Some(code)) => return exit_from_result(Ok(code), style),
            Err(error) => return exit_from_result(Err(error), style),
        }
    }
    if let Some(first) = raw_args.first()
        && !is_vela_subcommand(first)
    {
        return exit_from_result(run_node_compat(&raw_args, style), style);
    }
    let matches = Cli::command().get_matches();
    let lints = lint_settings(&matches);
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(error) => error.exit(),
    };
    exit_from_result(run(cli, lints, style), style)
}

fn run_node_compat(args: &[String], style: Style) -> Result<i32, Error> {
    let mut eval_code: Option<String> = None;
    let mut print_eval = false;
    let mut input_type: Option<String> = None;
    let mut preloads: Vec<String> = Vec::new();
    let mut conditions: Vec<String> = Vec::new();
    let mut no_addons = false;
    let mut preserve_symlinks = false;
    let mut preserve_symlinks_main = false;
    let mut entry_file: Option<PathBuf> = None;
    let mut script_args: Vec<String> = Vec::new();
    // Where Vela's own options end: `process.execArgv` is the arguments before it.
    let mut own = args.len();

    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "--" {
            own = i;
            i += 1;
            if entry_file.is_none() && eval_code.is_none() && i < args.len() {
                entry_file = Some(PathBuf::from(&args[i]));
                i += 1;
            }
            script_args.extend(args[i..].iter().cloned());
            break;
        }
        if arg == "-v" {
            println!("v26.12.1");
            return Ok(0);
        }
        if arg == "-e" || arg == "--eval" {
            i += 1;
            let code = args.get(i).ok_or_else(|| format!("{arg} requires an argument"))?;
            eval_code = Some(code.clone());
            i += 1;
            continue;
        }
        if let Some(code) = arg.strip_prefix("--eval=") {
            eval_code = Some(code.to_string());
            i += 1;
            continue;
        }
        if arg == "-p" || arg == "--print" {
            i += 1;
            let code = args.get(i).ok_or_else(|| format!("{arg} requires an argument"))?;
            eval_code = Some(code.clone());
            print_eval = true;
            i += 1;
            continue;
        }
        if let Some(code) = arg.strip_prefix("--print=") {
            eval_code = Some(code.to_string());
            print_eval = true;
            i += 1;
            continue;
        }
        if arg == "-r" || arg == "--require" {
            i += 1;
            let req = args.get(i).ok_or_else(|| format!("{arg} requires an argument"))?;
            preloads.push(req.clone());
            i += 1;
            continue;
        }
        if let Some(req) = arg.strip_prefix("--require=") {
            preloads.push(req.to_string());
            i += 1;
            continue;
        }
        if arg == "-C" || arg == "--conditions" {
            i += 1;
            if let Some(c) = args.get(i) {
                conditions.push(c.clone());
            }
            i += 1;
            continue;
        }
        if let Some(c) = arg.strip_prefix("--conditions=") {
            conditions.push(c.to_string());
            i += 1;
            continue;
        }
        if arg == "--input-type" {
            i += 1;
            if let Some(t) = args.get(i) {
                input_type = Some(t.clone());
            }
            i += 1;
            continue;
        }
        if let Some(t) = arg.strip_prefix("--input-type=") {
            input_type = Some(t.to_string());
            i += 1;
            continue;
        }
        if arg == "--no-addons" {
            no_addons = true;
            i += 1;
            continue;
        }
        if arg == "--preserve-symlinks" {
            preserve_symlinks = true;
            i += 1;
            continue;
        }
        if arg == "--preserve-symlinks-main" {
            preserve_symlinks_main = true;
            i += 1;
            continue;
        }
        if arg.starts_with('-') {
            // Skip common Node boolean/value flags that Vela doesn't reject.
            i += 1;
            continue;
        }
        own = i;
        if eval_code.is_some() {
            script_args.extend(args[i..].iter().cloned());
            break;
        }
        entry_file = Some(PathBuf::from(arg));
        script_args.extend(args[i + 1..].iter().cloned());
        break;
    }

    #[cfg(feature = "node")]
    vela_node::set_exec_argv(args[..own].to_vec(), eval_code.clone());
    let mut temp_file: Option<PathBuf> = None;
    let file_to_run = if let Some(code) = eval_code {
        let ext = if input_type.as_deref() == Some("module") { "mjs" } else { "cjs" };
        let path = std::env::temp_dir().join(format!(
            "vela-eval-{}-{}.{ext}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let mut full_code = String::new();
        for preload in &preloads {
            full_code.push_str(&format!("require({preload:?});\n"));
        }
        if print_eval && !code.contains(';') && !code.contains('\n') {
            full_code.push_str(&format!("console.log(({code}));\n"));
            print_eval = false;
        } else {
            full_code.push_str(&code);
        }
        std::fs::write(&path, full_code)?;
        temp_file = Some(path.clone());
        path
    } else if let Some(file) = entry_file {
        file
    } else {
        return repl::run(style);
    };

    let mut rt = Rt::new();
    rt.set_limits(vela::Limits {
        steps: u64::MAX,
        ..vela::Limits::default()
    });
    let mut lints = LintConfig::new();
    lints.set(Selector::Group(vela::lint::Group::All), Level::Allow);
    rt.set_lints(lints);
    rt.set_target(TargetConfig::new());
    rt.set_loader(vela::LoaderConfig {
        conditions,
        no_addons,
        preserve_symlinks,
        preserve_symlinks_main,
        ..Default::default()
    });
    let compiled = rt.compile(&file_to_run);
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
                if temp_file.is_none() {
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
            match rt.run_program(&rt.link(compiled)?, vela_front::ENTRY) {
                Ok(val) => {
                    if print_eval {
                        print_result(val);
                    }
                    Ok(rt.exit_code().unwrap_or(0))
                }
                Err(error) if error.downcast_ref::<vela::RunError>().and_then(vela::RunError::exit_code).is_none() => {
                    if let Some(code) = rt.exit_code() {
                        eprintln!("{}", vela::diagnostic::render(error.as_ref(), style));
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
    if let Some(tmp) = temp_file {
        let _ = std::fs::remove_file(tmp);
    }
    result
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

fn run(cli: Cli, lints: LintConfig, style: Style) -> Result<i32, Error> {
    let (compile, action) = match cli.command {
        Command::X { args } => return package::binary(&args[0], &args[1..]),
        Command::Repl => return repl::run(style),
        Command::Run(compile) => (compile, Action::Run),
        Command::EmitIr(compile) => (compile, Action::EmitIr),
        Command::Dis(compile) => (compile, Action::Dis),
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
    rt.set_limits(vela::Limits {
        steps: compile.max_steps.unwrap_or(u64::MAX),
        ..vela::Limits::default()
    });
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
        conditions: compile.conditions.clone(),
        preserve_symlinks: compile.preserve_symlinks,
        preserve_symlinks_main: compile.preserve_symlinks_main,
        ..Default::default()
    });
    let compiled = rt.compile(&compile.file);
    for diagnostic in rt.take_diagnostics() {
        eprintln!("{}\n", vela::diagnostic::render_lint(&diagnostic, style));
    }
    let compiled = compiled?;
    match action {
        Action::Run => {
            // Node's `process.argv`: the program, then the entry file's absolute path.
            #[cfg(feature = "node")]
            vela_node::set_argv(vec![
                std::env::current_exe().map(|path| path.display().to_string()).unwrap_or_default(),
                std::path::absolute(&compile.file).unwrap_or_else(|_| compile.file.clone()).display().to_string(),
            ]);
            match rt.run_program(&rt.link(compiled)?, vela_front::ENTRY) {
                Ok(result) => print_result(result),
                // A throw nothing caught, after Node's 'exit': with the code it left.
                Err(error) if error.downcast_ref::<vela::RunError>().and_then(vela::RunError::exit_code).is_none() => {
                    let Some(code) = rt.exit_code() else {
                        return Err(error);
                    };
                    eprintln!("{}", vela::diagnostic::render(error.as_ref(), style));
                    return Ok(code);
                }
                Err(error) => return Err(error),
            }
            // What Node's 'exit' left in `process.exitCode`.
            return Ok(rt.exit_code().unwrap_or(0));
        }
        Action::EmitIr => print!("{}", vela_ir::text::print(&compiled.into_module())),
        Action::Dis => print!("{}", vela::Program::new(compiled.into_module())?.disassemble()),
    }
    Ok(0)
}

enum Action {
    Run,
    EmitIr,
    Dis,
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
