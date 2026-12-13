use super::syntax::{KEYWORDS, ident, paint, scan};
use std::io::{self, Read, Write};
use std::process::{Command, Stdio};
use vela::session::Session;
use vela_front::lint::repl::ImportCompletions;

pub enum Input {
    Line(String),
    Exit,
}

#[derive(Default)]
pub struct Editor {
    history: Vec<String>,
    file: Option<std::path::PathBuf>,
}

const HISTORY_SIZE: usize = 1000;
const INDENT: &str = "  ";

impl Editor {
    /// History kept across sessions, as Node's REPL keeps it: `VELA_REPL_HISTORY` names
    /// the file (empty turns it off), else `~/.vela_repl_history`.
    pub fn load() -> Self {
        let file = match std::env::var_os("VELA_REPL_HISTORY") {
            Some(path) if path.is_empty() => None,
            Some(path) => Some(path.into()),
            None => std::env::var_os("HOME").map(|home| std::path::Path::new(&home).join(".vela_repl_history")),
        };
        let mut history: Vec<String> = file
            .as_ref()
            .and_then(|file| std::fs::read_to_string(file).ok())
            .map(|text| text.lines().filter(|line| !line.is_empty()).map(String::from).collect())
            .unwrap_or_default();
        let excess = history.len().saturating_sub(HISTORY_SIZE);
        history.drain(..excess);
        Self { history, file }
    }

    fn remember(&mut self, line: &str) {
        if line.trim().is_empty() || self.history.last().is_some_and(|last| last == line) {
            return;
        }
        self.history.push(line.to_owned());
        let Some(file) = &self.file else { return };
        // Rewrite now and then so the file stays near HISTORY_SIZE lines.
        if self.history.len() > HISTORY_SIZE + HISTORY_SIZE / 4 {
            let excess = self.history.len() - HISTORY_SIZE;
            self.history.drain(..excess);
            let _ = std::fs::write(file, self.history.join("\n") + "\n");
        } else if let Ok(mut out) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
            let _ = writeln!(out, "{line}");
        }
    }
}

/// Restore the user's exact terminal settings before executing any JS.
struct Terminal(String);

fn stty(args: &[&str]) -> io::Result<String> {
    let output = Command::new("stty").args(args).stdin(Stdio::inherit()).output()?;
    if !output.status.success() {
        return Err(io::Error::other(String::from_utf8_lossy(&output.stderr)));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = stty(&[&self.0]);
    }
}

pub(super) struct Suggestions {
    pub(super) start: usize,
    pub(super) names: Vec<String>,
    pub(super) popup: bool,
}

fn suggestions(
    imports: &mut ImportCompletions,
    session: &Session,
    source: &str,
    before: &str,
    after: &str,
) -> Suggestions {
    use super::syntax::{Context, context};
    let full;
    let input = if source.is_empty() {
        before
    } else {
        full = format!("{source}{before}");
        &full
    };
    match context(input) {
        Context::Specifier {
            quote,
            prefix,
            require,
        } if prefix.len() <= before.len() => {
            return super::imports::complete(imports, before, quote, prefix, require);
        }
        Context::Literal | Context::Specifier { .. } => {
            return Suggestions {
                start: before.len(),
                names: vec![],
                popup: false,
            };
        }
        Context::Code => {}
    }
    if after.is_empty() && input.trim() == "import" && before.ends_with(char::is_whitespace) {
        return Suggestions {
            start: before.len(),
            names: imports
                .installed()
                .iter()
                .map(|name| format!("\"{name}\""))
                .collect(),
            popup: true,
        };
    }
    let prefix = before.rsplit(|c| !ident(c)).next().unwrap();
    let start = before.len() - prefix.len();
    let left = &input[..input.len() - prefix.len()];
    let member = left.strip_suffix('.');
    if member.is_none()
        && !after.starts_with(ident)
        && after.contains('}')
        && input.contains("import")
        && let Some(mut names) = imports.named_imports(left, after)
    {
        names.retain(|name| {
            name.starts_with(prefix)
                && name.chars().all(ident)
                && !name.starts_with(|c: char| c.is_ascii_digit())
        });
        return Suggestions {
            start,
            names,
            popup: true,
        };
    }
    let mut names = if let Some(object) = member {
        if object.trim().is_empty() {
            ["help", "clear", "exit"].into_iter().map(String::from).collect()
        } else {
            let receiver = if object.ends_with('?') { left } else { object };
            super::syntax::receiver(receiver).map_or_else(Vec::new, |path| {
                session.names(&path.iter().map(String::as_str).collect::<Vec<_>>())
            })
        }
    } else if prefix.is_empty() {
        vec![]
    } else {
        let mut names = session.names(&[]);
        names.extend(KEYWORDS.split_whitespace().map(String::from));
        names
    };
    names.retain(|s| {
        s.starts_with(prefix)
            && !s.is_empty()
            && !s.starts_with(|c: char| c.is_ascii_digit())
            && s.chars().all(ident)
    });
    names.sort();
    names.dedup();
    let popup =
        member.is_some_and(|obj| !obj.trim().is_empty()) && names.first().is_some_and(|name| name != prefix);
    Suggestions { start, names, popup }
}

