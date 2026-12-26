//! What V8 says of code swc cannot parse, and where: a program sees it as a `SyntaxError`'s
//! message, and its position above the stack. swc's own words are for the report of a file
//! that does not compile.

use std::{borrow::Cow, cmp::Ordering, ops::Range};

use swc_ecma_parser::error::SyntaxError;

type Said = (Cow<'static, str>, Range<usize>);

const PUNCTUATORS: [&str; 60] = [
    ">>>=", "...", "===", "!==", "**=", "<<=", ">>=", ">>>", "&&=", "||=", "??=", "=>", "==", "!=", "<=", ">=", "&&", "||", "??", "?.", "++", "--",
    "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<", ">>", "**", "{", "}", "(", ")", "[", "]", ";", ",", "<", ">", "+", "-", "*", "/", "%", "&",
    "|", "^", "!", "~", "?", ":", "=", ".", "#!", "@@", "##",
];

const KEYWORDS: [&str; 35] = [
    "break", "case", "catch", "class", "const", "continue", "debugger", "default", "delete", "do", "else", "export", "extends", "false", "finally", "for",
    "function", "if", "import", "in", "instanceof", "new", "null", "return", "super", "switch", "this", "throw", "true", "try", "typeof", "var", "void",
    "while", "with",
];

/// Whether `name` is one of the words that are no identifier anywhere, which V8's parser tells
/// from the others before a `(`.
pub(crate) fn reserved(name: &str) -> bool {
    name == "enum" || (name != "super" && KEYWORDS.contains(&name))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Token {
    End,
    Number,
    String,
    Template,
    Name,
    Keyword,
    Punctuator,
    Illegal,
}

fn names(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '_' | '$' | '\u{200c}' | '\u{200d}')
}

/// Past the white space and comments at `at`.
fn skip(text: &str, mut at: usize) -> usize {
    loop {
        let rest = &text[at..];
        let blank = rest.len() - rest.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}').len();
        at += blank;
        let rest = &text[at..];
        if rest.starts_with("//") {
            at += rest.find('\n').unwrap_or(rest.len());
        } else if rest.starts_with("/*") {
            at += rest.find("*/").map_or(rest.len(), |end| end + 2);
        } else if blank == 0 {
            return at;
        }
    }
}

/// The token at or after `at`.
fn token(text: &str, at: usize) -> (Token, Range<usize>) {
    let at = skip(text, at);
    let rest = &text[at..];
    let Some(first) = rest.chars().next() else { return (Token::End, text.len()..text.len()) };
    let run = |from: usize| from + rest[from..].find(|c| !names(c)).unwrap_or(rest.len() - from);
    let second = rest[first.len_utf8()..].chars().next();
    let (kind, len) = match first {
        '0'..='9' => (Token::Number, number(rest)),
        '.' if second.is_some_and(|c| c.is_ascii_digit()) => (Token::Number, number(rest)),
        '"' | '\'' => {
            let mut escaped = false;
            let end = rest.char_indices().skip(1).find(|&(_, c)| {
                let ends = !escaped && (c == first || c == '\n');
                escaped = !escaped && c == '\\';
                ends
            });
            match end {
                Some((end, c)) if c == first => (Token::String, end + 1),
                end => (Token::Illegal, end.map_or(rest.len(), |(end, _)| end)),
            }
        }
        '`' if !rest[1..].contains('`') => return (Token::End, text.len()..text.len()),
        '`' => (Token::Template, 1),
        '#' if second.is_some_and(names) => (Token::Name, run(1)),
        c if names(c) => {
            let len = run(0);
            (if KEYWORDS.contains(&&rest[..len]) { Token::Keyword } else { Token::Name }, len)
        }
        _ => match PUNCTUATORS.iter().find(|mark| rest.starts_with(**mark)) {
            Some(mark) if !matches!(first, '#' | '@') => (Token::Punctuator, mark.len()),
            _ => (Token::Illegal, first.len_utf8()),
        },
    };
    (kind, at..at + len)
}

fn number(rest: &str) -> usize {
    let digits = |from: usize| from + rest[from..].find(|c: char| !c.is_ascii_digit() && c != '_').unwrap_or(rest.len() - from);
    if rest.len() > 1 && matches!(rest.as_bytes()[1] | 32, b'x' | b'o' | b'b') {
        return 2 + rest[2..].find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(rest.len() - 2);
    }
    let whole = digits(0);
    if rest[whole..].starts_with('.') { digits(whole + 1) } else { whole }
}

