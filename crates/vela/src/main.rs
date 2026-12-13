//! The `vela` command line.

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
    /// Compile and run a file; prints the value of its last expression statement.
    Run(Compile),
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

fn main() -> std::process::ExitCode {
    use std::io::IsTerminal;
    let style = Style {
        color: std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none(),
    };
    let matches = Cli::command().get_matches();
    let lints = lint_settings(&matches);
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(error) => error.exit(),
    };
    match run(cli, lints, style) {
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
                Some(vela::RunError::InvalidOperation(vela::UNSETTLED_TOP_LEVEL_AWAIT))
            );
            if unsettled { std::process::ExitCode::from(13) } else { std::process::ExitCode::FAILURE }
        }
    }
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
    let mut rt = Rt::new();
    let (compile, action) = match cli.command {
        Command::Repl => return repl::run(style),
        Command::Run(compile) => (compile, Action::Run),
        Command::EmitIr(compile) => (compile, Action::EmitIr),
        Command::Dis(compile) => (compile, Action::Dis),
        Command::RunIr { file, entry } => {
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
        hosts: None,
        host_sources: Default::default(),
        prelude_hosts: None,
        host_exports: None,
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