// Reserve a few rows below the input. Rotating the selection brings even
// entries beyond the visible window into view.
fn menu_rows(names: &[String], selected: usize, width: usize, limit: usize) -> Vec<String> {
    let mut rows = vec![];
    let mut row = String::new();
    for (i, name) in names.iter().cycle().skip(selected).take(names.len()).enumerate() {
        let marker = if i == 0 { "› " } else { "  " };
        if !row.is_empty() && row.chars().count() + 2 + name.chars().count() > width {
            rows.push(std::mem::take(&mut row));
            if rows.len() == limit {
                return rows;
            }
        }
        row.push_str(marker);
        row.extend(name.chars().take(width.saturating_sub(2)));
    }
    if !row.is_empty() {
        rows.push(row);
    }
    rows
}

#[derive(Default)]
struct CallHint {
    callee: String,
    signature: Option<String>,
}

impl CallHint {
    fn get(&mut self, session: &Session, source: &str, before: &str) -> Option<String> {
        if !before.contains('(') && !source.contains('(') {
            return None;
        }
        let text = format!("{source}{before}");
        let callee = super::syntax::callee(&text)?;
        if self.callee != callee {
            self.callee = callee.to_owned();
            self.signature = super::syntax::receiver(callee)
                .and_then(|path| session.signature(&path.iter().map(String::as_str).collect::<Vec<_>>()));
        }
        self.signature.clone()
    }
}

fn read_char(input: &mut impl Read) -> io::Result<char> {
    let mut bytes = [0; 4];
    input.read_exact(&mut bytes[..1])?;
    let n = bytes[0].leading_ones().clamp(1, 4) as usize;
    input.read_exact(&mut bytes[1..n])?;
    Ok(std::str::from_utf8(&bytes[..n])
        .unwrap_or("�")
        .chars()
        .next()
        .unwrap())
}