/// The token that ends before `at`: a word, or one character.
fn before(text: &str, at: usize) -> Range<usize> {
    let head = text[..at].trim_end();
    let word = head.len() - head.chars().rev().take_while(|&c| names(c)).map(char::len_utf8).sum::<usize>();
    let start = if word == head.len() { head.char_indices().next_back().map_or(0, |(at, _)| at) } else { word };
    start..head.len()
}

/// Where the bracket is that `at` is in, or with `closed` the one the bracket before it closes.
fn opener(text: &str, at: usize) -> Option<usize> {
    let mut depth = 0;
    for (at, byte) in text.as_bytes()[..at].iter().enumerate().rev() {
        match byte {
            b')' | b']' | b'}' => depth += 1,
            b'(' | b'[' | b'{' if depth == 0 => return Some(at),
            b'(' | b'[' | b'{' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Whether the `(` at `open` starts the arguments of a call.
fn calls(text: &str, open: usize) -> bool {
    let name = before(text, open);
    let callee = &text[name.clone()];
    if &text[before(text, name.start)] == "function" {
        return false;
    }
    callee.ends_with([')', ']']) || (callee.ends_with(names) && (!KEYWORDS.contains(&callee) || callee == "super" || callee == "import"))
}

/// `of` or `in`: the kind of the loop whose head `at` is in, and where it says so.
fn loop_kind(text: &str, at: usize) -> Range<usize> {
    let mut place = at;
    loop {
        let (kind, range) = token(text, place);
        match kind {
            Token::End => return range,
            Token::Name | Token::Keyword if matches!(&text[range.clone()], "of" | "in") => return range,
            _ => place = range.end,
        }
    }
}

/// V8's `ReportUnexpectedTokenAt`.
fn unexpected(text: &str, at: usize, strict: bool) -> Said {
    let (kind, range) = token(text, at);
    let shown = &text[range.clone()];
    let message = match kind {
        Token::End => "Unexpected end of input".into(),
        Token::Number if text[range.end..].starts_with(names) && !text[range.end..].starts_with('n') => "Invalid or unexpected token".into(),
        Token::Number => "Unexpected number".into(),
        Token::String => "Unexpected string".into(),
        Token::Template => "Unexpected template string".into(),
        Token::Illegal if text[range.start..].starts_with("\\u") => return ("Invalid Unicode escape sequence".into(), range.start..range.start),
        Token::Illegal => "Invalid or unexpected token".into(),
        Token::Name if matches!(shown, "enum" | "await") => "Unexpected reserved word".into(),
        Token::Name if strict && crate::modules::strict_reserved(shown) => "Unexpected strict mode reserved word".into(),
        Token::Name => format!("Unexpected identifier '{shown}'").into(),
        Token::Keyword | Token::Punctuator => format!("Unexpected token '{shown}'").into(),
    };
    (message, range)
}

/// A declaration where only a statement may be.
fn misplaced(text: &str, at: usize, strict: bool) -> Said {
    let (_, range) = token(text, at);
    let message = match &text[range.clone()] {
        "function" if strict => "In strict mode code, functions can only be declared at top level or inside a block.",
        "function" if text[token(text, range.end).1].starts_with('*') => "Generators can only be declared at the top level or inside a block.",
        "function" => "In non-strict mode code, functions can only be declared at top level, inside a block, or as the body of an if statement.",
        "async" => "Async functions can only be declared at the top level or inside a block.",
        "let" | "const" => "Lexical declaration cannot appear in a single-statement context",
        _ => return unexpected(text, at, strict),
    };
    (message.into(), range)
}

/// An escape in a string or template that starts at `at`.
fn bad_escape(text: &str, at: usize) -> Said {
    let mut place = at;
    while let Some(found) = text[place..].find('\\') {
        let start = place + found;
        let rest = &text[start + 1..];
        let digits = |from: usize| rest[from.min(rest.len())..].find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(rest.len() - from.min(rest.len()));
        if rest.starts_with('x') && digits(1) < 2 {
            return ("Invalid hexadecimal escape sequence".into(), start..(start + 4).min(text.len()));
        }
        if rest.starts_with("u{") {
            let digits = digits(2);
            let value = u32::from_str_radix(&rest[2..2 + digits], 16).unwrap_or(u32::MAX);
            if digits > 0 && value > 0x10_ffff {
                return ("Undefined Unicode code-point".into(), start..start + 3 + digits);
            }
            if digits == 0 || !rest[2 + digits..].starts_with('}') {
                return ("Invalid Unicode escape sequence".into(), start..start + 3 + digits);
            }
        } else if rest.starts_with('u') && digits(1) < 4 {
            return ("Invalid Unicode escape sequence".into(), start..(start + 2 + digits(1)).min(text.len()));
        }
        place = start + 1 + rest.chars().next().map_or(0, char::len_utf8);
    }
    ("Invalid or unexpected token".into(), at..at)
}

/// Assigning, updating or looping over what is no variable.
fn bad_target(text: &str, range: Range<usize>) -> Said {
    let previous = &text[before(text, range.start)];
    let update = |place: &str| matches!(place, "++" | "--");
    let message = if matches!(&text[range.clone()], "eval" | "arguments") {
        "Unexpected eval or arguments in strict mode"
    } else if previous.ends_with(['+', '-']) && update(&text[range.start.saturating_sub(2)..range.start]) {
        "Invalid left-hand side expression in prefix operation"
    } else if update(&text[token(text, range.end).1]) {
        "Invalid left-hand side expression in postfix operation"
    } else if matches!(&text[token(text, range.end).1], "of" | "in") {
        "Invalid left-hand side in for-loop"
    } else {
        "Invalid left-hand side in assignment"
    };
    (message.into(), range)
}

/// A `break` or `continue` with nowhere to go.
fn bad_jump(text: &str, at: usize) -> Said {
    let (_, range) = token(text, at);
    let continues = &text[range.clone()] == "continue";
    let same_line = !text[range.end..].trim_start_matches([' ', '\t']).starts_with('\n');
    let (kind, label) = token(text, range.end);
    if kind == Token::Name && same_line {
        let name = &text[label.clone()];
        let known = text[..range.start].match_indices(name).any(|(at, _)| text[skip(text, at + name.len())..].starts_with(':'));
        let message = match continues && known {
            true => format!("Illegal continue statement: '{name}' does not denote an iteration statement"),
            false => format!("Undefined label '{name}'"),
        };
        return (message.into(), label);
    }
    (if continues { "Illegal continue statement: no surrounding iteration statement" } else { "Illegal break statement" }.into(), range)
}

/// Where a statement should have ended.
fn unended(text: &str, at: usize, expression: Option<Range<usize>>, strict: bool) -> Said {
    let previous = before(text, at);
    let (kind, next) = token(text, at);
    match &text[previous.clone()] {
        "await" => return ("await is only valid in async functions and the top level bodies of modules".into(), previous),
        "let" if kind == Token::Name || text[next.clone()].starts_with(['[', '{']) => {
            return ("Lexical declaration cannot appear in a single-statement context".into(), previous);
        }
        // `try {}` alone, which swc reports as this too.
        "}" => {
            if let Some(open) = opener(text, previous.start)
                && &text[before(text, open)] == "try"
            {
                return ("Missing catch or finally after try".into(), previous);
            }
        }
        _ => {}
    }
    let assigns = kind == Token::Punctuator && text[next.clone()].ends_with('=') && !matches!(&text[next.clone()], "==" | "===" | "!=" | "!==" | "<=" | ">=");
    if let Some(expression) = expression.filter(|_| assigns) {
        return ("Invalid left-hand side in assignment".into(), expression);
    }
    // A number V8 reads as one token with what follows it.
    if kind == Token::Number && next.start == previous.end && text[previous.clone()].starts_with('0') {
        return ("Invalid or unexpected token".into(), previous);
    }
    unexpected(text, at, strict)
}

/// V8's message for `kind`, which swc found at `range` of `text`, and where V8 finds it;
/// `None` when it has no other than swc's.
pub(crate) fn of(kind: &SyntaxError, text: &str, range: Range<usize>, strict: bool) -> Option<Said> {
    let at = range.start;
    if let SyntaxError::WithLabel { inner, .. } = kind {
        return of(inner.kind(), text, range, strict);
    }
    let here = |message: &'static str| Some((message.into(), range.clone()));
    let next = |message: &'static str| Some((message.into(), token(text, at).1));
    Some(match kind {
        SyntaxError::Eof => ("Unexpected end of input".into(), text.len()..text.len()),
        SyntaxError::Expected(..) | SyntaxError::ExpectedIdent | SyntaxError::InvalidExpr | SyntaxError::TS1003 | SyntaxError::TS1109 => {
            let previous = before(text, at);
            let (token, place) = token(text, at);
            if matches!(&text[previous.clone()], "#" | "@") {
                return Some(("Invalid or unexpected token".into(), previous));
            }
            if (&text[previous.clone()] == "function" && text[place].starts_with('(')) || text[..at].trim_end().ends_with("function (") {
                let start = text[..at].rfind("function")?;
                return Some(("Function statements require a function name".into(), start..start + 8));
            }
            if matches!(kind, SyntaxError::Expected(..))
                && opener(text, at).is_some_and(|open| text[open..].starts_with('(') && calls(text, open))
            {
                return Some(("missing ) after argument list".into(), previous));
            }
            if matches!(kind, SyntaxError::InvalidExpr | SyntaxError::TS1109) {
                // Reported past `()` that is no arrow function's.
                let head = text[..at].trim_end();
                if head.ends_with("()") && !head[..head.len() - 2].trim_end().ends_with(names) {
                    return Some(("Unexpected token ')'".into(), head.len() - 1..head.len()));
                }
                // An operator that swc took for a name.
                if token == Token::End && matches!(&text[previous.clone()], "in" | "instanceof") {
                    return Some(unexpected(text, previous.start, strict));
                }
            }
            unexpected(text, at, strict)
        }
        SyntaxError::Unexpected { .. } | SyntaxError::UnexpectedTokenWithSuggestions { .. } => {
            let (found, place) = token(text, at);
            if &text[place.clone()] == "let" {
                return Some(("let is disallowed as a lexically bound name".into(), place));
            }
            // A pattern in an object pattern: `let {a: 1} = b`.
            let pattern = matches!(&text[before(text, at)], ":")
                && opener(text, at).is_some_and(|open| matches!(&text[before(text, open)], "let" | "const" | "var" | "(" | ","));
            if pattern && matches!(found, Token::Number | Token::String) {
                return Some(("Invalid destructuring assignment target".into(), place));
            }
            unexpected(text, at, strict)
        }
        SyntaxError::ExpectedSemi | SyntaxError::TS1005 => unended(text, at, None, strict),
        SyntaxError::ExpectedSemiForExprStmt { expr } => {
            // Spans count from the start of all files: only the length is known here.
            let len = (expr.hi.0 - expr.lo.0) as usize;
            let end = text[..at].trim_end().len();
            unended(text, at, Some(end.saturating_sub(len)..end), strict)
        }
        SyntaxError::ImportRequiresOneOrTwoArgs => return here("import() requires a specifier"),
        SyntaxError::TS1009 => {
            let comma = text[..at + 1].rfind(',')?;
            unexpected(text, comma + 1, strict)
        }
        SyntaxError::EmptyParenExpr => unexpected(text, token(text, at).1.end, strict),
        SyntaxError::SpreadInParenExpr => {
            let start = text[..at + 1].rfind("...")?;
            ("Unexpected token '...'".into(), start..start + 3)
        }
        SyntaxError::ConstDeclarationsRequireInitialization | SyntaxError::PatVarWithoutInit => {
            return here(match text[at..].starts_with(['{', '[']) {
                true => "Missing initializer in destructuring declaration",
                false => "Missing initializer in const declaration",
            });
        }
        SyntaxError::IdentAfterNum => {
            let digits = text[..at].trim_end_matches(|c: char| c.is_ascii_hexdigit() || matches!(c, '.' | '_' | 'x' | 'X')).len();
            ("Invalid or unexpected token".into(), digits..at)
        }
        SyntaxError::ExpectedDigit { .. } => ("Invalid or unexpected token".into(), text[..at].trim_end_matches(names).len()..at),
        SyntaxError::UnterminatedStrLit => {
            let end = at + text[at..].find('\n').unwrap_or(text.len() - at);
            ("Invalid or unexpected token".into(), at..end)
        }
        SyntaxError::UnterminatedTpl => ("Unexpected end of input".into(), text.len()..text.len()),
        SyntaxError::UnterminatedBlockComment | SyntaxError::UnexpectedChar { .. } | SyntaxError::Hash => return here("Invalid or unexpected token"),
        SyntaxError::UnterminatedRegExp => return here("Invalid regular expression: missing /"),
        SyntaxError::DuplicatedRegExpFlags(_) | SyntaxError::UnknownRegExpFlags | SyntaxError::UnicodeEscapeInRegExpFlags => {
            return here("Invalid regular expression flags");
        }
        SyntaxError::ExpectedUnicodeEscape if !text[at..].starts_with("\\u") => ("Invalid or unexpected token".into(), at..at + 1),
        SyntaxError::BadCharacterEscapeSequence { .. }
        | SyntaxError::InvalidStrEscape
        | SyntaxError::InvalidUnicodeEscape
        | SyntaxError::ExpectedUnicodeEscape => bad_escape(text, at),
        SyntaxError::EscapeInReservedWord { .. } => return here("Keyword must not contain escaped characters"),
        SyntaxError::NumericSeparatorIsAllowedOnlyBetweenTwoDigits => {
            let twice = text[at..].find("__").filter(|found| text[at..at + found].chars().all(names));
            match twice {
                Some(found) => ("Only one underscore is allowed as numeric separator".into(), at + found + 1..at + found + 2),
                None => {
                    let end = at + text[at..].find(|c| !names(c)).unwrap_or(text.len() - at);
                    ("Numeric separators are not allowed at the end of numeric literals".into(), end..end)
                }
            }
        }
        SyntaxError::LegacyOctal => return here("Octal literals are not allowed in strict mode."),
        SyntaxError::LegacyDecimal => return here("Decimals with leading zeros are not allowed in strict mode."),
        SyntaxError::WithInStrict => return next("Strict mode code may not include a with statement"),
        SyntaxError::TS1102 => return here("Delete of an unqualified identifier in strict mode."),
        SyntaxError::TS1100 | SyntaxError::EvalAndArgumentsInStrict => return here("Unexpected eval or arguments in strict mode"),
        SyntaxError::InvalidIdentInStrict(name) if &**name != "enum" => return here("Unexpected strict mode reserved word"),
        SyntaxError::ReservedWordInImport | SyntaxError::ExportExpectFrom(_) => return here("Unexpected reserved word"),
        SyntaxError::InvalidIdentInStrict(_) | SyntaxError::InvalidIdentInAsync => return here("Unexpected reserved word"),
        SyntaxError::TS2406 | SyntaxError::InvalidAssignTarget => bad_target(text, range),
        SyntaxError::NotSimpleAssign | SyntaxError::InvalidPat => return here("Invalid destructuring assignment target"),
        SyntaxError::AssignProperty => return here("Invalid shorthand property initializer"),
        SyntaxError::ReturnNotAllowed => return next("Illegal return statement"),
        SyntaxError::TS1105 | SyntaxError::TS1107 | SyntaxError::TS1115 | SyntaxError::TS1116 => bad_jump(text, at),
        SyntaxError::DuplicateLabel(name) => (format!("Label '{name}' has already been declared").into(), range),
        SyntaxError::ImportExportInScript | SyntaxError::NonTopLevelImportExport => match token(text, at).1 {
            place if &text[place.clone()] == "import" => ("Cannot use import statement outside a module".into(), place),
            _ => unexpected(text, at, strict),
        },
        SyntaxError::ImportMetaInScript => {
            let start = at + text[at..].find("meta")?;
            ("Cannot use 'import.meta' outside a module".into(), start..start + 4)
        }
        SyntaxError::InvalidNewTarget => {
            let start = at + text[at..].find("target")?;
            ("new.target expression is not allowed here".into(), start..start + 6)
        }
        SyntaxError::InvalidSuper | SyntaxError::InvalidSuperCall => return next("'super' keyword unexpected here"),
        SyntaxError::GetterParam => return here("Getter must not have any formal parameters."),
        SyntaxError::SetterParam | SyntaxError::SetterParamRequired => return here("Setter must have exactly one formal parameter."),
        SyntaxError::RestPatInSetter => return here("Setter function argument must not be a rest parameter"),
        SyntaxError::DuplicateConstructor => return next("A class may only have one constructor"),
        SyntaxError::ConstructorAccessor => {
            let start = at + text[at..].find("constructor").unwrap_or(0);
            ("Class constructor may not be an accessor".into(), start..start + 11)
        }
        SyntaxError::GeneratorConstructor => return here("Class constructor may not be a generator"),
        SyntaxError::AsyncConstructor => return here("Class constructor may not be an async method"),
        SyntaxError::PropertyNamedConstructor => return here("Classes may not have a field named 'constructor'"),
        SyntaxError::PrivateConstructor => return here("Classes may not have a private field named '#constructor'"),
        SyntaxError::MultipleDefault { .. } => {
            let start = text[..at].rfind("default").unwrap_or(at);
            ("More than one default clause in switch statement".into(), start..start + 7)
        }
        SyntaxError::LineBreakInThrow => ("Illegal newline after throw".into(), before(text, at)),
        SyntaxError::NullishCoalescingWithLogicalOp => {
            let place = ["||", "&&", "??"].iter().filter_map(|mark| text[range.clone()].rfind(mark)).max()?;
            unexpected(text, at + place, strict)
        }
        SyntaxError::UnaryInExp { .. } => {
            return here("Unary operator used immediately before exponentiation expression. Parenthesis must be used to disambiguate operator precedence");
        }
        SyntaxError::DeclNotAllowed | SyntaxError::LabelledGeneratorOrAsync | SyntaxError::LabelledFunctionInStrict => misplaced(text, at, strict),
        SyntaxError::TooManyVarInForInHead => {
            let kind = &text[loop_kind(text, at)];
            (format!("Invalid left-hand side in for-{kind} loop: Must have a single binding.").into(), range)
        }
        SyntaxError::VarInitializerInForInHead => {
            let kind = &text[loop_kind(text, at)];
            (format!("for-{kind} loop variable declaration may not have an initializer.").into(), range)
        }
        SyntaxError::TS1106 => return here("The left-hand side of a for-of loop may not be 'async'."),
        SyntaxError::AwaitForStmt => {
            let place = loop_kind(text, at);
            unexpected(text, place.start, strict)
        }
        SyntaxError::AwaitInFunction | SyntaxError::TopLevelAwaitInScript => {
            return next("await is only valid in async functions and the top level bodies of modules");
        }
        SyntaxError::YieldParamInGen => return here("Yield expression not allowed in formal parameter"),
        SyntaxError::AwaitParamInAsync => return here("Illegal await-expression in formal parameters of async function"),
        SyntaxError::NonLastRestParam | SyntaxError::CommaAfterRestElement | SyntaxError::TS1014 => {
            let end = range.end.max(at);
            let message = match opener(text, at) {
                Some(open) if text[open..].starts_with('(') => "Rest parameter must be last formal parameter",
                _ => "Rest element must be last element",
            };
            (message.into(), end..end)
        }
        SyntaxError::TS1048 => return here("Rest parameter may not have a default initializer"),
        SyntaxError::OptChainCannotFollowConstructorCall => return here("Invalid optional chain from new expression"),
        SyntaxError::TaggedTplInOptChain => return here("Invalid tagged template on optional chain"),
        _ => return None,
    })
}

/// What V8 throws for `error`, which is about a file that starts at `start` of swc's positions.
pub(crate) fn thrown(error: &swc_ecma_parser::error::Error, start: u32, text: &str, strict: bool) -> Option<crate::Thrown> {
    use swc_common::Spanned;
    let place = |position: u32| (position.saturating_sub(start) as usize).min(text.len());
    let span = error.span();
    let (lo, hi) = (place(span.lo.0), place(span.hi.0));
    let range = if lo.cmp(&hi) == Ordering::Greater { lo..lo } else { lo..hi };
    if !text.is_char_boundary(range.start) || !text.is_char_boundary(range.end) {
        return None;
    }
    let (message, range) = of(error.kind(), text, range, strict)?;
    // What was found by looking around may end past the text.
    let range = match text.get(range.clone()) {
        Some(_) => range,
        None => lo..lo,
    };
    Some(crate::Thrown { code: None, message: message.into_owned(), type_error: false, range: Some(range), ..Default::default() })
}
