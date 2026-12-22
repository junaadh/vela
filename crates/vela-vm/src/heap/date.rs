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