impl Editor {
    pub fn line(&mut self, session: &Session, source: &mut String, color: bool) -> io::Result<Input> {
        let _terminal = Terminal(stty(&["-g"])?);
        let size = stty(&["size"])?;
        let mut dimensions = size.split_whitespace().filter_map(|n| n.parse::<usize>().ok());
        let height = dimensions.next().filter(|&n| n > 0).unwrap_or(24);
        let width = dimensions.next().filter(|&n| n > 8).unwrap_or(80);
        let max_rows = height.saturating_sub(1).clamp(1, 5);
        stty(&[
            "-echo", "-icanon", "-isig", "-iexten", "-ixon", "min", "1", "time", "0",
        ])?;
        let mut input = io::stdin().lock();
        let mut out = io::stdout().lock();
        let mut interrupted = false;
        // A continuation line starts indented to its open brackets.
        let mut line = INDENT.repeat(if source.is_empty() { 0 } else { super::syntax::depth(source) });
        let mut cursor = line.len();
        let mut history = self.history.len();
        let mut draft = String::new();
        let mut menu = false;
        let mut selected = 0;
        let mut previous_rows = 1;
        let mut call = CallHint::default();
        let mut imports = ImportCompletions::new(std::env::current_dir()?);
        loop {
            let prompt = if source.is_empty() { "> " } else { "… " };
            let before = &line[..cursor];
            let Suggestions { start, names, popup } =
                suggestions(&mut imports, session, source, before, &line[cursor..]);
            let prefix = &before[start..];
            if selected >= names.len() {
                selected = 0;
            }
            let completion = names.get(selected).map_or("", |s| &s[prefix.len()..]);
            let ghost = if color && cursor == line.len() && (!prefix.is_empty() || popup) {
                completion
            } else {
                ""
            };
            let hint = if popup {
                String::new()
            } else if menu {
                names.join("  ")
            } else if let Some(signature) = call.get(session, source, before) {
                signature
            } else if source.is_empty() && !line.is_empty() {
                #[cfg(feature = "node")]
                let preview = session.preview_display(&line);
                #[cfg(not(feature = "node"))]
                let preview = session.preview(&line).map(|v| super::syntax::display(&v, false));
                preview.unwrap_or_default()
            } else {
                String::new()
            };
            // A one-line viewport leaves the row immediately below for previews.
            let left = before.chars().count().saturating_sub(width - 5);
            let visible: String = line.chars().skip(left).take(width - 3).collect();
            let suffix: String = ghost.chars().take(width - 3 - visible.chars().count()).collect();
            let hint: String = hint
                .chars()
                .take(width - 3)
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect();
            let column = 3 + before.chars().count() - left;
            let rows = if popup && !names.is_empty() {
                menu_rows(&names, selected, width - 3, max_rows)
            } else {
                vec![hint]
            };
            let drawn = previous_rows.max(rows.len());
            write!(
                out,
                "\r\x1b[2K{}{}{}",
                paint(prompt, "1;36", color),
                scan(&visible, color).0,
                paint(&suffix, "90", color)
            )?;
            for i in 0..drawn {
                write!(out, "\n\x1b[2K")?;
                if let Some(row) = rows.get(i) {
                    write!(out, "  {}", paint(row, if popup { "36" } else { "90" }, color))?;
                }
            }
            write!(out, "\x1b[{drawn}A\r\x1b[{column}G")?;
            previous_rows = rows.len();
            out.flush()?;
            let key = read_char(&mut input)?;
            menu = false;
            let shown = selected;
            if key != '\t' {
                selected = 0;
            }
            let second_interrupt = interrupted && key == '\x03';
            interrupted = key == '\x03';
            match key {
                '\n' | '\r' | '\x03' | '\x04' => {
                    for _ in 0..previous_rows {
                        write!(out, "\x1b[B\x1b[2K")?;
                    }
                    write!(
                        out,
                        "\x1b[{previous_rows}A\r\x1b[2K{prompt}{}",
                        scan(&line, color).0
                    )?;
                    previous_rows = 1;
                    if key == '\x03' {
                        writeln!(out, "^C")?;
                        if second_interrupt {
                            return Ok(Input::Exit);
                        }
                        writeln!(out, "Press ^C again or ^D to exit.")?;
                        source.clear();
                        line.clear();
                        cursor = 0;
                        history = self.history.len();
                        draft.clear();
                        continue;
                    }
                    writeln!(out)?;
                    if key == '\x04' {
                        return Ok(Input::Exit);
                    }
                    self.remember(&line);
                    return Ok(Input::Line(line));
                }
                '\t' => {
                    if let Some(first) = names.first() {
                        let common = names.iter().skip(1).fold(first.as_str(), |common, candidate| {
                            let len = common
                                .chars()
                                .zip(candidate.chars())
                                .take_while(|(a, b)| a == b)
                                .map(|(c, _)| c.len_utf8())
                                .sum::<usize>();
                            &common[..len]
                        });
                        if popup && names.len() > 1 && common == prefix {
                            selected = (selected + 1) % names.len();
                            continue;
                        }
                        selected = 0;
                        menu = names.len() > 1;
                        line.replace_range(start..cursor, common);
                        cursor = start + common.len();
                    }
                }
                '\x01' => cursor = 0,
                '\x05' => cursor = line.len(),
                '\x0c' => write!(out, "\x1b[2J\x1b[H")?,
                '\x15' => {
                    line.drain(..cursor);
                    cursor = 0;
                }
                '\x08' | '\x7f' if cursor > 0 => {
                    let prev = before.char_indices().next_back().unwrap().0;
                    line.drain(prev..cursor);
                    cursor = prev;
                }
                '\x1b' => {
                    if read_char(&mut input)? != '[' {
                        continue;
                    }
                    let mut sequence = String::new();
                    loop {
                        let ch = read_char(&mut input)?;
                        sequence.push(ch);
                        if ('@'..='~').contains(&ch) || sequence.len() > 16 {
                            break;
                        }
                    }
                    match sequence.as_str() {
                        // With the menu open, the arrows move through it.
                        "A" | "B" if popup && names.len() > 1 => {
                            selected = if sequence == "A" {
                                (shown + names.len() - 1) % names.len()
                            } else {
                                (shown + 1) % names.len()
                            };
                        }
                        "A" | "B" => {
                            if history == self.history.len() {
                                draft = line.clone();
                            }
                            history = if sequence == "A" {
                                history.saturating_sub(1)
                            } else {
                                (history + 1).min(self.history.len())
                            };
                            line = self.history.get(history).unwrap_or(&draft).clone();
                            cursor = line.len();
                        }
                        "D" => cursor = before.char_indices().next_back().map_or(0, |(i, _)| i),
                        "C" if popup && !completion.is_empty() => {
                            line.insert_str(cursor, completion);
                            cursor += completion.len();
                        }
                        "C" if cursor == line.len() => {
                            line.push_str(ghost);
                            cursor = line.len();
                        }
                        "C" => cursor += line[cursor..].chars().next().unwrap().len_utf8(),
                        "H" => cursor = 0,
                        "F" => cursor = line.len(),
                        "3~" if cursor < line.len() => {
                            line.remove(cursor);
                        }
                        _ => {}
                    }
                }
                c if !c.is_control() => {
                    // A closing bracket typed into the indentation goes back a level.
                    if matches!(c, ')' | ']' | '}') && !line[..cursor].is_empty() && line[..cursor].trim().is_empty() {
                        let back = cursor.min(INDENT.len());
                        line.drain(cursor - back..cursor);
                        cursor -= back;
                    }
                    line.insert(cursor, c);
                    cursor += c.len_utf8();
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn complete_at(session: &Session, source: &str, before: &str, after: &str) -> Suggestions {
        suggestions(
            &mut ImportCompletions::new(std::env::current_dir().unwrap()),
            session,
            source,
            before,
            after,
        )
    }

    fn complete(session: &Session, source: &str, before: &str) -> Suggestions {
        complete_at(session, source, before, "")
    }

    #[cfg(feature = "node")]
    #[test]
    fn named_builtin_imports() {
        let session = Session::new().unwrap();
        let right = " } from 'node:path'";
        let list = complete_at(&session, "", "import { ", right);
        assert!(
            list.popup && list.names.contains(&"join".into()),
            "{:?}",
            list.names
        );
        assert!(list.names.contains(&"basename".into()));
        assert!(!list.names.iter().any(|n| n == "default" || n == "module.exports"));
        let list = complete_at(&session, "import path, { join as j,\n", "  re", right);
        assert_eq!(list.names, ["relative", "resolve"]);
        assert_eq!(list.start, 2);
        let list = complete_at(&session, "", "import { join as j, ", ", sep } from 'node:path'");
        assert!(!list.names.iter().any(|n| n == "join" || n == "sep"));
        assert!(list.names.contains(&"resolve".into()));
        assert!(!complete_at(&session, "", "import { join as ", right).popup);
        assert!(!complete_at(&session, "", "const obj = { ", right).popup);
    }

    #[test]
    fn installed_packages_follow_node_search_paths() {
        let session = Session::new().unwrap();
        let dir = std::env::current_dir()
            .unwrap()
            .join("tests/fixtures/packages/node_modules/plain/lib");
        let mut imports = ImportCompletions::new(dir);
        let mut names = |before| suggestions(&mut imports, &session, "", before, "").names;
        assert!(names("import ").contains(&"\"dual\"".to_owned()));
        let all = names("import '");
        for name in ["dual", "plain", "@scope/pkg", "esm-only", "dep"] {
            assert!(all.iter().any(|s| s == name), "{all:?}");
        }
        assert_eq!(all.iter().filter(|s| *s == "dep").count(), 1);
        assert!(!all.iter().any(|name| name.starts_with('.') || name == "inner"));
        assert_eq!(names("import { scoped } from '@scope/p"), ["@scope/pkg"]);
        assert!(names("await import('du").contains(&"dual".to_owned()));
        assert!(names("require('pla").contains(&"plain".to_owned()));
        assert!(names("console.log('du").is_empty());
    }

    #[test]
    fn completes_public_subpaths_and_relative_files_in_the_same_project() {
        let session = Session::new().unwrap();
        let fixtures = std::env::current_dir().unwrap().join("tests/fixtures");
        let mut imports = ImportCompletions::new(fixtures.join("packages"));
        let mut names = |before| suggestions(&mut imports, &session, "", before, "").names;
        assert_eq!(
            names("import 'dual/"),
            ["dual/fallback", "dual/features/a.js", "dual/package.json"]
        );
        assert_eq!(names("import { feature } from 'dual/fe"), ["dual/features/a.js"]);
        assert_eq!(names("await import('dual/features/"), ["dual/features/a.js"]);
        assert_eq!(names("require('dual/fa"), ["dual/fallback"]);
        assert!(names("import 'dual/features/private/").is_empty());
        assert!(names("import './").contains(&"src/".to_owned()));
        assert_eq!(names("import './src/"), ["pat/", "dep.mjs", "sub.mjs"]);
        assert_eq!(names("require('./src/su"), ["sub.mjs"]);
        assert_eq!(names("await import('../add."), ["add.ts"]);

        let mut imports = ImportCompletions::new(fixtures.join("jsx"));
        let result = suggestions(&mut imports, &session, "", "import \"jsx-test-runtime/", "");
        assert_eq!(
            result.names,
            ["jsx-test-runtime/jsx-dev-runtime", "jsx-test-runtime/jsx-runtime"]
        );
    }

    #[test]
    fn browses_package_files_only_when_exports_are_absent() {
        let session = Session::new().unwrap();
        let dir = std::env::current_dir().unwrap().join("tests/fixtures/packages");
        let mut imports = ImportCompletions::new(dir);
        let mut names = |before| suggestions(&mut imports, &session, "", before, "").names;
        assert_eq!(
            names("import 'plain/"),
            ["plain/lib/", "plain/node_modules/", "plain/package.json"]
        );
        assert_eq!(names("import value from 'plain/li"), ["plain/lib/"]);
        assert_eq!(
            names("await import('plain/lib/"),
            ["plain/lib/extra.js", "plain/lib/index.js"]
        );
        assert_eq!(names("require('plain/lib/ex"), ["plain/lib/extra.js"]);
        assert_eq!(names("import '@scope/pkg/in"), ["@scope/pkg/index.js"]);
        assert!(names("import 'plain/../").is_empty());
        assert!(names("import 'plain/missing/").is_empty());
        assert!(names("import 'sugar/").is_empty());
        assert!(names("import 'broken/").is_empty());
        assert!(names("import 'dual/src/").is_empty());
    }

    #[test]
    fn named_package_imports_use_resolved_entry_points() {
        let session = Session::new().unwrap();
        let dir = std::env::current_dir().unwrap().join("tests/fixtures/packages");
        let mut imports = ImportCompletions::new(dir);
        let mut names = |before: &str, package: &str| {
            suggestions(
                &mut imports,
                &session,
                "",
                before,
                &format!(" }} from '{package}'"),
            )
            .names
        };
        assert_eq!(names("import { ", "esm-only"), ["named"]);
        assert_eq!(names("import { ", "dual"), ["how"]);
        assert_eq!(names("import { ", "dual/features/a.js"), ["feature"]);
        assert!(names("import { ", "dual/features/private/x.js").is_empty());
        assert_eq!(names("import { ", "tspkg"), ["typed"]);
        assert_eq!(names("import { ", "plain"), ["dep", "plain"]);
        assert_eq!(names("import { dep as d, p", "plain"), ["plain"]);
        assert_eq!(names("import { ", "@scope/pkg"), ["scoped"]);
        #[cfg(unix)]
        assert_eq!(names("import { ", "alias"), ["inner", "loads"]);
        assert!(names("import { ", "broken").is_empty());
    }

    #[test]
    fn named_local_imports() {
        let session = Session::new().unwrap();
        let list = complete_at(&session, "", "import { ", " } from './tests/fixtures/add.js'");
        assert_eq!(list.names, ["add", "label"]);
        let list = complete_at(
            &session,
            "",
            "import { ",
            " } from './tests/fixtures/modules/esm/all.mjs'",
        );
        assert_eq!(
            list.names,
            ["Circle", "answer", "count", "counterNs", "increment", "secret"]
        );
    }

    #[test]
    fn member_menus_use_prototypes_without_executing_code() {
        let mut s = Session::new().unwrap();
        s.eval("let hits = 0").unwrap();
        s.eval("const obj = {get risky(){ hits++; return [] }, nested: {amount: 2}}")
            .unwrap();
        s.eval("function effect(){ hits++; return [] }").unwrap();
        for (expr, expected) in [
            ("[].ma", "map"),
            ("'hello'.to", "toUpperCase"),
            ("new Date().get", "getFullYear"),
            ("const x = (42).to", "toFixed"),
            ("console.log([effect()].fi", "filter"),
            ("obj['nested'].am", "amount"),
            ("obj?.nested.am", "amount"),
            ("obj?.ne", "nested"),
        ] {
            let menu = complete(&s, "", expr);
            assert!(
                menu.popup && menu.names.contains(&expected.into()),
                "{expr}: {:?}",
                menu.names
            );
        }
        assert!(complete(&s, "", "obj.risky.").names.is_empty());
        assert!(complete(&s, "", "effect().").names.is_empty());
        assert!(CallHint::default().get(&s, "", "obj.risky(").is_none());
        assert_eq!(s.eval("hits").unwrap(), vela::Value::Number(0.));
    }

    #[test]
    fn function_signatures_follow_innermost_call() {
        let mut s = Session::new().unwrap();
        s.eval("const items = [1, 2]").unwrap();
        s.eval("function add(x: number, y: number): number { return x + y }")
            .unwrap();
        s.eval("const twice = (n: number): number => n * 2").unwrap();
        let mut hint = CallHint::default();
        for (input, expected) in [
            ("add(", "add(x: number, y: number): number"),
            ("add(twice(", "twice(n: number): number"),
            ("add(twice(4), ", "add(x: number, y: number): number"),
            ("'hello'.toUpperCase(", "toUpperCase(): string"),
            ("new Date().getFullYear(", "getFullYear(): number"),
            (
                "[].map(",
                "map<U>(mapper: ArrayCallback<T, U>, thisArg?: unknown): U[]",
            ),
            ("items.slice(", "slice(start?: number, end?: number): T[]"),
            ("Math.abs(", "abs(x: number): number"),
        ] {
            assert_eq!(hint.get(&s, "", input).as_deref(), Some(expected), "{input}");
        }
        assert!(hint.get(&s, "", "add(1, 2)").is_none());
        assert!(hint.get(&s, "", "// add(").is_none());
        assert!(hint.get(&s, "", "'add(").is_none());
    }

    #[cfg(feature = "node")]
    #[test]
    fn imported_signature_preserves_types_and_aliases() {
        let mut s = Session::new().unwrap();
        s.eval("import * as path from 'node:path'").unwrap();
        s.eval("import {join as combine} from 'node:path'").unwrap();
        let mut hint = CallHint::default();
        assert_eq!(
            hint.get(&s, "path.join(\n", "'(' , ").as_deref(),
            Some("join(...args: string[]): string")
        );
        assert_eq!(
            hint.get(&s, "", "combine(").as_deref(),
            Some("combine(...args: string[]): string")
        );
    }

    #[test]
    fn tab_targets_only_the_last_segment() {
        let mut session = Session::new().unwrap();
        session.eval("const items: number[] = [1,2]").unwrap();
        let result = complete(&session, "", "let result = items.ma");
        assert_eq!(result.start, "let result = items.".len());
        assert!(result.names.contains(&"map".into()));
        assert!(complete(&session, "", "'items.ma").names.is_empty());
        assert!(complete(&session, "", "// items.ma").names.is_empty());
        #[cfg(feature = "node")]
        assert_eq!(complete(&session, "", "console.lo").names, ["log"]);
    }

    #[test]
    fn incomplete_input_and_color() {
        assert!(scan("function f(){ // }", false).1);
        assert!(!scan("let a = '{'; /* [ */", false).1);
        let line = "const x: string = 'ok' // note";
        assert_eq!(scan(line, false).0, line);
        let colored = scan(line, true).0;
        for token in ["35mconst", "36mstring", "32m'ok'", "90m// note"] {
            assert!(colored.contains(token));
        }
    }

    #[cfg(feature = "node")]
    #[test]
    fn suggests_public_builtins_only_in_module_strings() {
        let session = Session::new().unwrap();
        for input in [
            "import \"node:",
            "import { join } from 'node:",
            "export * from 'node:",
            "await import( /* here */ 'node:",
            "const x = require(\"node:",
        ] {
            let suggestions = complete(&session, "", input);
            assert_eq!(&input[suggestions.start..], "node:");
            assert!(suggestions.names.contains(&"node:path".to_string()));
            assert!(suggestions.names.contains(&"node:util/types".to_string()));
            assert!(suggestions.names.iter().all(|s| !s.starts_with("node:internal/")));
            assert!(
                suggestions
                    .names
                    .iter()
                    .all(|s| vela_node::SOURCES.iter().any(|(id, _)| *id == s))
            );
        }
        assert_eq!(
            complete(&session, "import { join\n", "} from 'node:pa").names,
            ["node:path"]
        );
        for input in [
            "console.log('node:",
            "// import 'node:",
            "const s = './",
            "import('node:path') + 'node:",
        ] {
            assert!(complete(&session, "", input).names.is_empty(), "{input}");
        }
    }

    #[test]
    fn completes_relative_paths_one_segment_at_a_time() {
        let session = Session::new().unwrap();
        let root = complete(&session, "", "import './");
        assert!(root.names.contains(&"src/".to_string()));
        assert!(root.names.contains(&"Cargo.toml".to_string()));
        let input = "require('./tests/fixtures/modu";
        let folder = complete(&session, "", input);
        assert_eq!(folder.names, ["modules/"]);
        assert_eq!(&input[folder.start..], "modu");
        assert_eq!(
            complete(&session, "", "await import('./tests/fixtures/modules/esm/coun").names,
            ["counter.mjs"]
        );
        assert!(
            complete(&session, "", "import './missing-folder/")
                .names
                .is_empty()
        );
        assert!(
            complete(&session, "", "import '../vela/src/")
                .names
                .contains(&"main.rs".to_string())
        );
        assert!(complete(&session, "", "// import './").names.is_empty());
    }

    #[test]
    fn menu_rotates_and_stays_within_its_viewport() {
        let names = vec!["alpha".into(), "beta".into(), "gamma".into()];
        let rows = menu_rows(&names, 2, 8, 2);
        assert_eq!(rows, ["› gamma", "  alpha"]);
    }
}
