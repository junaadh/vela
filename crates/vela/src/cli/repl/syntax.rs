//! A tolerant scanner for the editor. Input is usually incomplete.
#[cfg(not(feature = "node"))]
use vela::Value;

pub const KEYWORDS: &str = "as async await break case catch class const continue debugger default delete do else enum export extends false finally for from function if implements import in instanceof interface let new null of private protected public readonly return satisfies static super switch this throw true try type typeof undefined var void while yield";
pub fn ident(c: char) -> bool {
    c == '$' || c == '_' || c.is_alphanumeric()
}

pub fn paint(text: &str, code: &str, color: bool) -> String {
    if color && !code.is_empty() {
        format!("\x1b[{code}m{text}\x1b[0m")
    } else {
        text.to_owned()
    }
}

pub fn scan(text: &str, color: bool) -> (String, bool) {
    let (out, incomplete, _, _) = tokens(text, color);
    (out, incomplete)
}

pub enum Context<'a> {
    Code,
    Type,
    Literal,
    Specifier {
        quote: char,
        prefix: &'a str,
        require: bool,
    },
}

pub fn context(text: &str) -> Context<'_> {
    tokens(text, false).2
}

// Use the same string/comment handling as highlighting when closing an
// incomplete expression or finding the innermost call.
pub fn receiver(text: &str) -> Option<Vec<String>> {
    let stack = tokens(text, false).3;
    let closers: String = stack
        .iter()
        .rev()
        .map(|(c, _)| match c {
            '(' => ')',
            '[' => ']',
            _ => '}',
        })
        .collect();
    vela_front::lint::repl::editor::receiver(text, &closers)
}

/// How many brackets are open at the end of `text`, for indenting the next line.
pub fn depth(text: &str) -> usize {
    tokens(text, false).3.len()
}

pub fn callee(text: &str) -> Option<&str> {
    let (_, pos) = tokens(text, false).3.into_iter().rev().find(|(c, _)| *c == '(')?;
    Some(text[..pos].trim_end())
}

fn tokens(mut text: &str, color: bool) -> (String, bool, Context<'_>, Vec<(char, usize)>) {
    let len = text.len();
    let mut output = String::new();
    let mut stack = vec![];
    let mut open = false;
    let mut context = Context::Code;
    let mut previous = "";
    let mut last = "";
    let mut module_statement = false;
    let mut type_position = false;
    let mut generics = 0usize;
    let mut type_body = false;
    let mut mismatch = false;
    while !text.is_empty() {
        let mut chars = text.chars();
        let c = chars.next().unwrap();
        let code = match c {
            '/' if text.starts_with("//") => {
                while !chars.as_str().starts_with('\n') && chars.next().is_some() {}
                if chars.as_str().is_empty() {
                    context = Context::Literal;
                }
                "90"
            }
            '/' if text.starts_with("/*") => {
                chars.next();
                let Some(end) = chars.as_str().find("*/") else {
                    output.push_str(&paint(text, "90", color));
                    return (output, true, Context::Literal, stack);
                };
                chars = chars.as_str()[end + 2..].chars();
                "90"
            }
            '"' | '\'' | '`' => {
                let prefix = chars.as_str();
                let call = last == "(" && matches!(previous, "import" | "require");
                let specifier = call || last == "import" || (last == "from" && module_statement);
                context = if specifier && (c != '`' || (call && !prefix.contains("${"))) {
                    Context::Specifier {
                        quote: c,
                        prefix,
                        require: call && previous == "require",
                    }
                } else {
                    Context::Literal
                };
                open = c == '`';
                while let Some(next) = chars.next() {
                    if next == '\\' {
                        chars.next();
                    } else if next == c {
                        context = Context::Code;
                        open = false;
                        break;
                    }
                }
                "32"
            }
            '(' | '[' | '{' => {
                stack.push((c, len - text.len()));
                "36"
            }
            ')' | ']' | '}' => {
                mismatch |= stack.pop().map(|(c, _)| c)
                    != Some(match c {
                        ')' => '(',
                        ']' => '[',
                        _ => '{',
                    });
                "36"
            }
            _ if c.is_ascii_digit() => {
                while chars
                    .as_str()
                    .starts_with(|ch: char| ch.is_ascii_alphanumeric() || ch == '_' || ch == '.')
                {
                    chars.next();
                }
                "33"
            }
            _ if ident(c) => {
                while chars.as_str().starts_with(ident) {
                    chars.next();
                }
                let word = &text[..text.len() - chars.as_str().len()];
                match word {
                    "true" | "false" | "null" | "undefined" | "NaN" | "Infinity" => "33",
                    "number" | "string" | "boolean" | "unknown" | "any" | "never" | "bigint" => "36",
                    _ if KEYWORDS.split_whitespace().any(|k| k == word) => "35",
                    _ if chars.as_str().trim_start().starts_with('(') => "94",
                    _ if c.is_uppercase() => "36",
                    _ => "",
                }
            }
            '=' | '+' | '-' | '*' | '/' | '%' | '<' | '>' | ':' | '!' | '?' | '&' | '|' => "95",
            _ => "",
        };
        let token = &text[..text.len() - chars.as_str().len()];
        if !c.is_whitespace() && code != "90" {
            if matches!(token, "import" | "export") {
                module_statement = true;
            }
            if token == ";" {
                module_statement = false;
            }
            // Recognize incomplete annotations before TS has a full declaration.
            // An object property or ternary colon still expects a value.
            if matches!(token, "type" | "interface" | "class") {
                type_body = true;
            } else if token == ";" {
                type_body = false;
                generics = 0;
            }
            type_position = match token {
                "as" => !module_statement && last != ".",
                "satisfies" | "extends" | "implements" | "keyof" => last != ".",
                "=" => previous == "type",
                ":" => {
                    matches!(previous, "let" | "const" | "var")
                        || last == ")"
                        || (matches!(previous, "(" | "," | "?")
                            && stack.last().is_some_and(|(c, _)| *c == '('))
                        || (type_body && stack.last().is_some_and(|(c, _)| *c == '{'))
                }
                "<" if last.starts_with(char::is_uppercase) || type_position => {
                    generics += 1;
                    true
                }
                ">" => {
                    generics = generics.saturating_sub(1);
                    false
                }
                "," => generics > 0,
                "|" | "&" => type_body || generics > 0,
                _ => false,
            };
            previous = last;
            last = token;
        }
        output.push_str(&paint(token, code, color));
        text = chars.as_str();
    }
    if matches!(context, Context::Code) && type_position {
        context = Context::Type;
    }
    (output, !mismatch && (open || !stack.is_empty()), context, stack)
}

