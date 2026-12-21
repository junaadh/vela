//! Errors rendered the way rustc renders them: the message, where it happened, the code
//! around it with the spot underlined, and any help. Runtime errors add the JavaScript
//! stack.

use annotate_snippets::{AnnotationKind, Group, Level, Renderer, Snippet};
use std::path::Path;
use vela_front::CompileError;
use vela_vm::{Fault, RunError, StackFrame};

/// How to render.
#[derive(Clone, Copy, Debug, Default)]
pub struct Style {
    /// ANSI colors, for a terminal.
    pub color: bool,
}

/// `error` as a multi-line report, reading the code it points at from disk. Errors Vela
/// does not know render as their `Display`.
pub fn render(error: &(dyn std::error::Error + 'static), style: Style) -> String {
    render_with(error, style, &|path| std::fs::read_to_string(path).ok())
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
        return compile_error(error, &renderer);
    }
    if let Some(error) = error.downcast_ref::<Box<CompileError>>() {
        return compile_error(error, &renderer);
    }
    if let Some(error) = error.downcast_ref::<RunError>() {
        return run_error(error, &renderer, source);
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

fn compile_error(error: &CompileError, renderer: &Renderer) -> String {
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
                    .path(error.source.as_str())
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

fn run_error(
    error: &RunError,
    renderer: &Renderer,
    source: &dyn Fn(&str) -> Option<String>,
) -> String {
    // `error[TypeError]: message`, or the thrown error's own name and message.
    let (kind, message, label) = match error.inner() {
        RunError::Uncaught {
            summary: Some(summary),
            ..
        } => match summary.split_once(": ") {
            // `Error [ERR_X]: message`, as Node's errors name themselves in `stack`.
            Some((name, message)) => {
                let name = name.split_once(" [").map_or(name, |(name, _)| name);
                (Some(name.to_string()), message.to_string(), "thrown here")
            }
            None => (Some(summary.clone()), "uncaught".to_string(), "thrown here"),
        },
        RunError::Uncaught { .. } => (None, error.to_string(), "thrown here"),
        inner => (error.kind().map(str::to_string), inner.to_string(), ""),
    };
    let mut title = Level::ERROR.primary_title(message);
    if let Some(kind) = &kind {
        title = title.id(kind.as_str());
    }
    let frames = error.frames();
    let text = frames.first().and_then(|frame| Some((frame, source(&path_of(&frame.file))?)));
    let mut group = match &text {
        Some((frame, text)) if frame.line != 0 => {
            let span = span_of(text, frame);
            let mut annotation = AnnotationKind::Primary.span(span);
            if !label.is_empty() {
                annotation = annotation.label(label);
            }
            title.element(
                Snippet::source(text.as_str())
                    .path(shown(&frame.file))
                    .annotation(annotation),
            )
        }
        _ => Group::with_title(title),
    };
    if !frames.is_empty() {
        let stack: Vec<String> = frames
            .iter()
            .map(|frame| format!("at {}", frame.describe(&shown(&frame.file))))
            .collect();
        group = group.element(Level::NOTE.with_name(Some("stack")).message(stack.join("\n")));
    }
    if let Some(help) = runtime_help(error.inner()) {
        group = group.element(Level::HELP.message(help));
    }
    renderer.render(&[group])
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
    let start = byte(frame.column.saturating_sub(1) as usize);
    let end = byte((frame.column.saturating_sub(1) + frame.len.max(1)) as usize).max(start);
    line_start + start..line_start + end
}

/// `path` relative to the working directory when it is under it.
/// The path a frame's file names: an ES module's is its `file://` URL, as in Node.
fn path_of(file: &str) -> String {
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

pub(crate) fn shown(path: &str) -> String {
    let path = &path_of(path);
    std::env::current_dir()
        .ok()
        .and_then(|dir| Path::new(path).strip_prefix(dir).ok().map(|p| p.display().to_string()))
        .unwrap_or_else(|| path.to_string())
}
