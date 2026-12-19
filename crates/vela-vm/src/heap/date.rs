//! `Date`'s link to the system: the clock, the local time zone (from the system's
//! zone database, with `jiff`) and string parsing. The rest of `Date` (its fields,
//! arithmetic and formats) is the prelude's (builtins/date.ts).

use super::Heap;
use crate::RunError;
use crate::value::{Pool, Val};
use jiff::Timestamp;
use jiff::tz::TimeZone;

const MS_PER_DAY: f64 = 86_400_000.0;

/// Days from 1970-01-01 to the first of month `month` (0-based, may be past 11) of
/// `year`: MakeDay with day 1.
fn days_to_month(year: f64, month: f64) -> f64 {
    let year = year + (month / 12.0).floor();
    let month = month.rem_euclid(12.0) as usize;
    let leap = (year % 4.0 == 0.0 && year % 100.0 != 0.0) || year % 400.0 == 0.0;
    const BEFORE: [f64; 12] = [
        0.0, 31.0, 59.0, 90.0, 120.0, 151.0, 181.0, 212.0, 243.0, 273.0, 304.0, 334.0,
    ];
    let from_year = 365.0 * (year - 1970.0) + ((year - 1969.0) / 4.0).floor()
        - ((year - 1901.0) / 100.0).floor()
        + ((year - 1601.0) / 400.0).floor();
    from_year + BEFORE[month] + if leap && month > 1 { 1.0 } else { 0.0 }
}

/// The year, month (from 1) and day of the month that is `days` after 1970-01-01, in
/// years that start in March, so that a leap day is the last of one.
fn civil(days: i64) -> (i64, i64, i64) {
    const ERA: i64 = 146_097; // 400 years
    let days = days + 719_468; // from 0000-03-01
    let day = days.rem_euclid(ERA);
    let year = (day - day / 1460 + day / 36_524 - day / (ERA - 1)) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let date = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    (year + days.div_euclid(ERA) * 400 + i64::from(month <= 2), month, date)
}

/// `toISOString`'s text for a finite time value.
pub(crate) fn iso_text(time: f64) -> String {
    let time = time as i64;
    let (days, ms) = (time.div_euclid(MS_PER_DAY as i64), time.rem_euclid(MS_PER_DAY as i64));
    let (year, month, date) = civil(days);
    let year = match year {
        0..=9999 => format!("{year:04}"),
        _ => format!("{}{:06}", if year < 0 { '-' } else { '+' }, year.abs()),
    };
    let (hour, minute, second) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60);
    format!("{year}-{month:02}-{date:02}T{hour:02}:{minute:02}:{second:02}.{:03}Z", ms % 1000)
}

/// A date and time, as read from a string, before its zone applies.
#[derive(Default)]
struct Fields {
    year: f64,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    millisecond: u32,
    /// Minutes east of UTC; `None`: local time.
    offset: Option<i32>,
}

impl Fields {
    fn time(&self) -> Option<f64> {
        // Any day to 31, as V8 reads them: February 30 is March 2.
        if self.month == 0 || self.month > 12 || self.day == 0 || self.day > 31 {
            return None;
        }
        if self.hour > 24
            || (self.hour == 24 && (self.minute, self.second, self.millisecond) != (0, 0, 0))
        {
            return None;
        }
        if self.minute > 59 || self.second > 59 {
            return None;
        }
        let day = days_to_month(self.year, f64::from(self.month - 1)) + f64::from(self.day - 1);
        let within = f64::from(self.hour) * 3_600_000.0
            + f64::from(self.minute) * 60_000.0
            + f64::from(self.second) * 1000.0
            + f64::from(self.millisecond);
        Some(day * MS_PER_DAY + within)
    }
}

/// `count` digits at the front of `text`, advancing it.
fn digits(text: &mut &[u8], count: usize) -> Option<u32> {
    if text.len() < count || !text[..count].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let value = text[..count]
        .iter()
        .fold(0, |n, d| n * 10 + u32::from(d - b'0'));
    *text = &text[count..];
    Some(value)
}

fn eat(text: &mut &[u8], byte: u8) -> bool {
    if text.first() == Some(&byte) {
        *text = &text[1..];
        true
    } else {
        false
    }
}

