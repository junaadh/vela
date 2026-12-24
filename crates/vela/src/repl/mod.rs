mod editor;
mod imports;
mod input;
mod matching;
mod pairs;
mod search;
mod syntax;

use std::io::{self, IsTerminal, Write};
use std::path::Path;
use std::time::Instant;
use syntax::scan;
use vela::{Error, diagnostic::Style, session::Session};

const COMMANDS: &[(&str, &str)] = &[
    ("clear", "Reset bindings, results and the session saved by .save"),
    ("editor", "Enter a block. Ctrl-D or .end runs it, Ctrl-C cancels"),
    ("exit", "Quit Vela"),
    ("help", "Show commands"),
    (
        "inspect",
        "[expression]  Inspect a value in depth, defaulting to _",
    ),
    ("load", "<file>  Run a JS or TS file in this session"),
    ("save", "<file>  Write successful submissions to a file"),
    ("time", "<expression>  Run once and show elapsed time"),
];

fn help() {
    for (name, description) in COMMANDS {
        println!(".{name:<9} {description}");
    }
    println!(
        "_ holds the last result. _error holds the last uncaught value.
Timers and promises run while you type. Use await to wait for a result.
Tab completes names or cycles suggestions. → accepts the highlighted item.
Type . for members or ( after a function for its signature.
Type annotations suggest types. Names match abbreviations like rdfl for readFile.
The selected suggestion shows its JSDoc summary when available.
↑/↓ move through suggestions, or recall history (kept in ~/.vela_repl_history).
Brackets and quotes close automatically. Backspace removes an empty pair.
Ctrl-R searches history. Repeat for older matches, Enter to run, Tab to edit, Esc to cancel.
Ctrl-C cancels input, running JavaScript or a pending await. Press Ctrl-C twice at the prompt or Ctrl-D to exit."
    );
}

// Saved programs remain readable JS/TS. Preserve submission boundaries on
// reload so a later expression can use the preceding result through _.
const HEADER: &str = "// Vela REPL session\n";
const BETWEEN: &str = "\n; // Vela REPL next submission\n";

fn filename(arg: &str) -> &str {
    for quote in ['\'', '"'] {
        if let Some(name) = arg.strip_prefix(quote).and_then(|s| s.strip_suffix(quote)) {
            return name;
        }
    }
    arg
}

#[derive(Default)]
struct Transcript(Vec<String>);

impl Transcript {
    fn save(&self, file: &Path) -> io::Result<()> {
        std::fs::write(file, format!("{HEADER}{}\n", self.0.join(BETWEEN)))
    }

    fn run(
        &mut self,
        session: &mut Session,
        text: &str,
        path: Option<&Path>,
        color: bool,
        detailed: bool,
    ) -> Result<(), Error> {
        let saved = path.and_then(|_| text.strip_prefix(HEADER));
        let cells = match saved {
            Some(script) => script.trim_end_matches('\n').split(BETWEEN).collect(),
            None => vec![text],
        };
        let count = cells.len();
        for (i, cell) in cells.into_iter().enumerate() {
            // Each saved submission is a TS module even when the transcript
            // has no extension. Resolve its imports from the file's directory.
            let location = path
                .filter(|_| saved.is_some())
                .map(|file| file.with_file_name(format!("<repl-cell-{}>.mts", i + 1)));
            let path = location.as_deref().or(path);
            let last = i + 1 == count;
            #[cfg(feature = "node")]
            let text = if last {
                session.submit(cell, path, color, detailed)?
            } else {
                session.eval_display_at(cell, path, color, detailed)?
            };
            #[cfg(not(feature = "node"))]
            let text = syntax::display_depth(&session.eval_at(cell, path)?, color, detailed);
            if last {
                println!("{text}");
            }
            self.0.push(cell.to_owned());
        }
        Ok(())
    }
}

/// `preloads`: the `--require` and `--import` of NODE_OPTIONS.
pub fn run(style: Style, preloads: &(Vec<String>, Vec<String>)) -> Result<i32, Error> {
    run_session(style, preloads).or_else(|error| {
        match error
            .downcast_ref::<vela::RunError>()
            .and_then(vela::RunError::exit_code)
        {
            Some(code) => Ok(code),
            None => Err(error),
        }
    })
}

fn run_session(style: Style, preloads: &(Vec<String>, Vec<String>)) -> Result<i32, Error> {
    let tty = io::stdin().is_terminal() && io::stdout().is_terminal();
    let color = tty && std::env::var_os("NO_COLOR").is_none();
    let _terminal = tty.then(editor::Terminal::enter).transpose()?;
    let reader = std::rc::Rc::new(input::Reader::new(tty, style));
    let new_session = || -> Result<Session, Error> {
        let mut session = Session::new()?;
        // `void`, so that `_` stays as it was.
        for (call, modules) in [("require", &preloads.0), ("await import", &preloads.1)] {
            for module in modules {
                session.eval(&format!("void {call}({});", serde_json::Value::from(module.as_str())))?;
            }
        }
        if tty {
            let keys = reader.clone();
            session.set_interrupt_check(move || keys.interrupted());
            let keys = reader.clone();
            session.set_await_interrupt(move |stage| keys.interrupt_await(stage));
        }
        Ok(session)
    };
    let mut session = new_session()?;
    let mut editor = editor::Editor::load();
    let mut transcript = Transcript::default();
    let mut source = String::new();
    let mut editing = false;
    if tty {
        println!("Vela {}   Type .help for commands.", env!("CARGO_PKG_VERSION"));
    }
    loop {
        let line;
        let mut finish = false;
        let eof = if tty {
            match editor.line(&session, &reader, &mut source, color, editing)? {
                editor::Input::Line(text) => line = text,
                editor::Input::Finish(text) => {
                    line = text;
                    finish = true;
                }
                editor::Input::Cancel => {
                    editing = false;
                    source.clear();
                    continue;
                }
                editor::Input::Exit => break,
            }
            false
        } else {
            let Some(text) = reader.next(&session, 0)? else {
                continue;
            };
            line = text;
            line.is_empty()
        };
        let mut path = None;
        let mut timed = false;
        let mut detailed = false;
        if editing {
            if line.trim() == ".end" {
                finish = true;
            } else {
                source.push_str(line.trim_end_matches(['\r', '\n']));
            }
            if !finish && !eof {
                source.push('\n');
                continue;
            }
            editing = false;
            if source.trim().is_empty() {
                source.clear();
                if eof {
                    break;
                }
                continue;
            }
        } else if source.is_empty()
            && line.trim_start().starts_with('.')
            && !line.trim_start()[1..].starts_with(|c: char| c.is_ascii_digit())
        {
            let command = line.trim();
            let (name, arg) = command.split_once(char::is_whitespace).unwrap_or((command, ""));
            let arg = arg.trim();
            match name {
                ".exit" => break,
                ".clear" => {
                    session = new_session()?;
                    transcript = Transcript::default();
                    continue;
                }
                ".help" => {
                    help();
                    continue;
                }
                ".editor" => {
                    editing = true;
                    if tty {
                        println!("Editor mode. Ctrl-D or .end runs the block. Ctrl-C cancels.");
                    }
                    continue;
                }
                ".save" | ".load" if filename(arg).is_empty() => {
                    eprintln!("Usage: {name} <file>");
                    continue;
                }
                ".save" => {
                    let file = Path::new(filename(arg));
                    match transcript.save(file) {
                        Ok(()) => println!("Saved to {}", file.display()),
                        Err(e) => eprintln!("Cannot save {}: {e}", file.display()),
                    }
                    continue;
                }
                ".load" => {
                    let file = Path::new(filename(arg));
                    match std::fs::read_to_string(file) {
                        Ok(text) => {
                            source = text;
                            path = Some(file);
                        }
                        Err(e) => {
                            eprintln!("Cannot load {}: {e}", file.display());
                            continue;
                        }
                    }
                }
                ".time" if arg.is_empty() => {
                    eprintln!("Usage: .time <expression>");
                    continue;
                }
                ".time" => {
                    timed = true;
                    source.push_str(arg);
                }
                ".inspect" => {
                    detailed = true;
                    source.push_str(if arg.is_empty() { "_" } else { arg });
                }
                _ => {
                    eprintln!("Unknown command {name}. Type .help for commands.");
                    continue;
                }
            }
        } else {
            if source.is_empty() && line.trim().is_empty() {
                if eof {
                    break;
                }
                continue;
            }
            source.push_str(line.trim_end_matches(['\r', '\n']));
            if !eof
                && (scan(&source, false).1 || source.trim_end().ends_with(['=', '+', '-', '*', '.', ',']))
                && !vela_front::lint::repl::complete_input(&source)
            {
                source.push('\n');
                continue;
            }
        }

        let start = Instant::now();
        let result = reader.run(|| transcript.run(&mut session, &source, path, color, detailed));
        let elapsed = start.elapsed();
        if let Err(error) = result {
            if matches!(
                error.downcast_ref::<vela::RunError>().map(vela::RunError::inner),
                Some(vela::RunError::Interrupted)
            ) {
                println!("^C");
                source.clear();
                continue;
            }
            if let Some(code) = error
                .downcast_ref::<vela::RunError>()
                .and_then(vela::RunError::exit_code)
            {
                return Ok(code);
            }
            eprintln!("{}", session.render(&error, style));
        }
        if timed {
            println!("Elapsed: {:.3} ms", elapsed.as_secs_f64() * 1000.0);
        }
        io::stdout().flush()?;
        source.clear();
        if eof {
            break;
        }
    }
    Ok(0)
}
