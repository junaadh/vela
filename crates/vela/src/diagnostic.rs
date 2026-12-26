//! Errors rendered the way rustc renders them: the message, where it happened, the code
//! around it with the spot underlined, and any help. Runtime errors add the JavaScript
//! stack.

use annotate_snippets::{AnnotationKind, Group, Level, Renderer, Snippet};
use std::path::Path;
use vela_front::CompileError;
use vela_vm::{Fault, Report, RunError, StackFrame};

/// How to render.
#[derive(Clone, Copy, Debug, Default)]
pub struct Style {
    /// ANSI colors, for a terminal.
    pub color: bool,
    pub errors: Errors,
    /// Node's `--no-warnings`.
    pub quiet: bool,
}

/// How an uncaught error is reported. What a program sees of it is the same.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Errors {
    /// Where the program's own code failed, the error's properties and its causes.
    #[default]
    Detailed,
    /// Exactly as Node prints it.
    Node,
}

impl std::str::FromStr for Errors {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, String> {
        match name {
            "detailed" => Ok(Errors::Detailed),
            "node" => Ok(Errors::Node),
            _ => Err(format!("`{name}` must be `detailed` or `node`")),
        }
    }
}

/// `error` as a multi-line report, with the code it points at: what was compiled at
/// runtime under that name, else the file. Errors Vela
/// does not know render as their `Display`.
pub fn render(error: &(dyn std::error::Error + 'static), style: Style) -> String {
    render_with(error, style, &|path| {
        vela_vm::frame_source(path).map(|(text, shift)| shifted(&text, shift.lines)).or_else(|| vela_front::read_to_string(path.as_ref()).ok())
    })
}

/// `text` with its lines where a script's `lineOffset` says they are.
fn shifted(text: &str, offset: i32) -> String {
    const MOST: i32 = 1 << 16;
    match offset {
        0 | MOST.. => text.to_string(),
        1.. => "\n".repeat(offset as usize) + text,
        _ => text.split_inclusive('\n').skip(offset.unsigned_abs() as usize).collect(),
    }
}

/// [render], with the text of each source file from `source`.
pub fn render_with(
    error: &(dyn std::error::Error + 'static),
    style: Style,
    source: &dyn Fn(&str) -> Option<String>,
) -> String {
    let renderer = if style.color {
        Renderer::styled()
    } else {
        Renderer::plain()
    };
    if let Some(error) = error.downcast_ref::<CompileError>() {
        return compile_error(error, &renderer, style);
    }
    if let Some(error) = error.downcast_ref::<Box<CompileError>>() {
        return compile_error(error, &renderer, style);
    }
    if let Some(error) = error.downcast_ref::<RunError>() {
        return run_error(error, &renderer, style, source);
    }
    renderer.render(&[Group::with_title(Level::ERROR.primary_title(error.to_string()))])
}

/// A lint's report, as rustc shows a warning: an error for a denied lint.
pub fn render_lint(diagnostic: &vela_front::Diagnostic, style: Style) -> String {
    let renderer = if style.color {
        Renderer::styled()
    } else {
        Renderer::plain()
    };
    let level = if diagnostic.level == vela_front::Level::Deny {
        Level::ERROR
    } else {
        Level::WARNING
    };
    let title = level
        .primary_title(diagnostic.message.as_str())
        .id(diagnostic.lint.name());
    let mut group = match (&diagnostic.span, &diagnostic.text) {
        (Some(span), Some(text)) => {
            // An empty span still marks one character, when there is one.
            let end = if span.is_empty() {
                text[span.start..]
                    .chars()
                    .next()
                    .map_or(span.start, |c| span.start + c.len_utf8())
            } else {
                span.end
            };
            title.element(
                Snippet::source(text.as_ref())
                    .path(shown(&diagnostic.source))
                    .annotation(AnnotationKind::Primary.span(span.start..end)),
            )
        }
        _ => title.element(Level::NOTE.message(format!("in {}", shown(&diagnostic.source)))),
    };
    group = group.element(Level::NOTE.message(diagnostic.note.as_str()));
    if let Some(help) = &diagnostic.help {
        group = group.element(Level::HELP.message(help.as_str()));
    }
    renderer.render(&[group])
}

fn compile_error(error: &CompileError, renderer: &Renderer, style: Style) -> String {
    if style.errors == Errors::Node {
        return compile_error_as_node(error);
    }
    let title = Level::ERROR.primary_title(error.message.as_str());
    let mut group = match (&error.span, &error.text) {
        (Some(span), Some(text)) => {
            // An empty span still marks one character, when there is one.
            let end = if span.is_empty() {
                text[span.start..]
                    .chars()
                    .next()
                    .map_or(span.start, |c| span.start + c.len_utf8())
            } else {
                span.end
            };
            title.element(
                Snippet::source(text.as_ref())
                    .path(shown(&error.source))
                    .annotation(AnnotationKind::Primary.span(span.start..end)),
            )
        }
        _ => title.element(Level::NOTE.message(format!("in {}", error.source))),
    };
    if let Some(help) = &error.help {
        group = group.element(Level::HELP.message(help.as_str()));
    }
    renderer.render(&[group])
}

/// The error Node throws for code that does not compile or link.
pub struct NodeError {
    pub class: String,
    pub message: String,
    /// The first line of the `stack`: class, code and message.
    pub title: String,
    /// The source line and a caret, for code that has a place.
    pub place: String,
    /// That is in the error's `stack` too: not for an ES module that does not parse.
    pub placed: bool,
    pub code: Option<&'static str>,
    pub url: Option<String>,
    pub cause: Option<vela_front::Cause>,
}

/// What `error` is to a program, when it is one of the compiler's. `name`: what its file is
/// called, when that is not its path.
pub fn node_error(error: &(dyn std::error::Error + 'static), name: Option<&str>) -> Option<NodeError> {
    let error = error.downcast_ref::<CompileError>().or_else(|| error.downcast_ref::<Box<CompileError>>().map(|error| &**error))?;
    Some(node_error_of(error, name))
}

fn node_error_of(error: &CompileError, name: Option<&str>) -> NodeError {
    let (kind, vela_front::Thrown { code, message, range, linking, url, cause, .. }) = crate::node_error(error);
    let class = format!("{kind:?}");
    let shown = code.filter(|code| *code != vela_front::SOURCE_PHASE).map_or_else(String::new, |code| format!(" [{code}]"));
    let place = match (&error.text, range) {
        (Some(text), Some(range)) if code.is_none() => crate::arrow(name.unwrap_or(&error.shown), text, range, Default::default()) + if linking { "" } else { "\n" },
        _ => String::new(),
    };
    NodeError { title: format!("{class}{shown}: {message}"), placed: linking || error.shown == error.source, place, class, message, code, url, cause }
}

/// Node's report of code that does not compile or link, without the frames of its loader.
fn compile_error_as_node(error: &CompileError) -> String {
    let NodeError { title, place, code, url, cause, .. } = node_error_of(error, None);
    let gap = if place.is_empty() { "\n" } else { "" };
    let url = url.map(|url| format!(",\n  url: '{url}'")).unwrap_or_default();
    let cause = cause.map(|cause| format!(",\n  [cause]: {}: {}", cause.class(), cause.text())).unwrap_or_default();
    let fields = code.map(|code| format!(" {{\n  code: '{code}'{url}{cause}\n}}")).unwrap_or_default();
    format!("{gap}{place}{title}{fields}\n\nNode.js {}", crate::NODE_VERSION)
}

/// One error as the report shows it.
struct Shown {
    /// How it is related to the one before: `caused by`.
    relation: String,
    name: Option<String>,
    message: String,
    frames: Vec<StackFrame>,
    /// Where it was thrown, when that is not where it was made.
    thrown: Option<StackFrame>,
    fields: Vec<(String, String)>,
    help: Option<&'static str>,
    /// What is wrong is the code of the first frame, whoever wrote it.
    innermost: bool,
}

fn run_error(error: &RunError, renderer: &Renderer, style: Style, source: &dyn Fn(&str) -> Option<String>) -> String {
    let thrown = error.frames();
    let errors = match error.inner() {
        RunError::Uncaught { report: Some(report), .. } if !report.errors.is_empty() => {
            if let (Errors::Node, Some(text)) = (style.errors, &report.node) {
                return as_node(text, report.thrown.as_ref().or(thrown.first()), source);
            }
            reported(report, thrown)
        }
        RunError::Fault(Fault::UnsettledTopLevelAwait) if !thrown.is_empty() => {
            if style.errors == Errors::Node {
                let each = thrown.iter().map(|frame| {
                    let place = format!("Warning: Detected unsettled top-level await at {}:{}\n", frame.file, frame.line);
                    place + &marked(frame, source).unwrap_or_default() + "\n\n"
                });
                return each.collect::<Vec<_>>().join("\n");
            }
            let each = thrown.iter().map(|frame| Shown {
                relation: String::new(),
                name: Some("Warning".into()),
                message: error.to_string(),
                frames: vec![frame.clone()],
                thrown: None,
                fields: Vec::new(),
                help: None,
                innermost: true,
            });
            each.collect()
        }
        inner => {
            let (name, message) = match inner {
                RunError::Uncaught { summary: Some(summary), .. } => match summary.split_once(": ") {
                    Some((name, message)) => (Some(name.to_string()), message.to_string()),
                    None => (Some(summary.clone()), String::new()),
                },
                RunError::Uncaught { .. } => (None, error.to_string()),
                inner => (error.kind().map(str::to_string), inner.to_string()),
            };
            let help = runtime_help(inner);
            let innermost = matches!(inner, RunError::Detailed { fault: Fault::CompilerBug, .. });
            vec![Shown { relation: String::new(), name, message, frames: thrown.to_vec(), thrown: None, fields: Vec::new(), help, innermost }]
        }
    };
    let mut out = String::new();
    for (at, shown) in errors.iter().enumerate() {
        if at > 0 {
            out.push_str("\n\n");
        }
        out.push_str(&shown.render(renderer, style, source));
    }
    out
}

/// What `report` says, with the frames of the throw itself, which know more: how much
/// code each covers, and where an error made elsewhere was thrown.
fn reported(report: &Report, thrown: &[StackFrame]) -> Vec<Shown> {
    let same = |a: &StackFrame, b: &StackFrame| a.line == b.line && a.file == b.file;
    let mut outer: Vec<StackFrame> = Vec::new();
    let shown = report.errors.iter().enumerate().map(|(at, error)| {
        let mut frames = StackFrame::parse_stack(&error.stack);
        // Of a `vm` script that ran, it is the first frame's place.
        let bare = unparsed(&error.stack).filter(|place| !frames.first().is_some_and(|first| same(first, place) && first.column == place.column));
        frames.splice(0..0, bare);
        let mut place = None;
        if at == 0 {
            place = report.thrown.as_ref().filter(|place| Origin::of(place) == Origin::Program);
            if frames.is_empty() {
                frames = place.cloned().map_or_else(|| thrown.to_vec(), |place| vec![place]);
            }
            for frame in &mut frames {
                if let Some(known) = thrown.iter().chain(place).find(|known| same(known, frame) && known.column == frame.column) {
                    frame.len = known.len;
                }
            }
            place = place.filter(|place| !frames.iter().any(|frame| same(frame, place)));
            outer.clone_from(&frames);
        } else {
            // What led to both is shown once, with the first.
            let shared = frames.iter().rev().zip(outer.iter().rev()).take_while(|(a, b)| same(a, b) && a.column == b.column).count();
            frames.truncate((frames.len() - shared).max(1));
        }
        // A value that is no error, thrown.
        let none = error.name.is_empty();
        // `TypeError [ERR_X]`, as its `stack` has it.
        let header = error.stack.split("\n    at ").next().and_then(|header| header.strip_suffix(error.message.as_str()));
        let header = header.and_then(|header| header.strip_suffix(": ")).filter(|header| header.starts_with(&error.name));
        Shown {
            relation: error.relation.clone(),
            name: Some(if none && at == 0 { "Uncaught".into() } else { header.unwrap_or(&error.name).to_string() }).filter(|name| !name.is_empty()),
            message: error.message.clone(),
            frames,
            thrown: place.cloned(),
            fields: error.fields.clone(),
            help: None,
            innermost: false,
        }
    });
    shown.collect()
}

/// Where the code is that does not parse, when `stack` starts with its line and a caret
/// (Node's `DecorateErrorStack`).
fn unparsed(stack: &str) -> Option<StackFrame> {
    let mut lines = stack.lines();
    let (file, line) = lines.next()?.rsplit_once(':')?;
    let caret = lines.nth(1)?;
    let column = caret.find('^')?;
    let bare = caret.trim_matches(|c: char| c.is_whitespace() || c == '^').is_empty();
    if !bare || !lines.next()?.is_empty() {
        return None;
    }
    let mut frame = StackFrame::parse_stack(&format!("\n    at {file}:{line}:{}", column + 1)).pop()?;
    frame.len = (caret.trim_end().len() - column) as u32;
    Some(frame)
}

/// How the entry that runs `-e` code or standard input is named, after `[eval]` or
/// `[stdin]`: Node's stacks have an `[eval]-wrapper` too.
pub const EVAL_WRAPPER: &str = "]-wrapper.cjs";

/// Whose code a frame is in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Program,
    /// `node_modules`.
    Package,
    /// Node's library, or a built-in function.
    Internal,
}

impl Origin {
    fn of(frame: &StackFrame) -> Self {
        if frame.line == 0 || frame.file.starts_with("node:") || frame.file.ends_with(EVAL_WRAPPER) {
            Origin::Internal
        } else if package_of(&frame.file).is_some() {
            Origin::Package
        } else {
            Origin::Program
        }
    }
}

/// The package of a file in `node_modules`: `zod`, `@scope/name`.
fn package_of(file: &str) -> Option<&str> {
    let (_, rest) = file.rsplit_once("/node_modules/")?;
    let mut ends = rest.match_indices('/').map(|(at, _)| at);
    let first = ends.next()?;
    Some(&rest[..if rest.starts_with('@') { ends.next()? } else { first }])
}

impl Shown {
    fn render(&self, renderer: &Renderer, style: Style, source: &dyn Fn(&str) -> Option<String>) -> String {
        let mut out = self.header(style);
        // The program's own code first: where it called what failed, when that was not its.
        let origins: Vec<Origin> = self.frames.iter().map(Origin::of).collect();
        let nearest = match origins.first() {
            Some(&first) if self.innermost => Some(first),
            _ => [Origin::Program, Origin::Package].into_iter().find(|origin| origins.contains(origin)),
        };
        let at = nearest.and_then(|nearest| origins.iter().position(|&origin| origin == nearest));
        let spot = at.map(|at| &self.frames[at]);
        let mut group = Group::with_level(Level::ERROR);
        let mut empty = true;
        if let Some(spot) = spot
            && let Some(text) = source(&path_of(&spot.file))
        {
            empty = false;
            let label = match at {
                Some(at) if at > 0 => Some(format!("thrown in {}", within(&self.frames[..at]))),
                _ => None,
            };
            let mut main = AnnotationKind::Primary.span(span_of(&text, spot));
            if let Some(label) = label {
                main = main.label(label);
            }
            let mut snippet = Snippet::source(text.clone()).path(shown(&spot.file)).annotation(main);
            for line in [spot.line.saturating_sub(2), spot.line.saturating_sub(1), spot.line + 1] {
                if let Some(span) = line_span(&text, line) {
                    snippet = snippet.annotation(AnnotationKind::Visible.span(span));
                }
            }
            if let Some(thrown) = self.thrown.as_ref().filter(|thrown| thrown.file == spot.file) {
                snippet = snippet.annotation(AnnotationKind::Context.span(span_of(&text, thrown)).label("thrown here"));
            }
            group = group.element(snippet);
        }
        for (key, value) in &self.fields {
            empty = false;
            group = group.element(Level::NOTE.with_name(Some(key.as_str())).message(value.as_str()));
        }
        if let Some(stack) = self.stack(&origins, nearest) {
            empty = false;
            group = group.element(Level::NOTE.with_name(Some("stack")).message(stack));
        }
        if let Some(help) = self.help {
            empty = false;
            group = group.element(Level::HELP.message(help));
        }
        if !empty {
            out.push('\n');
            out.push_str(&renderer.render(&[group]));
        }
        out
    }

    /// `TypeError: message`, as the first line of its `stack` has it.
    fn header(&self, style: Style) -> String {
        let (bold, red, reset) = if style.color { ("\u{1b}[1m", "\u{1b}[1;31m", "\u{1b}[0m") } else { ("", "", "") };
        let relation = if self.relation.is_empty() { String::new() } else { format!("{bold}{}: {reset}", self.relation) };
        let name = match &self.name {
            Some(name) if self.message.is_empty() => return format!("{relation}{red}{name}{reset}"),
            Some(name) => name.as_str(),
            None if self.relation.is_empty() => "error",
            None => return format!("{relation}{}", self.message),
        };
        format!("{relation}{red}{name}{reset}{bold}: {}{reset}", self.message)
    }

    /// The program's frames, and what else was on the stack.
    fn stack(&self, origins: &[Origin], nearest: Option<Origin>) -> Option<String> {
        let nearest = nearest?;
        let mut lines: Vec<String> = Vec::new();
        let mut hidden: Vec<(&str, usize)> = Vec::new();
        for (frame, &origin) in self.frames.iter().zip(origins) {
            if origin == nearest {
                // Node's name for a CommonJS module's own code.
                let mut module_frame;
                let frame = if frame.function == "Object.<anonymous>" {
                    module_frame = frame.clone();
                    module_frame.function = "<module>".into();
                    module_frame.type_name = None;
                    module_frame.function_name = None;
                    module_frame.method_name = None;
                    module_frame.is_toplevel = true;
                    &module_frame
                } else {
                    frame
                };
                lines.push(format!("at {}", frame.describe(&shown(&frame.file))));
                continue;
            }
            let Some(owner) = package_of(&frame.file) else { continue };
            match hidden.iter_mut().find(|(known, _)| *known == owner) {
                Some((_, count)) => *count += 1,
                None => hidden.push((owner, 1)),
            }
        }
        if !hidden.is_empty() {
            let counts: Vec<String> = hidden.iter().map(|(owner, count)| format!("{count} in {owner}")).collect();
            lines.push(format!("({} not shown)", counts.join(", ")));
        }
        // Only where the snippet is: nothing to add.
        (lines.len() > 1).then(|| lines.join("\n"))
    }
}

/// Where the innermost of `frames`, none of them the program's, is: `node:fs (openSync)`.
fn within(frames: &[StackFrame]) -> String {
    let Some(frame) = frames.first() else { return String::new() };
    let owner = match package_of(&frame.file) {
        Some(package) => package,
        None if frame.line == 0 => return frame.function.clone(),
        None => frame.file.as_str(),
    };
    match frame.function.as_str() {
        "<anonymous>" | "<module>" => owner.to_string(),
        function => format!("{owner} ({function})"),
    }
}

/// Node's own report: the line that threw, a caret under the spot, and `text`, which has
/// the rest (see `reportWhole` in the bootstrap).
fn as_node(text: &str, thrown: Option<&StackFrame>, source: &dyn Fn(&str) -> Option<String>) -> String {
    // An error whose stack shows where it is, as one that did not compile (`reportWhole`).
    if let Some(decorated) = text.strip_prefix('\0') {
        return decorated.to_owned();
    }
    let mut out = String::new();
    // Nothing separates a value that is no error from the caret; a blank line is first.
    if !text.starts_with('\n') {
        out.push('\n');
    }
    if let Some(frame) = thrown
        && let Some(marked) = marked(frame, source)
    {
        out.push_str(&format!("{}:{}\n{marked}", frame.file, frame.line));
    }
    out.push_str(text);
    out
}

/// The line `frame` is in and one with a caret under its column.
fn marked(frame: &StackFrame, source: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let code = source(&path_of(&frame.file))?;
    let line = code.lines().nth(frame.line.saturating_sub(1) as usize)?;
    let before = line.chars().take(frame.column.saturating_sub(1) as usize);
    let caret: String = before.map(|c| if c == '\t' { '\t' } else { ' ' }).collect();
    Some(format!("{line}\n{caret}^\n"))
}

/// Advice for runtime errors with a usual cause.
fn runtime_help(error: &RunError) -> Option<&'static str> {
    let fault = match error {
        RunError::Detailed { fault, .. } | RunError::Fault(fault) => *fault,
        RunError::StepLimit => {
            return Some("the script ran past its step budget (`Limits::steps`): a loop that never ends?");
        }
        RunError::CallLimit => {
            return Some("calls nested deeper than `Limits::call_depth`: recursion without a base case?");
        }
        RunError::HeapLimit => {
            return Some("the script kept more than `Limits::heap_bytes` alive");
        }
        _ => return None,
    };
    match fault {
        Fault::NoArrayMethod | Fault::NoStringMethod => {
            Some("Vela does not have this built-in yet: docs/language.md lists the ones it has")
        }
        Fault::LocalUnset
        | Fault::GlobalUnset
        | Fault::SetLocalUnset => {
            Some("a `let`, `const` or class is used before the line that declares it ran")
        }
        Fault::NeedsNew => Some("create one with `new`"),
        Fault::NotDefined => Some("nothing in scope declares this name: check its spelling"),
        Fault::AssignConst => Some("declare it with `let` to reassign it"),
        Fault::CompilerBug => Some("this is a bug in Vela, not in the program: please report it with this code"),
        _ => None,
    }
}

/// The byte range `frame` covers in `text`.
fn span_of(text: &str, frame: &StackFrame) -> std::ops::Range<usize> {
    let line_start = text
        .split_inclusive('\n')
        .take(frame.line.saturating_sub(1) as usize)
        .map(str::len)
        .sum::<usize>()
        .min(text.len());
    let line = text[line_start..].split('\n').next().unwrap_or_default();
    let byte = |chars: usize| {
        line.char_indices()
            .nth(chars)
            .map_or(line.len(), |(at, _)| at)
    };
    let column = frame.column.saturating_sub(1) as usize;
    let start = byte(column);
    let end = match frame.len {
        0 => start + token(&line[start..]),
        len => byte(column + len as usize).max(start),
    };
    // A name a statement reads first has the place of all up to its end.
    let name = start + before_name(&line[start..]);
    let (start, end) = match name + token(&line[name..]) {
        ends if frame.len == 0 || ends == end => (name, ends),
        _ => (start, end),
    };
    line_start + start..line_start + end
}

/// How far into `code` the first name it reads is, when `code` starts a statement with a keyword
/// or an operator: what fails there is that name (see `first_name` in vela-front).
fn before_name(code: &str) -> usize {
    let is_name = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
    let mut rest = code;
    loop {
        let word = rest.find(|c| !is_name(c)).unwrap_or(rest.len());
        let skipped = match &rest[..word] {
            "return" | "throw" | "if" | "switch" | "void" | "typeof" | "delete" | "await" | "yield" => word,
            "" if rest.starts_with(['!', '~']) && !rest.starts_with("!=") => 1,
            "" if rest.len() < code.len() && rest.starts_with(['(', '+', '-', ' ']) => 1,
            "" => return 0,
            _ => return code.len() - rest.len(),
        };
        rest = &rest[skipped..];
    }
}

/// How much of `code` the name, or `new` with what it makes, at its start covers.
fn token(code: &str) -> usize {
    let name = |code: &str| code.find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$' | '#'))).unwrap_or(code.len());
    let Some(made) = code.strip_prefix("new ") else {
        let first = code.chars().next().map_or(0, char::len_utf8);
        return name(code).max(first);
    };
    let mut end = code.len() - made.len();
    end += made.find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$' | '.'))).unwrap_or(made.len());
    let mut depth = 0_u32;
    let mut quote = None;
    for (at, c) in code[end..].char_indices() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'' | '`') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') if depth == 1 => return end + at + 1,
            (None, ')') => depth = depth.saturating_sub(1),
            (None, _) if depth == 0 => break,
            _ => {}
        }
    }
    // Its arguments go on after this line.
    if depth > 0 { code.trim_end().len() } else { end }
}

