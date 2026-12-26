//! `Date`'s link to the system: the clock, the local time zone (from the system's
//! zone database, with `jiff`) and string parsing. The rest of `Date` (its fields,
//! arithmetic and formats) is the prelude's (builtins/date.ts).

mod parse;

use super::Heap;
use crate::RunError;
use crate::value::{Pool, V, Val, View, units};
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

/// UTC field `field` (0=FullYear, 1=Month, 2=Date, 3=Day, 4=Hours, 5=Minutes, 6=Seconds,
/// 7=Milliseconds) of a Date time value.
pub(crate) fn utc_field(time: f64, field: u8) -> f64 {
    if !time.is_finite() {
        return f64::NAN;
    }
    let t = time as i64;
    let days = t.div_euclid(MS_PER_DAY as i64);
    match field {
        0 => civil(days).0 as f64,
        1 => (civil(days).1 - 1) as f64,
        2 => civil(days).2 as f64,
        3 => (days + 4).rem_euclid(7) as f64,
        _ => {
            let ms = t.rem_euclid(MS_PER_DAY as i64);
            match field {
                4 => (ms / 3_600_000) as f64,
                5 => (ms / 60_000 % 60) as f64,
                6 => (ms / 1000 % 60) as f64,
                _ => (ms % 1000) as f64,
            }
        }
    }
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

/// The instant `time` ms after 1970, or the nearest one the zone database covers.
fn instant(time: f64) -> Timestamp {
    let (min, max) = (Timestamp::MIN.as_millisecond(), Timestamp::MAX.as_millisecond());
    Timestamp::from_millisecond((time as i64).clamp(min, max)).unwrap_or(Timestamp::UNIX_EPOCH)
}

/// `time`, or past what the zone database covers the same time in a year it does: the calendar,
/// and so what a zone's rule says of a day, repeats every 400 years.
fn cycled(time: f64) -> f64 {
    const CYCLE: f64 = 146_097.0 * MS_PER_DAY;
    let over = time - Timestamp::MAX.as_millisecond() as f64;
    if over < 0.0 { time } else { time - ((over / CYCLE).floor() + 1.0) * CYCLE }
}

/// The time values the local zone keeps one offset in, once it was asked for.
#[derive(Clone, Copy, Default)]
pub(super) struct ZoneSpan {
    from: f64,
    until: f64,
    /// In milliseconds ahead of UTC.
    offset: f64,
}

/// A local time, for [Heap::date_format].
struct Fields {
    year: i64,
    month: i64,
    day: i64,
    /// From Sunday.
    weekday: i64,
    /// Of the day.
    ms: i64,
}

/// The pattern's units for the zone's name, by the offset they fall back to: `GMT+5:30` and
/// `GMT+05:30`.
const ZONE_SHORT: u16 = 29;
const ZONE_LONG: u16 = 30;
/// The offset alone, `+0530`.
const ZONE_OFFSET: u16 = 31;

/// Output sink shared by the stack Latin-1 buffer and the `Vec<u16>` fallback.
trait FormatOut {
    fn push_byte(&mut self, b: u8) -> bool;
    fn push_bytes(&mut self, bytes: &[u8]) -> bool;
}

impl FormatOut for Vec<u16> {
    #[inline(always)]
    fn push_byte(&mut self, b: u8) -> bool {
        self.push(u16::from(b));
        true
    }
    #[inline(always)]
    fn push_bytes(&mut self, bytes: &[u8]) -> bool {
        self.extend(bytes.iter().map(|&b| u16::from(b)));
        true
    }
}

struct StackBytes {
    buf: [u8; 128],
    len: usize,
}

impl FormatOut for StackBytes {
    #[inline(always)]
    fn push_byte(&mut self, b: u8) -> bool {
        if self.len < self.buf.len() {
            self.buf[self.len] = b;
            self.len += 1;
            true
        } else {
            false
        }
    }
    #[inline(always)]
    fn push_bytes(&mut self, bytes: &[u8]) -> bool {
        let end = self.len + bytes.len();
        if end <= self.buf.len() {
            self.buf[self.len..end].copy_from_slice(bytes);
            self.len = end;
            true
        } else {
            false
        }
    }
}

impl Fields {
    /// Writes the field `unit` asks for. The numbers are those of `FIELD` in
    /// internal/intl/date_pattern.ts.
    fn write<O: FormatOut>(&self, unit: u16, out: &mut O) -> bool {
        const MONTHS: [&str; 12] = [
            "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
        ];
        const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
        let hour = self.ms / 3_600_000;
        let (minute, second, ms) = (self.ms / 60_000 % 60, self.ms / 1000 % 60, self.ms % 1000);
        let name = |out: &mut O, name: &str, len: usize| {
            let bytes = name.as_bytes();
            out.push_bytes(&bytes[..bytes.len().min(len)])
        };
        match unit {
            1 => digits(out, self.year, 1),
            2 => digits(out, self.year % 100, 2),
            3 => digits(out, self.month, 1),
            4 => digits(out, self.month, 2),
            5 => name(out, MONTHS[self.month as usize - 1], 9),
            6 => name(out, MONTHS[self.month as usize - 1], 3),
            7 => name(out, MONTHS[self.month as usize - 1], 1),
            8 => digits(out, self.day, 1),
            9 => digits(out, self.day, 2),
            10 => name(out, DAYS[self.weekday as usize], 9),
            11 => name(out, DAYS[self.weekday as usize], 3),
            12 => name(out, DAYS[self.weekday as usize], 1),
            13 => digits(out, hour % 12, 1),
            14 => digits(out, hour % 12, 2),
            15 => digits(out, (hour + 11) % 12 + 1, 1),
            16 => digits(out, (hour + 11) % 12 + 1, 2),
            17 => digits(out, hour, 1),
            18 => digits(out, hour, 2),
            19 => digits(out, (hour + 23) % 24 + 1, 1),
            20 => digits(out, (hour + 23) % 24 + 1, 2),
            21 => digits(out, minute, 1),
            22 => digits(out, minute, 2),
            23 => digits(out, second, 1),
            24 => digits(out, second, 2),
            25 => digits(out, ms / 100, 1),
            26 => digits(out, ms / 10, 2),
            27 => digits(out, ms, 3),
            28 => name(out, if hour < 12 { "AM" } else { "PM" }, 2),
            _ => true,
        }
    }
}

/// `n` in at least `width` digits.
fn digits<O: FormatOut>(out: &mut O, n: i64, width: u32) -> bool {
    let mut place = 10_i64.pow(width - 1);
    while n / place >= 10 {
        place *= 10;
    }
    while place > 0 {
        if !out.push_byte(b'0' + (n / place % 10) as u8) {
            return false;
        }
        place /= 10;
    }
    true
}

/// `GMT+5:30`, or with `long` `GMT+05:30`, for `seconds` ahead of UTC; seconds, where an
/// offset has them, follow (`GMT-0:44:30`).
fn offset_text<O: FormatOut>(out: &mut O, seconds: i64, long: bool) -> bool {
    if !out.push_bytes(if seconds < 0 { b"GMT-" } else { b"GMT+" }) {
        return false;
    }
    let seconds = seconds.abs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if !digits(out, hours, if long { 2 } else { 1 }) {
        return false;
    }
    if (long || minutes != 0 || seconds != 0) && !(out.push_byte(b':') && digits(out, minutes, 2)) {
        return false;
    }
    seconds == 0 || (out.push_byte(b':') && digits(out, seconds, 2))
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
        Ok(Val::num(if local.truthy() { self.offset_of_local(time) } else { self.offset_at(time) }))
    }

    /// The milliseconds the local zone is ahead of UTC at UTC time `time`; 0 when that is no time.
    fn offset_at(&mut self, time: f64) -> f64 {
        if time >= self.zone_span.from && time < self.zone_span.until {
            return self.zone_span.offset;
        }
        if !time.is_finite() {
            return 0.0;
        }
        let known = Timestamp::MAX.as_millisecond() as f64;
        if time >= known {
            return self.offset_at(cycled(time));
        }
        let at = instant(time);
        let zone = self.zone();
        let offset = f64::from(zone.to_offset(at).seconds()) * 1000.0;
        // From the change at `at` or before it.
        let after = at.checked_add(jiff::SignedDuration::from_nanos(1)).unwrap_or(at);
        let from = zone.preceding(after).next().map_or(f64::NEG_INFINITY, |change| change.timestamp().as_millisecond() as f64);
        let until = zone.following(at).next().map_or(known, |change| change.timestamp().as_millisecond() as f64);
        self.zone_span = ZoneSpan { from, until, offset };
        offset
    }

    /// [Self::offset_at] for a local time: in a gap or an overlap, the offset before the change.
    fn offset_of_local(&mut self, time: f64) -> f64 {
        if !time.is_finite() {
            return 0.0;
        }
        let offset = self.offset_at(time);
        // No change is as near as two offsets can differ.
        if time - 2.0 * MS_PER_DAY >= self.zone_span.from && time + 2.0 * MS_PER_DAY < self.zone_span.until {
            return offset;
        }
        let at = instant(cycled(time));
        let civil = TimeZone::UTC.to_datetime(at);
        match self.zone().to_ambiguous_timestamp(civil).compatible() {
            Ok(utc) => (at.as_millisecond() - utc.as_millisecond()) as f64,
            Err(_) => offset,
        }
    }

    /// Local field `field` (as [utc_field], and 8 for `getTimezoneOffset`) of a time value.
    pub(super) fn local_field(&mut self, time: f64, field: u8) -> f64 {
        if !time.is_finite() {
            return f64::NAN;
        }
        let offset = self.offset_at(time);
        if field == 8 { ((0.0 - offset) / 60_000.0).trunc() + 0.0 } else { utc_field(time + offset, field) }
    }

    /// What `Date.prototype.set*` (the `UTC` ones with `local` false) makes of time value
    /// `time` when given `values` for its fields from `first` on (0=FullYear, 1=Month,
    /// 2=Date, 3=Hours, ..., 6=Milliseconds). `None` for an invalid date, which the setter
    /// leaves alone (`setFullYear` starts it from +0).
    pub(super) fn time_set(&mut self, time: f64, first: usize, values: &[f64], local: bool) -> Option<f64> {
        let time = if time.is_nan() {
            (first == 0).then_some(0.0)?
        } else if local {
            time + self.offset_at(time)
        } else {
            time
        };
        let t = time as i64;
        let (days, ms) = (t.div_euclid(MS_PER_DAY as i64), t.rem_euclid(MS_PER_DAY as i64));
        let (year, month, date) = civil(days);
        let mut fields = [year, month - 1, date, ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000].map(|field| field as f64);
        fields[first..first + values.len()].copy_from_slice(values);
        if !fields.iter().all(|field| field.is_finite()) {
            return Some(f64::NAN);
        }
        let [year, month, date, hour, minute, second, ms] = fields.map(f64::trunc);
        Some(self.clipped(year, month, date, hour * 3_600_000.0 + minute * 60_000.0 + second * 1000.0 + ms, local))
    }

    /// MakeDay, MakeDate, UTC with `local`, and TimeClip, of whole fields.
    fn clipped(&mut self, year: f64, month: f64, date: f64, ms: f64, local: bool) -> f64 {
        // V8's limits.
        if year.abs() > 1e6 || month.abs() > 1e7 {
            return f64::NAN;
        }
        let time = (days_to_month(year, month) + date - 1.0) * MS_PER_DAY + ms;
        if !time.is_finite() {
            return f64::NAN;
        }
        let time = if local { time - self.offset_of_local(time) } else { time };
        // TimeClip.
        if time.abs() <= 8.64e15 { time.trunc() + 0.0 } else { f64::NAN }
    }

    /// The time value `new Date(year, month, ...)` has, or with `local` false `Date.UTC`'s.
    pub(super) fn time_of(&mut self, fields: &[f64], local: bool) -> f64 {
        let field = |at: usize, missing: f64| fields.get(at).copied().unwrap_or(missing);
        let all = [field(0, f64::NAN), field(1, 0.0), field(2, 1.0), field(3, 0.0), field(4, 0.0), field(5, 0.0), field(6, 0.0)];
        if !all.iter().all(|field| field.is_finite()) {
            return f64::NAN;
        }
        let [year, month, date, hour, minute, second, ms] = all.map(f64::trunc);
        let year = if (0.0..=99.0).contains(&year) { 1900.0 + year } else { year };
        self.clipped(year, month, date, hour * 3_600_000.0 + minute * 60_000.0 + second * 1000.0 + ms, local)
    }

    /// `[id, offset, daylight]` of the zone `id` names in any case, or the local one, at UTC
    /// time `time`: its name in the zone database, the milliseconds it is ahead of UTC, and
    /// whether that is daylight time. `undefined` for a name the database does not have.
    pub(crate) fn zone_info(&mut self, pool: Pool<'_>, id: Val, time: Val) -> Result<Val, RunError> {
        let zone = if id == Val::UNDEFINED {
            self.zone().clone()
        } else {
            let name = String::from_utf16_lossy(&self.to_units(pool, id)?);
            match TimeZone::get(&name) {
                Ok(zone) => zone,
                Err(_) => return Ok(Val::UNDEFINED),
            }
        };
        let info = zone.to_offset_info(instant(time.as_num().unwrap_or(0.0)));
        let offset = Val::num(f64::from(info.offset().seconds()) * 1000.0);
        let daylight = Val::bool(info.dst().is_dst());
        let name = match zone.iana_name() {
            Some(name) => self.alloc_bytes(name.as_bytes())?,
            None => Val::UNDEFINED,
        };
        self.new_array([name, offset, daylight].into_iter())
    }

    /// Resolves `id` to a `TimeZone`, caching the last named zone to avoid repeated lookups.
    fn named_zone(&mut self, pool: Pool<'_>, id: Val) -> Result<Option<TimeZone>, RunError> {
        if id == Val::UNDEFINED {
            return Ok(Some(self.zone().clone()));
        }
        if let V::Str(s) = id.unpack() {
            let found = match units(pool, self, s).ascii() {
                Some(ascii) => {
                    if let Some((cached_name, cached_tz)) = &self.cached_zone
                        && cached_name == ascii
                    {
                        return Ok(Some(cached_tz.clone()));
                    }
                    Some((ascii.to_owned(), TimeZone::get(ascii).ok()))
                }
                None => None,
            };
            if let Some((owned, resolved)) = found {
                return match resolved {
                    Some(zone) => {
                        self.cached_zone = Some((owned, zone.clone()));
                        Ok(Some(zone))
                    }
                    None => Ok(None),
                };
            }
        }
        let name = String::from_utf16_lossy(&self.to_units(pool, id)?);
        match TimeZone::get(&name) {
            Ok(zone) => {
                self.cached_zone = Some((name, zone.clone()));
                Ok(Some(zone))
            }
            Err(_) => Ok(None),
        }
    }

    /// `pattern` with its fields for UTC time `time` in the zone `id` names, or the local one:
    /// what a date reads as in en-US. Units below 32 are fields (see [Fields::write]), the others
    /// themselves; `names` is the zone's in standard and in daylight time, empty where that is
    /// its offset. `undefined` for invalid times, zones the database lacks and names
    /// from before the zone was set.
    pub(crate) fn date_format(&mut self, pool: Pool<'_>, id: Val, time: Val, pattern: Val, names: [Val; 2]) -> Result<Val, RunError> {
        let time = time.as_num().unwrap_or(f64::NAN);
        if !(time.abs() <= 8.64e15) {
            return Ok(Val::UNDEFINED);
        }
        let Some(zone) = self.named_zone(pool, id)? else {
            return Ok(Val::UNDEFINED);
        };
        let info = zone.to_offset_info(instant(time));
        let (offset, daylight) = (i64::from(info.offset().seconds()), info.dst().is_dst());
        let local = time as i64 + offset * 1000;
        let (days, ms) = (local.div_euclid(MS_PER_DAY as i64), local.rem_euclid(MS_PER_DAY as i64));
        let (year, month, day) = civil(days);
        // A year before 1 is written as its year of the era.
        let year = if year < 1 { 1 - year } else { year };
        let at = Fields { year, month, day, weekday: (days + 4).rem_euclid(7), ms };

        // Fast stack path for 1-byte patterns and zone names fitting in 128 bytes.
        let mut stack = StackBytes { buf: [0u8; 128], len: 0 };
        let fast = if let V::Str(pat_s) = pattern.unpack()
            && let View::One(pat_bytes) = units(pool, self, pat_s).view()
        {
            if self.zone_renamed && id == Val::UNDEFINED && pat_bytes.contains(&(ZONE_LONG as u8)) {
                return Ok(Val::UNDEFINED);
            }
            let mut ok = true;
            for &unit in pat_bytes {
                let u = u16::from(unit);
                let long = u == ZONE_LONG;
                if unit >= 32 {
                    ok = stack.push_byte(unit);
                } else if u == ZONE_OFFSET {
                    let minutes = (offset / 60).abs();
                    ok = stack.push_byte(if offset < 0 { b'-' } else { b'+' })
                        && digits(&mut stack, minutes / 60 * 100 + minutes % 60, 4);
                } else if u == ZONE_SHORT || long {
                    let zone_val = names[usize::from(daylight)];
                    if let V::Str(ns) = zone_val.unpack()
                        && let View::One(nbytes) = units(pool, self, ns).view()
                    {
                        ok = if nbytes.is_empty() {
                            offset_text(&mut stack, offset, long)
                        } else {
                            stack.push_bytes(nbytes)
                        };
                    } else {
                        ok = false;
                    }
                } else {
                    ok = at.write(u, &mut stack);
                }
                if !ok {
                    break;
                }
            }
            ok
        } else {
            false
        };
        if fast {
            return self.alloc_bytes(&stack.buf[..stack.len]);
        }

        let pattern = self.to_units(pool, pattern)?;
        if self.zone_renamed && id == Val::UNDEFINED && pattern.contains(&ZONE_LONG) {
            return Ok(Val::UNDEFINED);
        }
        let mut out: Vec<u16> = Vec::with_capacity(pattern.len() * 3);
        for unit in pattern {
            let long = unit == ZONE_LONG;
            if unit >= 32 {
                out.push(unit);
            } else if unit == ZONE_OFFSET {
                let minutes = (offset / 60).abs();
                out.push(u16::from(if offset < 0 { b'-' } else { b'+' }));
                digits(&mut out, minutes / 60 * 100 + minutes % 60, 4);
            } else if unit == ZONE_SHORT || long {
                let name = self.to_units(pool, names[usize::from(daylight)])?;
                if name.is_empty() { offset_text(&mut out, offset, long); } else { out.extend(name); }
            } else {
                at.write(unit, &mut out);
            }
        }
        self.alloc_str(&out)
    }

    /// Takes the zone `id` names as the local one: `process.env.TZ` was given it. `undefined`
    /// is the system's; a name that means nothing is UTC.
    pub(crate) fn set_zone(&mut self, pool: Pool<'_>, id: Val) -> Result<(), RunError> {
        self.zone_renamed = true;
        self.zone_span = ZoneSpan::default();
        self.zone = Some(if id == Val::UNDEFINED {
            // The variable is still in the process's own environment, where jiff would look.
            let link = std::fs::read_link("/etc/localtime").unwrap_or_default();
            let name = link.to_str().and_then(|path| path.split_once("zoneinfo/")).map_or("", |(_, name)| name);
            TimeZone::get(name).or_else(|_| TimeZone::try_system()).unwrap_or(TimeZone::UTC)
        } else {
            let name = String::from_utf16_lossy(&self.to_units(pool, id)?);
            let name = name.strip_prefix(':').unwrap_or(&name);
            // UTC without its name: Node calls it GMT+00:00.
            TimeZone::get(name).or_else(|_| TimeZone::posix(name)).or_else(|_| TimeZone::posix("XXX0")).unwrap_or(TimeZone::UTC)
        });
        Ok(())
    }

    /// `Date.parse(text)`; NaN when nothing reads it.
    pub(crate) fn date_parse(&mut self, pool: Pool<'_>, text: Val) -> Result<Val, RunError> {
        let units = self.to_units(pool, text)?;
        let Some(parsed) = parse::parse(&units) else {
            return Ok(Val::num(f64::NAN));
        };
        let day = days_to_month(f64::from(parsed.year), f64::from(parsed.month - 1)) + f64::from(parsed.day - 1);
        let time = day * MS_PER_DAY + f64::from(parsed.time);
        let utc = match parsed.offset {
            Some(seconds) => time - f64::from(seconds) * 1000.0,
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
        Val::num(vela_sys::clock::since_epoch().as_millis() as f64)
    }
}
