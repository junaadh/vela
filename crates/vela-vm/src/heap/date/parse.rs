//! `Date.parse`'s reading of a string: V8's parser (src/date/dateparser, BSD licence). The
//! standard format is tried first; what it leaves unread goes on as the older forms
//! browsers accept (`Dec 13 2026 10:00 GMT+0500`, `12/13/2026`, `1`).

/// A date and time as a string gives them. `month` is 1 to 12 and `day` 1 to 31, whatever
/// the month: February 30 is March 2.
pub(super) struct Parsed {
    pub year: i32,
    pub month: i32,
    pub day: i32,
    /// Milliseconds since midnight.
    pub time: i32,
    /// Seconds east of UTC; `None`: local time.
    pub offset: Option<i32>,
}

#[derive(Clone, Copy, PartialEq)]
enum Word {
    Month(i32),
    /// The hours `am` and `pm` add.
    HalfDay(i32),
    /// Hours east of UTC.
    Zone(i32),
    /// `Z`, a zone too.
    Z,
    /// `T`, between a date and a time.
    T,
    Other,
}

const WORDS: [(&[u8; 3], Word); 27] = [
    (b"jan", Word::Month(1)),
    (b"feb", Word::Month(2)),
    (b"mar", Word::Month(3)),
    (b"apr", Word::Month(4)),
    (b"may", Word::Month(5)),
    (b"jun", Word::Month(6)),
    (b"jul", Word::Month(7)),
    (b"aug", Word::Month(8)),
    (b"sep", Word::Month(9)),
    (b"oct", Word::Month(10)),
    (b"nov", Word::Month(11)),
    (b"dec", Word::Month(12)),
    (b"am\0", Word::HalfDay(0)),
    (b"pm\0", Word::HalfDay(12)),
    (b"ut\0", Word::Zone(0)),
    (b"utc", Word::Zone(0)),
    (b"z\0\0", Word::Z),
    (b"gmt", Word::Zone(0)),
    (b"cdt", Word::Zone(-5)),
    (b"cst", Word::Zone(-6)),
    (b"edt", Word::Zone(-4)),
    (b"est", Word::Zone(-5)),
    (b"mdt", Word::Zone(-6)),
    (b"mst", Word::Zone(-7)),
    (b"pdt", Word::Zone(-7)),
    (b"pst", Word::Zone(-8)),
    (b"t\0\0", Word::T),
];

#[derive(Clone, Copy, PartialEq)]
enum Token {
    /// A run of digits: its value (of nine digits at most) and how many there were.
    Number(i32, usize),
    /// `:`, `-`, `+`, `.` or `)`.
    Symbol(u8),
    Word(Word),
    Space,
    /// A character that means nothing, or text in parentheses.
    Unknown,
    End,
}

impl Token {
    /// The value of a number of exactly `digits` digits, in `range`.
    fn fixed(self, digits: usize, range: std::ops::RangeInclusive<i32>) -> Option<i32> {
        match self {
            Self::Number(value, length) if length == digits && range.contains(&value) => Some(value),
            _ => None,
        }
    }

    fn sign(self) -> Option<i32> {
        match self {
            Self::Symbol(b'+') => Some(1),
            Self::Symbol(b'-') => Some(-1),
            _ => None,
        }
    }
}

const fn space(unit: u16) -> bool {
    matches!(
        unit,
        9..=13 | 0x20 | 0xa0 | 0x1680 | 0x2000..=0x200a | 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000 | 0xfeff
    )
}

struct Scanner<'a> {
    rest: &'a [u16],
    /// The token `next` gives.
    peek: Token,
}

impl<'a> Scanner<'a> {
    fn new(text: &'a [u16]) -> Self {
        // V8 takes a NUL for the end.
        let end = text.iter().position(|&unit| unit == 0).unwrap_or(text.len());
        let mut scanner = Self { rest: &text[..end], peek: Token::End };
        scanner.next();
        scanner
    }

    fn next(&mut self) -> Token {
        let scanned = self.scan();
        std::mem::replace(&mut self.peek, scanned)
    }