/// The bytes of 1-based `line` in `text`; `None` for a blank one.
fn line_span(text: &str, line: u32) -> Option<std::ops::Range<usize>> {
    let index = line.checked_sub(1)? as usize;
    let start: usize = text.split_inclusive('\n').take(index).map(str::len).sum();
    let found = text.split_inclusive('\n').nth(index)?.trim_end();
    (!found.is_empty()).then(|| start..start + found.len())
}

/// The path a frame's file names: an ES module's is its `file://` URL, as in Node.
pub(crate) fn path_of(file: &str) -> String {
    let Some(rest) = file.strip_prefix("file://") else {
        return file.to_string();
    };
    let bytes = rest.as_bytes();
    let mut path = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let escaped = (bytes[at] == b'%')
            .then(|| bytes.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        match escaped {
            Some(byte) => {
                path.push(byte);
                at += 3;
            }
            None => {
                path.push(bytes[at]);
                at += 1;
            }
        }
    }
    let path = String::from_utf8_lossy(&path).into_owned();
    // `file:///C:/x` is `C:/x`.
    match path.as_bytes() {
        [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => path[1..].to_string(),
        _ => path,
    }
}

/// `path` relative to the working directory when it is under it.
pub(crate) fn shown(path: &str) -> String {
    let path = &path_of(path);
    std::env::current_dir()
        .ok()
        .and_then(|dir| Path::new(path).strip_prefix(dir).ok().map(|p| p.display().to_string()))
        .unwrap_or_else(|| path.to_string())
}