/// Report positions in the original input, not in the synthetic module or
/// the editor's colored output. A closer to the right may be auto-inserted.
pub fn diagnostic(source: &str, line: &str, cursor: usize) -> Option<String> {
    let input = format!("{source}{line}");
    let trimmed = input.trim_start();
    let text = if trimmed.starts_with('.') && !trimmed[1..].starts_with(|c: char| c.is_ascii_digit()) {
        let (command, args) = trimmed.split_once(char::is_whitespace)?;
        if !matches!(command, ".time" | ".inspect") {
            return None;
        }
        args
    } else {
        input.as_str()
    };
    if text.trim().is_empty() || scan(text, false).1 {
        return None;
    }
    let issue = vela_front::lint::repl::diagnostics::syntax_issue(text)?;
    let offset = input.len() - text.len() + issue.offset;
    if offset >= source.len() + cursor && line[cursor..].starts_with([')', ']', '}']) {
        return None;
    }
    let before = &input[..offset];
    let row = before.bytes().filter(|b| *b == b'\n').count() + 1;
    let col = before.rsplit('\n').next()?.chars().count() + 1;
    Some(format!("SyntaxError at {row}:{col}  {}", issue.message))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syntax_positions_and_incomplete_input() {
        let hint = |text: &str| diagnostic("", text, text.len());
        for input in [
            "1 + 2",
            "const x",
            "const x =",
            "const x: string",
            "1 +",
            "a.",
            "foo(",
            "function f()",
            "let name:",
            "obj as ",
            "import { readFile } from ",
            "/* x",
            "'hello",
            "({x: 1})",
            "{foo: 1, bar: 2}",
            ".load ./foo.ts",
            ".editor",
            "foo(1)",
            "missing()",
        ] {
            assert_eq!(hint(input), None, "{input}");
        }
        assert_eq!(diagnostic("", "foo(1 + )", 8), None);
        let nested = diagnostic("", "Number(1 + * 2)", 14).unwrap();
        assert!(nested.contains("1:12"), "{nested}");
        for (input, position) in [
            ("1 + * 2", "1:5"),
            ("const x = ;", "1:11"),
            ("const = 1", "1:7"),
            ("'é' + * 2", "1:7"),
            ("let x = )", "1:9"),
            (".time 1 + * 2", "1:11"),
        ] {
            let error = hint(input).unwrap_or_else(|| panic!("no hint for {input}"));
            assert!(error.contains(position), "{input}: {error}");
        }
        assert!(diagnostic("let a = 1;\n", "2 + * 3", 7).unwrap().contains("2:5"));
    }
}

#[cfg(not(feature = "node"))]
pub fn display(value: &Value, color: bool) -> String {
    display_depth(value, color, false)
}

#[cfg(not(feature = "node"))]
pub fn display_depth(value: &Value, color: bool, detailed: bool) -> String {
    fn format_value(v: &Value, depth: usize) -> String {
        let list = |items: Vec<String>, len: usize, left: &str, right: &str| {
            if len == 0 {
                return format!("{left}{right}");
            }
            let more = if len > items.len() { ", …" } else { "" };
            format!("{left} {}{more} {right}", items.join(", "))
        };
        match v {
            Value::Object(_) | Value::Array(_) if depth == 0 => "…".into(),
            Value::Array(items) => list(
                items
                    .iter()
                    .take(50)
                    .map(|v| format_value(v, depth - 1))
                    .collect(),
                items.len(),
                "[",
                "]",
            ),
            Value::Object(props) => list(
                props
                    .iter()
                    .take(50)
                    .map(|(key, v)| {
                        let key = String::from_utf16_lossy(key);
                        let name = if !key.is_empty() && key.chars().all(ident) {
                            key
                        } else {
                            format!("{key:?}")
                        };
                        format!("{name}: {}", format_value(v, depth - 1))
                    })
                    .collect(),
                props.len(),
                "{",
                "}",
            ),
            Value::String(s) => format!("{:?}", String::from_utf16_lossy(s)),
            Value::BigInt(n) => format!("{n}n"),
            _ => String::from_utf16_lossy(&v.to_utf16()),
        }
    }
    scan(&format_value(value, if detailed { 10 } else { 4 }), color).0
}