    /// Takes how many units `belong` at the front.
    fn run(&mut self, belong: impl Fn(u16) -> bool) -> &'a [u16] {
        let length = self.rest.iter().take_while(|&&unit| belong(unit)).count();
        let (run, rest) = self.rest.split_at(length);
        self.rest = rest;
        run
    }

    fn scan(&mut self) -> Token {
        let Some(&first) = self.rest.first() else {
            return Token::End;
        };
        let digit = |unit: u16| (0x30..=0x39).contains(&unit);
        let letter = |unit: u16| unit >= u16::from(b'A') && !space(unit);
        if digit(first) {
            let digits = self.run(digit);
            let value = digits.iter().skip_while(|&&unit| unit == 0x30).take(9);
            return Token::Number(value.fold(0, |n, &unit| n * 10 + i32::from(unit) - 0x30), digits.len());
        }
        if letter(first) {
            let word = self.run(letter);
            let mut prefix = [0; 3];
            for (at, &unit) in prefix.iter_mut().zip(word) {
                // No word of the table has a unit past ASCII.
                *at = u8::try_from(unit).unwrap_or(b'?').to_ascii_lowercase();
            }
            let known = WORDS.iter().find(|(name, _)| **name == prefix).map_or(Word::Other, |&(_, word)| word);
            return Token::Word(match known {
                Word::Month(_) => known,
                _ if word.len() <= 3 => known,
                _ => Word::Other,
            });
        }
        if space(first) {
            self.run(space);
            return Token::Space;
        }
        if first == u16::from(b'(') {
            self.skip_parentheses();
            return Token::Unknown;
        }
        self.rest = &self.rest[1..];
        match u8::try_from(first) {
            Ok(symbol @ (b':' | b'-' | b'+' | b'.' | b')')) => Token::Symbol(symbol),
            _ => Token::Unknown,
        }
    }

    /// Text in parentheses, which nest, to the end when they do not close.
    fn skip_parentheses(&mut self) {
        let mut depth = 0;
        while let Some((&unit, rest)) = self.rest.split_first() {
            self.rest = rest;
            match u8::try_from(unit) {
                Ok(b'(') => depth += 1,
                Ok(b')') => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                return;
            }
        }
    }

    fn skip(&mut self, symbol: u8) -> bool {
        let found = self.peek == Token::Symbol(symbol);
        if found {
            self.next();
        }
        found
    }
}

/// The numbers of a date in the order they came.
#[derive(Default)]
struct Day {
    numbers: [i32; 3],
    count: usize,
    named_month: Option<i32>,
    standard: bool,
}

impl Day {
    #[must_use]
    fn add(&mut self, number: i32) -> bool {
        let Some(slot) = self.numbers.get_mut(self.count) else {
            return false;
        };
        *slot = number;
        self.count += 1;
        true
    }

    /// Year, month and day.
    fn read(&self) -> Option<(i32, i32, i32)> {
        if self.count == 0 {
            return None;
        }
        let day = |number: i32| (1..=31).contains(&number);
        // A missing number is 1.
        let mut numbers = [1; 3];
        numbers[..self.count].copy_from_slice(&self.numbers[..self.count]);
        let [a, b, c] = numbers;
        let (year, month, date) = match self.named_month {
            None if self.standard || !day(a) => (a, b, c),
            None => (c, a, b),
            Some(month) if !day(a) => (a, month, b),
            Some(month) => (b, month, a),
        };
        let year = match year {
            0..=49 if !self.standard => year + 2000,
            50..=99 if !self.standard => year + 1900,
            _ => year,
        };
        ((1..=12).contains(&month) && day(date)).then_some((year, month, date))
    }
}

/// Hour, minute, second and millisecond.
#[derive(Default)]
struct Time {
    numbers: [i32; 4],
    count: usize,
    half_day: Option<i32>,
}

impl Time {
    #[must_use]
    fn add(&mut self, number: i32) -> bool {
        let Some(slot) = self.numbers.get_mut(self.count) else {
            return false;
        };
        *slot = number;
        self.count += 1;
        true
    }

    /// Adds the last number there is.
    fn finish(&mut self, number: i32) {
        let _ = self.add(number);
        self.count = self.numbers.len();
    }

