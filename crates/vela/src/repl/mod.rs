mod editor;
mod imports;
mod syntax;

use std::io::{self, IsTerminal, Write};
use syntax::scan;
use vela::{Error, diagnostic::Style, session::Session};

pub fn run(style: Style) -> Result<i32, Error> {
    let tty = io::stdin().is_terminal() && io::stdout().is_terminal();
    let color = tty && std::env::var_os("NO_COLOR").is_none();
    let mut session = Session::new()?;
    let mut editor = editor::Editor::load();
    let mut source = String::new();
    if tty {
        println!("Vela {}   Type .help for commands.", env!("CARGO_PKG_VERSION"));
    }
    loop {
        let mut line = String::new();
        let eof = if tty {
            match editor.line(&session, &mut source, color)? {
                editor::Input::Line(text) => line = text,
                editor::Input::Exit => break,
            }
            false
        } else {
            io::stdin().read_line(&mut line)? == 0
        };
        if source.is_empty() {
            match line.trim() {
                ".exit" => break,
                ".clear" => {
                    session = Session::new()?;
                    continue;
                }
                ".help" => {
                    println!(
                        ".clear   Reset the session\n.exit    Quit Vela\n.help    Show commands\nTab completes names or cycles suggestions. → accepts the highlighted item.\nType . for members or ( after a function for its signature.\n↑/↓ move through suggestions, or recall history (kept in ~/.vela_repl_history).\nCtrl-C cancels input. Press Ctrl-C twice or Ctrl-D to exit."
                    );
                    continue;
                }
                "" if eof => break,
                "" => continue,
                _ => {}
            }
        }
        source.push_str(line.trim_end_matches(['\r', '\n']));
        if !eof
            && (scan(&source, false).1 || source.trim_end().ends_with(['=', '+', '-', '*', '.', ',']))
            && !vela_front::lint::repl::complete_input(&source)
        {
            source.push('\n');
            continue;
        }
        #[cfg(feature = "node")]
        let result = session.eval_display(&source, color);
        #[cfg(not(feature = "node"))]
        let result = session.eval(&source).map(|value| syntax::display(&value, color));
        match result {
            Ok(text) => println!("{text}"),
            Err(error) => {
                if let Some(code) = error
                    .downcast_ref::<vela::RunError>()
                    .and_then(vela::RunError::exit_code)
                {
                    return Ok(code);
                }
                eprintln!("{}", session.render(&error, style));
            }
        }
        io::stdout().flush()?;
        source.clear();
        if eof {
            break;
        }
    }
    Ok(0)
}
