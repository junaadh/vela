//! Errors rendered the way rustc renders them: the message, where it happened, the code
//! around it with the spot underlined, and any help. Runtime errors add a JavaScript
//! stack trace.

use annotate_snippets::{AnnotationKind, Group, Level, Renderer, Snippet};
use vela_front::CompileError;

/// How to render.
#[derive(Clone, Copy, Debug, Default)]
pub struct Style {
    /// ANSI colors, for a terminal.
    pub color: bool,
}

/// `error` as a multi-line report. Errors Vela does not know render as their `Display`.
pub fn render(error: &(dyn std::error::Error + 'static), style: Style) -> String {
    let renderer = if style.color {
        Renderer::styled()
    } else {
        Renderer::plain()
    };
    if let Some(error) = error.downcast_ref::<CompileError>() {
        return compile_error(error, &renderer);
    }
    let level = Level::ERROR;
    renderer.render(&[Group::with_title(level.primary_title(error.to_string()))])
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