/// The date time string format: `YYYY-MM-DDTHH:mm:ss.sssZ` and its shorter forms.
/// A date alone is UTC; a date and time without an offset is local.
fn parse_iso(text: &str) -> Option<Fields> {
    let mut s = text.as_bytes();
    let mut fields = Fields {
        month: 1,
        day: 1,
        ..Fields::default()
    };
    fields.year = match s.first() {
        Some(b'+' | b'-') => {
            let negative = s[0] == b'-';
            s = &s[1..];
            let year = digits(&mut s, 6)?;
            if negative && year == 0 {
                return None;
            }
            if negative {
                -f64::from(year)
            } else {
                f64::from(year)
            }
        }
        _ => f64::from(digits(&mut s, 4)?),
    };
    if eat(&mut s, b'-') {
        fields.month = digits(&mut s, 2)?;
        if eat(&mut s, b'-') {
            fields.day = digits(&mut s, 2)?;
        }
    }
    fields.offset = Some(0);
    if eat(&mut s, b'T') {
        fields.offset = None;
        fields.hour = digits(&mut s, 2)?;
        if !eat(&mut s, b':') {
            return None;
        }
        fields.minute = digits(&mut s, 2)?;
        if eat(&mut s, b':') {
            fields.second = digits(&mut s, 2)?;
            if eat(&mut s, b'.') {
                let count = s.iter().take_while(|d| d.is_ascii_digit()).count();
                if count == 0 {
                    return None;
                }
                let mut fraction = &s[..count.min(3)];
                let scale = [100, 10, 1];
                fields.millisecond = (0..fraction.len())
                    .map(|i| u32::from(fraction[i] - b'0') * scale[i])
                    .sum();
                fraction = &s[count..];
                s = fraction;
            }
        }
        if eat(&mut s, b'Z') {
            fields.offset = Some(0);
        } else if let Some(&sign @ (b'+' | b'-')) = s.first() {
            s = &s[1..];
            let hours = digits(&mut s, 2)?;
            if !eat(&mut s, b':') {
                return None;
            }
            let minutes = digits(&mut s, 2)?;
            if hours > 23 || minutes > 59 {
                return None;
            }
            let offset = (hours * 60 + minutes) as i32;
            fields.offset = Some(if sign == b'-' { -offset } else { offset });
        }
    }
    s.is_empty().then_some(fields)
}

/// One piece of a date string in the forms browsers accept besides the standard one
/// (`Dec 13 2026 10:00:00 GMT+0500`, `12/13/2026`, `Sun, 13 Dec 2026 02:42:05 GMT`).
#[derive(Clone, Copy, PartialEq)]
enum Token {
    Number(u32, usize),
    Word(usize, usize),
    Sign(u8),
    Symbol(u8),
}

fn tokens(text: &str) -> Option<Vec<Token>> {
    let s = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if c.is_ascii_digit() {
            let start = i;
            while i < s.len() && s[i].is_ascii_digit() {
                i += 1;
            }
            let value = text[start..i].parse::<u32>().ok()?;
            out.push(Token::Number(value, i - start));
        } else if c.is_ascii_alphabetic() {
            let start = i;
            while i < s.len() && s[i].is_ascii_alphabetic() {
                i += 1;
            }
            out.push(Token::Word(start, i));
        } else if c == b'(' {
            // A comment: `(Maldives Time)`.
            let mut depth = 0;
            while i < s.len() {
                match s[i] {
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    _ => {}
                }
                i += 1;
                if depth == 0 {
                    break;
                }
            }
        } else {
            match c {
                b'+' | b'-' => out.push(Token::Sign(c)),
                b':' | b'/' | b'.' => out.push(Token::Symbol(c)),
                b' ' | b',' | b'\t' | b'\n' | b'\r' => {}
                _ => return None,
            }
            i += 1;
        }
    }
    Some(out)
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const DAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

