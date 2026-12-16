//! Regular expressions: patterns compiled by `regress` (an ECMAScript engine), cached by
//! source and flags, and matched over UTF-16 strings. Everything a program sees of a
//! `RegExp` (`lastIndex`, the flags, `exec`'s result) is the prelude's
//! (builtins/regexp.ts); the VM only compiles and matches.

use super::Heap;
use crate::{Fault, RunError};
use crate::value::{Pool, V, Val};
use std::collections::HashMap;

/// Every pattern compiled so far, by source and flags. A compiled pattern is a pure
/// function of those, so it is kept for the VM's life and shared by every `RegExp`
/// made from the same source.
#[derive(Default)]
pub(crate) struct Regexps {
    items: Vec<(regress::Regex, bool)>,
    by_key: HashMap<(Box<[u16]>, Box<str>), u32>,
}

/// The flags `regress` takes from a `RegExp`'s (`g`, `y` and `d` are the prelude's).
fn engine_flags(flags: &str) -> regress::Flags {
    let mut out = regress::Flags::default();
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

/// Code points of a UTF-16 pattern; a lone surrogate stands for itself.
fn code_points(units: &[u16]) -> Vec<u32> {
    char::decode_utf16(units.iter().copied())
        .map(|unit| match unit {
            Ok(c) => u32::from(c),
            Err(lone) => u32::from(lone.unpaired_surrogate()),
        })
        .collect()
}

/// Compiles `source` with `flags`: the message of a `SyntaxError` when it is not a
/// pattern, worded as V8 words it.
pub(crate) fn compile(source: &[u16], flags: &str) -> Result<regress::Regex, String> {
    let points = code_points(source);
    regress::Regex::from_unicode(points.iter().copied(), engine_flags(flags))
        .map_err(|error| v8_message(source, flags, &error.text))
}

/// V8's words for what `regress` found wrong.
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

impl Heap {
    /// `regexpCompile(source, flags)`: the compiled pattern's number, or the message of
    /// the `SyntaxError` it is.
    pub(crate) fn regexp_compile(
        &mut self,
        pool: Pool<'_>,
        source: Val,
        flags: Val,
    ) -> Result<Val, RunError> {
        let source = self.to_units(pool, source)?;
        let flags = String::from_utf16_lossy(&self.to_units(pool, flags)?);
        let key = (source.into_boxed_slice(), flags.into_boxed_str());
        if let Some(&index) = self.regexps.by_key.get(&key) {
            return Ok(Val::num(f64::from(index)));
        }
        match compile(&key.0, &key.1) {
            Ok(regex) => {
                let index = self.regexps.items.len() as u32;
                let unicode = key.1.contains('u') || key.1.contains('v');
                self.regexps.items.push((regex, unicode));
                self.regexps.by_key.insert(key, index);
                Ok(Val::num(f64::from(index)))
            }
            Err(message) => {
                let units: Vec<u16> = message.encode_utf16().collect();
                self.alloc_str(&units)
            }
        }
    }

    /// `regexpExec(pattern, string, from)`: the first match at or after `from`, or
    /// `null`: `[count, start0, end0, ..., name, start, end, ...]`, the `count` groups'
    /// ranges (`undefined` for one that did not take part), then each named group's.
    pub(crate) fn regexp_exec(
        &mut self,
        pool: Pool<'_>,
        pattern: Val,
        subject: Val,
        from: Val,
    ) -> Result<Val, RunError> {
        let index = pattern.as_num().unwrap_or(-1.0);
        let Some((regex, unicode)) = (index >= 0.0)
            .then(|| self.regexps.items.get(index as usize))
            .flatten()
        else {
            return Err(RunError::Fault(Fault::RegExpPattern));
        };
        let converted;
        let text = match subject.unpack() {
            V::Str(s) => super::units(pool, self, s),
            _ => {
                converted = self.to_units(pool, subject)?;
                &converted
            }
        };
        let from = from.as_num().unwrap_or(0.0).max(0.0) as usize;
        if from > text.len() {
            return Ok(Val::NULL);
        }
        let found = if *unicode {
            regex.find_from_utf16(text, from).next()
        } else {
            regex.find_from_ucs2(text, from).next()
        };
        let Some(found) = found else {
            return Ok(Val::NULL);
        };
        let range = |range: Option<std::ops::Range<usize>>| match range {
            Some(range) => [Val::num(range.start as f64), Val::num(range.end as f64)],
            None => [Val::UNDEFINED, Val::UNDEFINED],
        };
        let count = found.captures.len() + 1;
        let mut out = vec![Val::num(count as f64)];
        out.extend(range(Some(found.range.clone())));
        for capture in &found.captures {
            out.extend(range(capture.clone()));
        }
        let named: Vec<(String, Option<std::ops::Range<usize>>)> = found
            .named_groups()
            .map(|(name, range)| (name.to_string(), range))
            .collect();
        for (name, group) in named {
            let units: Vec<u16> = name.encode_utf16().collect();
            out.push(self.alloc_str(&units)?);
            out.extend(range(group));
        }
        self.new_array(out.into_iter())
    }
}
