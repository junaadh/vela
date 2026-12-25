//! Patterns with a JavaScript `RegExp`'s flags, and V8's words for what is wrong with one.

use crate::{Flags, Regex};

/// The flags `regress` takes from a `RegExp`'s (`g`, `y` and `d` are the prelude's).
fn engine_flags(flags: &str) -> Flags {
    let mut out = Flags::default();
    for flag in flags.chars() {
        match flag {
            'i' => out.icase = true,
            'm' => out.multiline = true,
            's' => out.dot_all = true,
            'u' => out.unicode = true,
            // It is `u` with other classes.
            'v' => (out.unicode, out.unicode_sets) = (true, true),
            _ => {}
        }
    }
    out
}

/// Compiles `source` with `flags`: the message of a `SyntaxError` when it is not a
/// pattern, worded as V8 words it (the parser has V8's words).
pub fn compile(source: &[u16], flags: &str) -> Result<Regex, String> {
    Regex::from_utf16(source, engine_flags(flags))
        .map_err(|error| {
            let pattern = String::from_utf16_lossy(source);
            format!("Invalid regular expression: /{pattern}/{flags}: {}", error.text)
        })
}