    fn expects(&self, number: i32) -> bool {
        match self.count {
            1 | 2 => (0..60).contains(&number),
            3 => (0..1000).contains(&number),
            _ => false,
        }
    }

    fn read(&self) -> Option<i32> {
        let [mut hour, minute, second, millisecond] = self.numbers;
        if let Some(more) = self.half_day {
            if hour > 12 {
                return None;
            }
            hour = hour % 12 + more;
        }
        let whole = (minute, second, millisecond) == (0, 0, 0);
        let within = hour < 24 && minute < 60 && second < 60 && millisecond < 1000;
        (within || (hour == 24 && whole)).then(|| ((hour * 60 + minute) * 60 + second) * 1000 + millisecond)
    }
}

#[derive(Default)]
struct Zone {
    sign: Option<i32>,
    hour: Option<i32>,
    minute: Option<i32>,
}

impl Zone {
    fn set(&mut self, hours: i32) {
        *self = Self { sign: Some(if hours < 0 { -1 } else { 1 }), hour: Some(hours.abs()), minute: Some(0) };
    }

    fn is_utc(&self) -> bool {
        (self.hour, self.minute) == (Some(0), Some(0))
    }

    fn read(&self) -> Option<i32> {
        self.sign.map(|sign| sign * (self.hour.unwrap_or(0) * 60 + self.minute.unwrap_or(0)) * 60)
    }
}

/// The first three digits of a fraction of a second.
fn milliseconds(number: i32, digits: usize) -> i32 {
    match digits {
        1 => number * 100,
        2 => number * 10,
        // Only nine digits were read.
        _ => number / 10_i32.pow(digits.min(9) as u32 - 3),
    }
}

/// What the standard format left.
enum Standard {
    /// Nothing: it was all in the format.
    Done,
    /// This token and those after it, for the older forms, which go on with what was read.
    Older(Token),
    /// The string is no date in any form.
    Invalid,
}

/// Reads `YYYY-MM-DDTHH:mm:ss.sssZ` and its shorter forms.
fn standard(scanner: &mut Scanner<'_>, day: &mut Day, time: &mut Time, zone: &mut Zone) -> Standard {
    if let Some(sign) = scanner.peek.sign() {
        let token = scanner.next();
        match scanner.peek {
            Token::Number(year, 6) if sign > 0 || year != 0 => {
                scanner.next();
                let _ = day.add(sign * year);
            }
            Token::Number(_, 6) => {
                scanner.next();
                return Standard::Older(token);
            }
            _ => return Standard::Older(token),
        }
    } else if let Token::Number(year, 4) = scanner.peek {
        scanner.next();
        let _ = day.add(year);
    } else {
        return Standard::Older(scanner.next());
    }
    for range in [1..=12, 1..=31] {
        if !scanner.skip(b'-') {
            break;
        }
        let Some(number) = scanner.peek.fixed(2, range) else {
            return Standard::Older(scanner.next());
        };
        scanner.next();
        let _ = day.add(number);
    }
    if scanner.peek == Token::Word(Word::T) {
        scanner.next();
        if standard_time(scanner, time, zone).is_none() {
            return Standard::Invalid;
        }
    } else if scanner.peek != Token::End {
        return Standard::Older(scanner.next());
    }
    // A date alone is UTC, a date and time local.
    if zone.hour.is_none() && time.count == 0 {
        zone.set(0);
    }
    day.standard = true;
    Standard::Done
}

fn standard_time(scanner: &mut Scanner<'_>, time: &mut Time, zone: &mut Zone) -> Option<()> {
    let mut number = |scanner: &mut Scanner<'_>, most: i32| {
        let number = scanner.peek.fixed(2, 0..=most)?;
        scanner.next();
        time.add(number).then_some(number)
    };
    // 24:00 is the end of the day, and no other time starts so.
    let most = if number(scanner, 24)? == 24 { 0 } else { 59 };
    scanner.skip(b':').then_some(())?;
    number(scanner, most)?;
    if scanner.skip(b':') {
        number(scanner, most)?;
        if scanner.skip(b'.') {
            let Token::Number(fraction, digits) = scanner.next() else {
                return None;
            };
            (most > 0 || fraction == 0).then_some(())?;
            let _ = time.add(milliseconds(fraction, digits));
        }
    }
    if scanner.peek == Token::Word(Word::Z) {
        scanner.next();
        zone.set(0);
    } else if let Some(sign) = scanner.peek.sign() {
        scanner.next();
        let (hour, minute) = if let Token::Number(both, 4) = scanner.peek {
            scanner.next();
            (both / 100, both % 100)
        } else {
            let hour = scanner.peek.fixed(2, 0..=23)?;
            scanner.next();
            scanner.skip(b':').then_some(())?;
            let minute = scanner.peek.fixed(2, 0..=59)?;
            scanner.next();
            (hour, minute)
        };
        (hour < 24 && minute < 60).then_some(())?;
        *zone = Zone { sign: Some(sign), hour: Some(hour), minute: Some(minute) };
    }
    (scanner.peek == Token::End).then_some(())
}

