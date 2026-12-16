//! What is wrong with JSON text, for a file the compiler reads and for `JSON.parse`.

/// Why the text of `units` is not JSON (RFC 8259, as `JSON.parse` reads it), in V8's words, if
/// it is not.
pub fn error(units: &[u16]) -> Option<String> {
    enum Problem {
        End,
        Token,
        At(&'static str),
    }
    struct Reader<'a> {
        units: &'a [u16],
        at: usize,
    }
    impl Reader<'_> {
        fn peek(&self) -> Option<u8> {
            // What is not ASCII is no part of JSON's grammar: any such byte does.
            self.units.get(self.at).map(|&unit| u8::try_from(unit).unwrap_or(0xff))
        }
        fn unexpected(&self) -> Problem {
            if self.at >= self.units.len() { Problem::End } else { Problem::Token }
        }
        fn white(&mut self) {
            while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
                self.at += 1;
            }
        }
        fn literal(&mut self, word: &str) -> Result<(), Problem> {
            for &expected in word.as_bytes() {
                if self.peek() != Some(expected) {
                    return Err(self.unexpected());
                }
                self.at += 1;
            }
            Ok(())
        }
        fn digits(&mut self, missing: &'static str) -> Result<(), Problem> {
            if !self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                return Err(Problem::At(missing));
            }
            while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                self.at += 1;
            }
            Ok(())
        }
        fn number(&mut self) -> Result<(), Problem> {
            if self.peek() == Some(b'-') {
                self.at += 1;
            }
            match self.peek() {
                Some(b'0') => {
                    self.at += 1;
                    if self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                        return Err(Problem::At("Unexpected number"));
                    }
                }
                _ => self.digits("No number after minus sign")?,
            }
            if self.peek() == Some(b'.') {
                self.at += 1;
                self.digits("Unterminated fractional number")?;
            }
            if matches!(self.peek(), Some(b'e' | b'E')) {
                self.at += 1;
                if matches!(self.peek(), Some(b'+' | b'-')) {
                    self.at += 1;
                }
                self.digits("Exponent part is missing a number")?;
            }
            Ok(())
        }
        fn string(&mut self) -> Result<(), Problem> {
            self.at += 1;
            loop {
                match self.peek() {
                    None => return Err(Problem::At("Unterminated string")),
                    Some(b'"') => {
                        self.at += 1;
                        return Ok(());
                    }
                    Some(b'\\') => {
                        self.at += 1;
                        match self.peek() {
                            Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => self.at += 1,
                            Some(b'u') => {
                                self.at += 1;
                                for _ in 0..4 {
                                    if !self.peek().is_some_and(|byte| byte.is_ascii_hexdigit()) {
                                        return Err(Problem::At("Bad Unicode escape"));
                                    }
                                    self.at += 1;
                                }
                            }
                            _ => return Err(Problem::At("Bad escaped character")),
                        }
                    }
                    Some(byte) if byte < 0x20 => return Err(Problem::At("Bad control character in string literal")),
                    Some(_) => self.at += 1,
                }
            }
        }
        fn value(&mut self) -> Result<(), Problem> {
            self.white();
            match self.peek() {
                Some(b'{') => {
                    self.at += 1;
                    self.white();
                    if self.peek() == Some(b'}') {
                        self.at += 1;
                        return Ok(());
                    }
                    let mut missing = "Expected property name or '}'";
                    loop {
                        self.white();
                        if self.peek() != Some(b'"') {
                            return Err(Problem::At(missing));
                        }
                        missing = "Expected double-quoted property name";
                        self.string()?;
                        self.white();
                        if self.peek() != Some(b':') {
                            return Err(Problem::At("Expected ':' after property name"));
                        }
                        self.at += 1;
                        self.value()?;
                        self.white();
                        match self.peek() {
                            Some(b',') => self.at += 1,
                            Some(b'}') => {
                                self.at += 1;
                                return Ok(());
                            }
                            _ => return Err(Problem::At("Expected ',' or '}' after property value")),
                        }
                    }
                }
                Some(b'[') => {
                    self.at += 1;
                    self.white();
                    if self.peek() == Some(b']') {
                        self.at += 1;
                        return Ok(());
                    }
                    loop {
                        self.value()?;
                        self.white();
                        match self.peek() {
                            Some(b',') => self.at += 1,
                            Some(b']') => {
                                self.at += 1;
                                return Ok(());
                            }
                            _ => return Err(Problem::At("Expected ',' or ']' after array element")),
                        }
                    }
                }
                Some(b'"') => self.string(),
                Some(b't') => self.literal("true"),
                Some(b'f') => self.literal("false"),
                Some(b'n') => self.literal("null"),
                Some(b'-' | b'0'..=b'9') => self.number(),
                _ => Err(self.unexpected()),
            }
        }
    }
    let mut reader = Reader { units, at: 0 };
    let problem = match reader.value() {
        Ok(()) => {
            reader.white();
            if reader.at == units.len() {
                return None;
            }
            Problem::At("Unexpected non-whitespace character after JSON")
        }
        Err(problem) => problem,
    };
    let at = reader.at;
    let shown = |from: usize, to: usize| String::from_utf16_lossy(&units[from..to]);
    Some(match problem {
        Problem::End => "Unexpected end of JSON input".into(),
        Problem::At(what) => {
            let newline = u16::from(b'\n');
            let line = units[..at].iter().filter(|&&unit| unit == newline).count() + 1;
            let column = at - units[..at].iter().rposition(|&unit| unit == newline).map_or(0, |found| found + 1) + 1;
            let what = if what.ends_with("JSON") { what.to_string() } else { format!("{what} in JSON") };
            format!("{what} at position {at} (line {line} column {column})")
        }
        Problem::Token => {
            // What `JSON.parse` was given was no text: V8 names the value.
            let whole = shown(0, units.len());
            if matches!(whole.as_str(), "NaN" | "Infinity" | "undefined" | "[object Object]") {
                return Some(format!("\"{whole}\" is not valid JSON"));
            }
            let token = shown(at, at + 1);
            // V8 quotes the whole text when short, else ten units each side of the token.
            const CONTEXT: usize = 10;
            let context = if units.len() < CONTEXT * 2 + 1 {
                format!("\"{whole}\"")
            } else {
                let from = at.saturating_sub(CONTEXT);
                let to = (at + CONTEXT).min(units.len());
                let prefix = if from == 0 { "" } else { "..." };
                let suffix = if to == units.len() { "" } else { "..." };
                format!("{prefix}\"{}\"{suffix}", shown(from, to))
            };
            format!("Unexpected token '{token}', {context} is not valid JSON")
        }
    })
}