/// The forms browsers accept besides the standard one, as V8's legacy parser reads them.
fn parse_legacy(text: &str) -> Option<Fields> {
    let tokens = tokens(text)?;
    let mut fields = Fields::default();
    let mut numbers: Vec<(u32, usize)> = Vec::new();
    let mut month_name: Option<u32> = None;
    let mut time: Vec<u32> = Vec::new();
    let mut millisecond = None;
    let mut pm: Option<bool> = None;
    let mut i = 0;
    while i < tokens.len() {
        match tokens[i] {
            Token::Number(value, width) => {
                if tokens.get(i + 1) == Some(&Token::Symbol(b':')) && time.is_empty() {
                    // A time: `h:mm`, `h:mm:ss`, `h:mm:ss.sss`.
                    time.push(value);
                    i += 1;
                    while tokens.get(i) == Some(&Token::Symbol(b':')) {
                        match tokens.get(i + 1) {
                            Some(&Token::Number(part, _)) if time.len() < 3 => time.push(part),
                            _ => return None,
                        }
                        i += 2;
                    }
                    if tokens.get(i) == Some(&Token::Symbol(b'.')) && time.len() == 3 {
                        match tokens.get(i + 1) {
                            Some(&Token::Number(part, w)) => {
                                let scaled = match w {
                                    1 => part * 100,
                                    2 => part * 10,
                                    3 => part,
                                    _ => text_prefix(part, w),
                                };
                                millisecond = Some(scaled);
                                i += 2;
                            }
                            _ => return None,
                        }
                    }
                    continue;
                }
                numbers.push((value, width));
            }
            Token::Word(start, end) => {
                let word = text[start..end].to_ascii_lowercase();
                if word == "am" || word == "pm" {
                    pm = Some(word == "pm");
                } else if matches!(word.as_str(), "z" | "ut" | "utc" | "gmt") {
                    fields.offset = Some(0);
                } else if let Some(offset) = us_zone(&word) {
                    fields.offset = Some(offset);
                } else if word.len() >= 3
                    && let Some(m) = MONTHS.iter().position(|m| word.starts_with(m))
                {
                    month_name = Some(m as u32 + 1);
                } else {
                    // Day names, a `T` between date and time, and words before the date
                    // are ignored; any other word is not a date.
                    let day_name = word.len() >= 3 && DAYS.iter().any(|d| word.starts_with(d));
                    let separator = word == "t" && !numbers.is_empty();
                    let leading = numbers.is_empty() && time.is_empty() && month_name.is_none();
                    if !(day_name || separator || leading) {
                        return None;
                    }
                }
            }
            Token::Sign(sign) => {
                let after_zone = fields.offset.is_some() || !time.is_empty();
                match tokens.get(i + 1) {
                    Some(&Token::Number(value, width)) if after_zone => {
                        let mut minutes = if width <= 2 {
                            value * 60
                        } else {
                            value / 100 * 60 + value % 100
                        };
                        i += 2;
                        if tokens.get(i) == Some(&Token::Symbol(b':'))
                            && let Some(&Token::Number(m, _)) = tokens.get(i + 1)
                        {
                            minutes = value * 60 + m;
                            i += 2;
                        }
                        let minutes = minutes as i32;
                        let base = fields.offset.unwrap_or(0);
                        fields.offset = Some(base + if sign == b'-' { -minutes } else { minutes });
                        continue;
                    }
                    // A date's separator: `2026-12-13`.
                    Some(Token::Number(..)) if sign == b'-' && !numbers.is_empty() => {}
                    _ => return None,
                }
            }
            Token::Symbol(b'/' | b'.') => {}
            Token::Symbol(_) => return None,
        }
        i += 1;
    }
    let year_like = |&(value, width): &(u32, usize)| width >= 3 || value > 31;
    let (year, month, day) = match (month_name, numbers.as_slice()) {
        (Some(month), [a, b]) if year_like(a) => (*a, month, b.0),
        (Some(month), [a, b]) => (*b, month, a.0),
        (Some(month), [a]) if year_like(a) => (*a, month, 1),
        (None, [a, b, c]) if year_like(a) => (*a, b.0, c.0),
        (None, [a, b, c]) => (*c, a.0, b.0),
        _ => return None,
    };
    fields.year = f64::from(match year.0 {
        y if year.1 <= 2 && y < 50 => y + 2000,
        y if year.1 <= 2 && y < 100 => y + 1900,
        y => y,
    });
    fields.month = month;
    fields.day = day;
    if let Some(&hour) = time.first() {
        fields.hour = hour;
        fields.minute = time.get(1).copied().unwrap_or(0);
        fields.second = time.get(2).copied().unwrap_or(0);
    }
    fields.millisecond = millisecond.unwrap_or(0);
    match pm {
        Some(_) if fields.hour == 0 || fields.hour > 12 => return None,
        Some(true) if fields.hour < 12 => fields.hour += 12,
        Some(false) if fields.hour == 12 => fields.hour = 0,
        _ => {}
    }
    Some(fields)
}

