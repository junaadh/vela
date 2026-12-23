//! `Date`'s link to the system: the clock, the local time zone (from the system's
//! zone database, with `jiff`) and string parsing. The rest of `Date` (its fields,
//! arithmetic and formats) is the prelude's (builtins/date.ts).

mod parse;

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

/// The instant `time` ms after 1970, or the nearest one the zone database covers.
fn instant(time: f64) -> Timestamp {
    let (min, max) = (Timestamp::MIN.as_millisecond(), Timestamp::MAX.as_millisecond());
    Timestamp::from_millisecond((time as i64).clamp(min, max)).unwrap_or(Timestamp::UNIX_EPOCH)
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

impl Fields {
    /// Writes the field `unit` asks for. The numbers are those of `FIELD` in
    /// internal/intl/date_pattern.ts.
    fn write(&self, unit: u16, out: &mut Vec<u16>) {
        const MONTHS: [&str; 12] = [
            "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
        ];
        const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
        let hour = self.ms / 3_600_000;
        let (minute, second, ms) = (self.ms / 60_000 % 60, self.ms / 1000 % 60, self.ms % 1000);
        let name = |out: &mut Vec<u16>, name: &str, len: usize| out.extend(name.bytes().take(len).map(u16::from));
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
            _ => {}
        }
    }
}

/// `n` in at least `width` digits.
fn digits(out: &mut Vec<u16>, n: i64, width: u32) {
    let mut place = 10_i64.pow(width - 1);
    while n / place >= 10 {
        place *= 10;
    }
    while place > 0 {
        out.push(b'0' as u16 + (n / place % 10) as u16);
        place /= 10;
    }
}

/// `GMT+5:30`, or with `long` `GMT+05:30`, for `minutes` ahead of UTC.
fn offset_text(out: &mut Vec<u16>, minutes: i64, long: bool) {
    out.extend(if minutes < 0 { "GMT-" } else { "GMT+" }.bytes().map(u16::from));
    let minutes = minutes.abs();
    digits(out, minutes / 60, if long { 2 } else { 1 });
    if long || minutes % 60 != 0 {
        out.push(u16::from(b':'));
        digits(out, minutes % 60, 2);
    }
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
        let zone = if id == Val::UNDEFINED {
            self.zone().clone()
        } else {
            match TimeZone::get(&String::from_utf16_lossy(&self.to_units(pool, id)?)) {
                Ok(zone) => zone,
                Err(_) => return Ok(Val::UNDEFINED),
            }
        };
        let info = zone.to_offset_info(instant(time));
        let (offset, daylight) = (i64::from(info.offset().seconds()), info.dst().is_dst());
        let local = time as i64 + offset * 1000;
        let (days, ms) = (local.div_euclid(MS_PER_DAY as i64), local.rem_euclid(MS_PER_DAY as i64));
        let (year, month, day) = civil(days);
        // A year before 1 is written as its year of the era.
        let year = if year < 1 { 1 - year } else { year };
        let at = Fields { year, month, day, weekday: (days + 4).rem_euclid(7), ms };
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
                if name.is_empty() { offset_text(&mut out, offset / 60, long) } else { out.extend(name) }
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
        let since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |elapsed| elapsed.as_millis() as f64);
        Val::num(since)
    }
}
