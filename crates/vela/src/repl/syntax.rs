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
            previous = last;
            last = token;
        }
        output.push_str(&paint(token, code, color));
        text = chars.as_str();
    }
    (output, !mismatch && (open || !stack.is_empty()), context, stack)
}

#[cfg(not(feature = "node"))]
pub fn display(value: &Value, color: bool) -> String {
    fn format_value(v: &Value, depth: usize) -> String {
        let list = |items: Vec<String>, len: usize, left: &str, right: &str| {
            if len == 0 {
                return format!("{left}{right}");
            }
            let more = if len > items.len() { ", …" } else { "" };
            format!("{left} {}{more} {right}", items.join(", "))
        };
        match v {
            Value::Object(_) | Value::Array(_) if depth >= 4 => "…".into(),
            Value::Array(items) => list(
                items
                    .iter()
                    .take(50)
                    .map(|v| format_value(v, depth + 1))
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
                        format!("{name}: {}", format_value(v, depth + 1))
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
    scan(&format_value(value, 0), color).0
}
