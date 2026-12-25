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
            'v' => out.unicode_sets = true,
            _ => {}
        }
    }
    out
}

/// Compiles `source` with `flags`: the message of a `SyntaxError` when it is not a
/// pattern, worded as V8 words it.
pub fn compile(source: &[u16], flags: &str) -> Result<Regex, String> {
    Regex::from_utf16(source, engine_flags(flags))
        .map_err(|error| v8_message(source, flags, &error.text))
}

/// Whether the first character the parser rejects as an atom in `pattern` is a lone
/// `]`, `{` or `}` (V8's "Lone quantifier brackets") rather than a quantifier with
/// nothing before it ("Nothing to repeat").
fn lone_bracket_first(pattern: &str) -> bool {
    let mut chars = pattern.chars();
    let mut in_class = false;
    // Whether the last thing read can be quantified.
    let mut atom = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
                atom = true;
            }
            '[' if !in_class => in_class = true,
            ']' if in_class => {
                in_class = false;
                atom = true;
            }
            _ if in_class => {}
            '*' | '+' | '?' if !atom => return false,
            '*' | '+' | '?' => atom = false,
            ']' | '}' => return true,
            '{' if !atom => return true,
            '(' | '|' | '^' => atom = false,
            _ => atom = true,
        }
    }
    false
}

/// V8's words for what the parser found wrong.
fn v8_message(source: &[u16], flags: &str, text: &str) -> String {
    let unicode = flags.contains('u') || flags.contains('v');
    let pattern = String::from_utf16_lossy(source);
    let reason = match text {
        "Unbalanced parenthesis" => {
            if unbalanced_close(&pattern) {
                "Unmatched ')'"
            } else {
                "Unterminated group"
            }
        }
        "Unbalanced bracket" => {
            if unicode
                && pattern.trim_end_matches(']').len() < pattern.len()
                && !pattern.contains('[')
            {
                "Lone quantifier brackets"
            } else {
                "Unterminated character class"
            }
        }
        "Quantifier not allowed here" | "Invalid quantifier" => "Nothing to repeat",
        "Invalid braced quantifier" => {
            if unicode {
                "Incomplete quantifier"
            } else {
                "numbers out of order in {} quantifier"
            }
        }
        "Incomplete escape" | "Unterminated escape" => "\\ at end of pattern",
        "Invalid character range" => "Range out of order in character class",
        "Duplicate capture group name" => "Duplicate capture group name",
        "Invalid token at named capture group identifier" => "Invalid capture group name",
        "Invalid named backreference syntax" => "Invalid named reference",
        "Invalid property name"
        | "Invalid property escape"
        | "Invalid character at property escape start" => "Invalid property name",
        "Invalid unicode escape" => "Invalid Unicode escape",
        "Invalid character escape" => "Invalid escape",
        "Invalid group modifier" => "Invalid group",
        "Regular expression is too deeply nested" => "Maximum call stack size exceeded",
        "Unbalanced class set bracket" | "Unbalanced class set string disjunction" => {
            "Unterminated character class"
        }
        other if other.starts_with("Backreference to invalid named capture group") => {
            "Invalid named capture referenced"
        }
        "Invalid atom character" => {
            if unicode && lone_bracket_first(&pattern) {
                "Lone quantifier brackets"
            } else {
                "Nothing to repeat"
            }
        }
        other if other.starts_with("Unexpected char") => {
            if unicode {
                "Lone quantifier brackets"
            } else {
                "Unexpected character"
            }
        }
        other if other.contains("class set") => "Invalid set operation in character class",
        other => other,
    };
    format!("Invalid regular expression: /{pattern}/{flags}: {reason}")
}

/// Whether `pattern` closes a group it never opened (outside classes and escapes).
fn unbalanced_close(pattern: &str) -> bool {
    let mut depth = 0i32;
    let mut class = false;
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '[' if !class => class = true,
            ']' if class => class = false,
            '(' if !class => depth += 1,
            ')' if !class => {
                depth -= 1;
                if depth < 0 {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}