#[cfg(test)]
mod tests {
    use super::error;

    fn json_error(text: &str) -> Option<String> {
        error(&text.encode_utf16().collect::<Vec<_>>())
    }

    #[test]
    fn errors_read_as_v8_writes_them() {
        let cases = [
            ("{\"a\" 1}", "Expected ':' after property name in JSON at position 5 (line 1 column 6)"),
            ("[1 2]", "Expected ',' or ']' after array element in JSON at position 3 (line 1 column 4)"),
            ("tru", "Unexpected end of JSON input"),
            ("\"abc", "Unterminated string in JSON at position 4 (line 1 column 5)"),
            ("\"a\\qb\"", "Bad escaped character in JSON at position 3 (line 1 column 4)"),
            ("\"a\\u12g4\"", "Bad Unicode escape in JSON at position 6 (line 1 column 7)"),
            ("\"a\tb\"", "Bad control character in string literal in JSON at position 2 (line 1 column 3)"),
            ("01", "Unexpected number in JSON at position 1 (line 1 column 2)"),
            ("1.", "Unterminated fractional number in JSON at position 2 (line 1 column 3)"),
            ("-", "No number after minus sign in JSON at position 1 (line 1 column 2)"),
            ("{\"a\":1} x", "Unexpected non-whitespace character after JSON at position 8 (line 1 column 9)"),
            ("", "Unexpected end of JSON input"),
            ("  ", "Unexpected end of JSON input"),
            ("{\"a\":1", "Expected ',' or '}' after property value in JSON at position 6 (line 1 column 7)"),
            ("[1,]", "Unexpected token ']', \"[1,]\" is not valid JSON"),
            ("{\"x\":\n  @}", "Unexpected token '@', \"{\"x\":\n  @}\" is not valid JSON"),
            ("xxxxxabcdefghijklmnopqrstuvwxyz0123456789", "Unexpected token 'x', \"xxxxxabcde\"... is not valid JSON"),
        ];
        for text in ["undefined", "[object Object]"] {
            assert_eq!(json_error(text), Some(format!("\"{text}\" is not valid JSON")));
        }
        for (text, message) in cases {
            assert_eq!(json_error(text).as_deref(), Some(message), "{text:?}");
        }
        // Lone surrogates, `__proto__` and any number are JSON.
        assert_eq!(json_error("{\"s\": \"\\ud800\", \"__proto__\": [1e400, -0, {}]}"), None);
    }
}