pub(super) fn parse(text: &[u16]) -> Option<Parsed> {
    let mut scanner = Scanner::new(text);
    let (mut day, mut time, mut zone) = (Day::default(), Time::default(), Zone::default());
    let mut token = match standard(&mut scanner, &mut day, &mut time, &mut zone) {
        Standard::Done => Token::End,
        Standard::Older(token) => token,
        Standard::Invalid => return None,
    };
    let mut numbered = day.count > 0;
    while token != Token::End {
        match token {
            Token::Number(number, _) => {
                numbered = true;
                older_number(&mut scanner, number, &mut day, &mut time, &mut zone)?;
            }
            Token::Word(Word::HalfDay(hours)) if time.count > 0 => time.half_day = Some(hours),
            Token::Word(Word::Month(month)) => {
                day.named_month = Some(month);
                scanner.skip(b'-');
            }
            Token::Word(Word::Zone(hours)) if numbered => zone.set(hours),
            Token::Word(Word::Z) if numbered => zone.set(0),
            // Any other word may only come before the first number, and not touch it.
            Token::Word(_) => {
                if numbered || matches!(scanner.peek, Token::Number(..)) {
                    return None;
                }
            }
            // An offset from UTC, after a zone's name or a time.
            Token::Symbol(b'+' | b'-') if zone.is_utc() || time.count > 0 => {
                zone.sign = token.sign();
                let (number, digits) = match scanner.peek {
                    Token::Number(number, digits) => {
                        scanner.next();
                        (number, digits)
                    }
                    _ => (0, 0),
                };
                numbered = true;
                (zone.hour, zone.minute) = match digits {
                    _ if scanner.peek == Token::Symbol(b':') => (Some(number), None),
                    1 | 2 => (Some(number), Some(0)),
                    3 | 4 => (Some(number / 100), Some(number % 100)),
                    _ => return None,
                };
            }
            Token::Symbol(b'+' | b'-' | b')') if numbered => return None,
            _ => {}
        }
        token = scanner.next();
    }
    let (year, month, date) = day.read()?;
    Some(Parsed { year, month, day: date, time: time.read()?, offset: zone.read() })
}

/// A number of the older forms: a part of a time, an offset's minutes, or a part of a date.
fn older_number(scanner: &mut Scanner<'_>, number: i32, day: &mut Day, time: &mut Time, zone: &mut Zone) -> Option<()> {
    if scanner.skip(b':') {
        if scanner.skip(b':') {
            // `10::30`: no minutes.
            (time.count == 0).then_some(())?;
            let _ = time.add(number) && time.add(0);
        } else {
            time.add(number).then_some(())?;
            scanner.skip(b'.');
        }
        return Some(());
    }
    if scanner.skip(b'.') && time.expects(number) {
        let _ = time.add(number);
        let Token::Number(fraction, digits) = scanner.next() else {
            return None;
        };
        time.finish(milliseconds(fraction, digits));
    } else if zone.hour.is_some() && zone.minute.is_none() && (0..60).contains(&number) {
        zone.minute = Some(number);
    } else if time.expects(number) {
        time.finish(number);
        let ends = matches!(scanner.peek, Token::End | Token::Space | Token::Word(Word::Z)) || scanner.peek.sign().is_some();
        ends.then_some(())?;
    } else {
        day.add(number).then_some(())?;
        scanner.skip(b'-');
    }
    Some(())
}
