//! Track only delimiters the editor inserted. Byte offsets move with edits,
//! including replacements made by completion and multi-byte characters.
use super::syntax::{Context, context};
use std::ops::Range;

#[derive(Clone, Default)]
pub(super) struct Pairs(Vec<(usize, usize)>);

impl Pairs {
    pub fn replace(&mut self, line: &mut String, range: Range<usize>, text: &str) {
        let shift = |offset: &mut usize| {
            if range.contains(offset) {
                return false;
            }
            if *offset >= range.end {
                *offset = *offset - range.len() + text.len();
            }
            true
        };
        self.0.retain_mut(|(left, right)| shift(left) && shift(right));
        line.replace_range(range, text);
    }

    pub fn clear_before(&mut self, line: &mut String, cursor: usize) {
        let mut orphaned: Vec<_> = self
            .0
            .iter()
            .filter_map(|&(start, end)| (start < cursor && end >= cursor).then_some(end))
            .collect();
        orphaned.sort_unstable();
        for pos in orphaned.into_iter().rev() {
            self.replace(line, pos..pos + 1, "");
        }
        self.replace(line, 0..cursor, "");
    }

    pub fn backspace(&mut self, line: &mut String, cursor: usize) -> usize {
        let Some((prev, _)) = line[..cursor].char_indices().next_back() else {
            return 0;
        };
        let paired = self.0.contains(&(prev, cursor));
        self.replace(line, prev..cursor + usize::from(paired), "");
        prev
    }

    pub fn insert(&mut self, source: &str, line: &mut String, cursor: usize, c: char) -> usize {
        let before = &line[..cursor];
        let after = &line[cursor..];
        let quoted = matches!(c, '\'' | '"' | '`');
        let escaped = quoted && before.bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 1;
        if !escaped
            && after.starts_with(c)
            && let Some(index) = self.0.iter().position(|&(_, end)| end == cursor)
        {
            self.0.swap_remove(index);
            return cursor + 1;
        }

        let closer = match c {
            '(' => Some(')'),
            '[' => Some(']'),
            '{' => Some('}'),
            '\'' | '"' | '`' => Some(c),
            _ => None,
        };
        if let Some(close) = closer
            && !escaped
            && (after.is_empty() || after.starts_with(|c: char| c.is_whitespace() || ")]},;:".contains(c)))
            && matches!(
                context(&format!("{source}{before}")),
                Context::Code | Context::Type
            )
        {
            self.replace(line, cursor..cursor, &format!("{c}{close}"));
            self.0.push((cursor, cursor + 1));
        } else {
            self.replace(line, cursor..cursor, c.encode_utf8(&mut [0; 4]));
        }
        cursor + c.len_utf8()
    }

    // Enter immediately after an opener should still start a continuation.
    pub fn continue_line(&self, line: &mut String, cursor: usize) {
        if line[..cursor].trim_end().ends_with(['(', '[', '{', ','])
            && line[cursor..].char_indices().all(|(i, c)| {
                matches!(c, ')' | ']' | '}') && self.0.iter().any(|&(_, end)| end == cursor + i)
            })
        {
            line.truncate(cursor);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type_text(text: &str) -> (String, usize, Pairs) {
        let mut pairs = Pairs::default();
        let mut line = String::new();
        let mut cursor = 0;
        for c in text.chars() {
            cursor = pairs.insert("", &mut line, cursor, c);
        }
        (line, cursor, pairs)
    }

    #[test]
    fn skip_and_delete_only_generated_pairs() {
        for pair in ["()", "[]", "{}", "''", "\"\"", "``"] {
            let (mut line, cursor, mut pairs) = type_text(&pair[..1]);
            assert_eq!(line, pair);
            assert_eq!(pairs.backspace(&mut line, cursor), 0);
            assert!(line.is_empty());
            let (line, cursor, _) = type_text(pair);
            assert_eq!(line, pair);
            assert_eq!(cursor, 2);
        }
        let mut recalled = "()".to_owned();
        Pairs::default().backspace(&mut recalled, 1);
        assert_eq!(recalled, ")");
    }

    #[test]
    fn nested_edits_and_literals() {
        for text in [
            r#"f([{x: "é\"("}])"#,
            "// ({'",
            "/* [",
            "`a{b`",
            "import 'node:fs'",
        ] {
            let (line, cursor, _) = type_text(text);
            assert_eq!(line, text);
            assert_eq!(cursor, text.len());
        }
        let (mut line, _, mut pairs) = type_text("f([é");
        pairs.replace(&mut line, 3..5, "abc");
        let cursor = pairs.insert("", &mut line, 6, ']');
        assert_eq!(pairs.insert("", &mut line, cursor, ')'), line.len());
        assert_eq!(line, "f([abc])");
    }

    #[test]
    fn clear_before_removes_orphaned_closers() {
        let (mut line, cursor, mut pairs) = type_text("f(['é");
        pairs.clear_before(&mut line, cursor);
        assert!(line.is_empty());
        let (mut line, _, mut pairs) = type_text("f([");
        pairs.clear_before(&mut line, 2);
        assert_eq!(line, "[]");
        pairs.backspace(&mut line, 1);
        assert!(line.is_empty());
    }

    #[test]
    fn enter_preserves_multiline_input() {
        let (mut line, cursor, pairs) = type_text("function f() {");
        pairs.continue_line(&mut line, cursor);
        assert_eq!(line, "function f() {");
        let (mut line, cursor, pairs) = type_text("f(42");
        pairs.continue_line(&mut line, cursor);
        assert_eq!(line, "f(42)");
    }
}