/// The first three digits of a `width`-digit fraction.
fn text_prefix(value: u32, width: usize) -> u32 {
    value / 10u32.pow((width - 3) as u32)
}

/// The North American zones browsers name: minutes east of UTC.
fn us_zone(word: &str) -> Option<i32> {
    Some(match word {
        "est" => -300,
        "edt" => -240,
        "cst" => -360,
        "cdt" => -300,
        "mst" => -420,
        "mdt" => -360,
        "pst" => -480,
        "pdt" => -420,
        _ => return None,
    })
}

impl Heap {
    fn zone(&mut self) -> &TimeZone {
        self.zone
            .get_or_insert_with(|| TimeZone::try_system().unwrap_or(TimeZone::UTC))
    }

    /// The milliseconds the local zone is ahead of UTC at `time`: a UTC time, or with
    /// `local` a local one (in a gap or an overlap, the offset before the change).
    pub(crate) fn date_offset(&mut self, time: Val, local: Val) -> Result<Val, RunError> {
        let time = time.as_num().unwrap_or(f64::NAN);
        if !time.is_finite() {
            return Ok(Val::num(0.0));
        }
        let clamped = time.clamp(
            Timestamp::MIN.as_millisecond() as f64,
            Timestamp::MAX.as_millisecond() as f64,
        ) as i64;
        let Ok(at) = Timestamp::from_millisecond(clamped) else {
            return Ok(Val::num(0.0));
        };
        let zone = self.zone().clone();
        if local.truthy() {
            let civil = TimeZone::UTC.to_datetime(at);
            if let Ok(utc) = zone.to_ambiguous_timestamp(civil).compatible() {
                return Ok(Val::num((clamped - utc.as_millisecond()) as f64));
            }
        }
        Ok(Val::num(f64::from(zone.to_offset(at).seconds()) * 1000.0))
    }

    /// The local zone's abbreviation at UTC time `time` (`EST`, `+05`).
    pub(crate) fn date_zone_name(&mut self, pool: Pool<'_>, time: Val) -> Result<Val, RunError> {
        let _ = pool;
        let time = time.as_num().unwrap_or(0.0);
        let clamped = time.clamp(
            Timestamp::MIN.as_millisecond() as f64,
            Timestamp::MAX.as_millisecond() as f64,
        ) as i64;
        let at = Timestamp::from_millisecond(clamped).unwrap_or(Timestamp::UNIX_EPOCH);
        let zone = self.zone().clone();
        let name: Vec<u16> = zone
            .to_offset_info(at)
            .abbreviation()
            .encode_utf16()
            .collect();
        self.alloc_str(&name)
    }

    /// `Date.parse(text)`: the standard format, else the forms browsers accept; NaN
    /// when neither reads it.
    pub(crate) fn date_parse(&mut self, pool: Pool<'_>, text: Val) -> Result<Val, RunError> {
        let units = self.to_units(pool, text)?;
        let text = String::from_utf16_lossy(&units);
        let text = text.trim();
        let Some(fields) = parse_iso(text).or_else(|| parse_legacy(text)) else {
            return Ok(Val::num(f64::NAN));
        };
        let Some(time) = fields.time() else {
            return Ok(Val::num(f64::NAN));
        };
        let utc = match fields.offset {
            Some(minutes) => time - f64::from(minutes) * 60_000.0,
            None => {
                let offset = self
                    .date_offset(Val::num(time), Val::TRUE)?
                    .as_num()
                    .unwrap_or(0.0);
                time - offset
            }
        };
        Ok(Val::num(if utc.abs() <= 8.64e15 { utc } else { f64::NAN }))
    }

    /// `Date.now()`: milliseconds since 1970 by the system clock.
    pub(crate) fn date_now(&self) -> Val {
        let since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |elapsed| elapsed.as_millis() as f64);
        Val::num(since)
    }
}
