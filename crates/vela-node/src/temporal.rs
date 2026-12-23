//! What is under `Temporal`: values of the `temporal` crate, which V8 uses too, on the
//! objects of the classes in lib/internal/temporal.ts. That reads arguments and options;
//! the functions here do the work and say why they refuse, in V8's words.

use std::any::{Any, TypeId};
use std::cmp::Ordering;
use temporal::error::ErrorKind as Refusal;
use temporal::fields::{CalendarFields, DateTimeFields, YearMonthCalendarFields, ZonedDateTimeFields};
use temporal::options::{
    DifferenceSettings, Disambiguation, DisplayCalendar, DisplayOffset, DisplayTimeZone, OffsetDisambiguation, Overflow,
    RelativeTo, RoundingIncrement, RoundingMode, RoundingOptions, ToStringRoundingOptions, Unit,
};
use temporal::parsers::Precision;
use temporal::partial::{PartialDate, PartialDateTime, PartialTime, PartialYearMonth, PartialZonedDateTime};
use temporal::provider::TransitionDirection;
use temporal::{
    Calendar, Duration, Instant, MonthCode, PlainDate, PlainDateTime, PlainMonthDay, PlainTime, PlainYearMonth, TemporalError,
    TemporalResult, TimeZone, UtcOffset, ZonedDateTime,
};
use vela_host::{ErrorKind, Registry};
use vela_vm::{Array, BigInt, Cx, FastGet, FastGetter, JsString, JsValue, Throw};

/// The classes, by the number JavaScript has for each.
const DATE: u32 = 1;
const TIME: u32 = 2;
const DATE_TIME: u32 = 3;
const ZONED: u32 = 4;
const DURATION: u32 = 5;
const INSTANT: u32 = 6;
const YEAR_MONTH: u32 = 7;
const MONTH_DAY: u32 = 8;

/// The places of a property bag's numbers in its array; NaN is one left out.
const YEAR: usize = 0;
const MONTH: usize = 1;
const DAY: usize = 2;
const ERA_YEAR: usize = 3;
const HOUR: usize = 4;
const OVERFLOW: usize = 10;
const DISAMBIGUATION: usize = 11;
const OFFSET: usize = 12;
const FIELDS: usize = 13;

type Numbers = Array;

fn refused(error: TemporalError) -> Throw {
    let kind = match error.kind() {
        Refusal::Type => ErrorKind::TypeError,
        Refusal::Range | Refusal::Syntax => ErrorKind::RangeError,
        Refusal::Generic | Refusal::Assert => ErrorKind::Error,
    };
    Throw::Error { kind, message: format!("Temporal error: {}", error.into_message()) }
}

fn out_of_range(what: &str) -> Throw {
    Throw::range_error(format!("Temporal error: {what}"))
}

/// The `T` that `value` carries.
fn carried<T: Any + Clone>(cx: &Cx, value: JsValue) -> Result<T, Throw> {
    cx.hosted::<T>(value).cloned().ok_or_else(|| Throw::type_error("Illegal invocation"))
}

fn made<T: Any>(cx: &mut Cx, value: TemporalResult<T>) -> Result<JsValue, Throw> {
    Ok(cx.new_hosted(value.map_err(refused)?)?.value())
}

/// A duration that was worked out, whose fields are JavaScript numbers: a large one is the
/// nearest there is.
fn made_duration(cx: &mut Cx, value: TemporalResult<Duration>) -> Result<JsValue, Throw> {
    const EXACT: u128 = 1 << 53;
    let value = value.map_err(refused)?;
    let (micros, nanos) = (value.microseconds(), value.nanoseconds());
    if value.milliseconds().unsigned_abs() < 1 << 53 && micros.unsigned_abs() < EXACT && nanos.unsigned_abs() < EXACT {
        return made(cx, Ok(value));
    }
    let rounded = Duration::new(
        value.years(),
        value.months(),
        value.weeks(),
        value.days(),
        value.hours(),
        value.minutes(),
        value.seconds(),
        value.milliseconds() as f64 as i64,
        micros as f64 as i128,
        nanos as f64 as i128,
    );
    made(cx, rounded)
}

fn kind(cx: &Cx, value: JsValue) -> u32 {
    let Some(id) = cx.host_type(value) else {
        return 0;
    };
    if id == TypeId::of::<PlainDate>() {
        DATE
    } else if id == TypeId::of::<PlainTime>() {
        TIME
    } else if id == TypeId::of::<PlainDateTime>() {
        DATE_TIME
    } else if id == TypeId::of::<ZonedDateTime>() {
        ZONED
    } else if id == TypeId::of::<Duration>() {
        DURATION
    } else if id == TypeId::of::<Instant>() {
        INSTANT
    } else if id == TypeId::of::<PlainYearMonth>() {
        YEAR_MONTH
    } else if id == TypeId::of::<PlainMonthDay>() {
        MONTH_DAY
    } else {
        0
    }
}

fn numbers(cx: &Cx, array: Numbers) -> Result<[f64; FIELDS], Throw> {
    let mut out = [f64::NAN; FIELDS];
    let len = cx.len(array)?.min(FIELDS);
    for (i, to) in out[..len].iter_mut().enumerate() {
        *to = cx.as_number(cx.index(array, i)?)?.unwrap_or(f64::NAN);
    }
    Ok(out)
}

fn overflow(id: f64) -> Overflow {
    if id == 1.0 { Overflow::Reject } else { Overflow::Constrain }
}

fn disambiguation(id: f64) -> Disambiguation {
    match id as i32 {
        1 => Disambiguation::Earlier,
        2 => Disambiguation::Later,
        3 => Disambiguation::Reject,
        _ => Disambiguation::Compatible,
    }
}

fn offset_option(id: f64) -> OffsetDisambiguation {
    match id as i32 {
        0 => OffsetDisambiguation::Use,
        1 => OffsetDisambiguation::Prefer,
        2 => OffsetDisambiguation::Ignore,
        _ => OffsetDisambiguation::Reject,
    }
}

const HOUR_UNIT: f64 = 6.0;
const DAY_UNIT: f64 = 7.0;

/// Numbered as the crate does: `auto` 0, nanoseconds 1 to years 10. -1 is none given.
fn unit(id: f64) -> Option<Unit> {
    (id >= 0.0).then(|| Unit::from(id as usize))
}

fn rounding_mode(id: f64) -> Option<RoundingMode> {
    Some(match id as i32 {
        0 => RoundingMode::Ceil,
        1 => RoundingMode::Floor,
        2 => RoundingMode::Expand,
        3 => RoundingMode::Trunc,
        4 => RoundingMode::HalfCeil,
        5 => RoundingMode::HalfFloor,
        6 => RoundingMode::HalfExpand,
        7 => RoundingMode::HalfTrunc,
        8 => RoundingMode::HalfEven,
        _ => return None,
    })
}

fn increment(value: f64) -> Result<Option<RoundingIncrement>, Throw> {
    RoundingIncrement::try_from(value).map(Some).map_err(refused)
}

fn rounding(largest: f64, smallest: f64, step: f64, mode: f64) -> Result<RoundingOptions, Throw> {
    let mut options = RoundingOptions::default();
    options.largest_unit = unit(largest);
    options.smallest_unit = unit(smallest);
    options.increment = increment(step)?;
    options.rounding_mode = rounding_mode(mode);
    Ok(options)
}

fn calendar(id: Option<String>) -> Result<Calendar, Throw> {
    match id {
        None => Ok(Calendar::default()),
        Some(id) => Calendar::try_from_utf8(id.as_bytes()).map_err(|_| out_of_range(&format!("Unknown calendar type {id}."))),
    }
}

fn time_zone(id: &str) -> Result<TimeZone, Throw> {
    TimeZone::try_from_str(id).map_err(refused)
}

/// `value` as a field that holds up to `max`. What does not fit is brought in range when
/// it may be, for the crate to bring in the field's own.
fn narrow(value: f64, max: f64, overflow: Overflow) -> Result<Option<u16>, Throw> {
    if value.is_nan() {
        return Ok(None);
    }
    if overflow == Overflow::Reject && !(0.0..=max).contains(&value) {
        return Err(out_of_range("Integer out of range."));
    }
    Ok(Some(value.clamp(0.0, max) as u16))
}

fn byte(value: f64, overflow: Overflow) -> Result<Option<u8>, Throw> {
    Ok(narrow(value, 255.0, overflow)?.map(|value| value as u8))
}

fn whole(value: f64) -> Option<i32> {
    (!value.is_nan()).then_some(value as i32)
}

fn calendar_fields(numbers: &[f64; FIELDS], month_code: Option<String>, era: Option<String>) -> Result<CalendarFields, Throw> {
    let overflow = overflow(numbers[OVERFLOW]);
    let mut fields = CalendarFields::new();
    fields.year = whole(numbers[YEAR]);
    fields.month = byte(numbers[MONTH], overflow)?;
    fields.month_code = month_code.map(|code| MonthCode::try_from_utf8(code.as_bytes())).transpose().map_err(refused)?;
    fields.day = byte(numbers[DAY], overflow)?;
    fields.era = era.map(|era| era.parse().map_err(|_| out_of_range("Invalid era."))).transpose()?;
    fields.era_year = whole(numbers[ERA_YEAR]);
    Ok(fields)
}

fn month_fields(fields: CalendarFields) -> YearMonthCalendarFields {
    let mut out = YearMonthCalendarFields::new();
    out.year = fields.year;
    out.month = fields.month;
    out.month_code = fields.month_code;
    out.era = fields.era;
    out.era_year = fields.era_year;
    out
}

fn time_fields(numbers: &[f64; FIELDS]) -> Result<PartialTime, Throw> {
    let overflow = overflow(numbers[OVERFLOW]);
    let small = |at: usize| narrow(numbers[HOUR + at], 65535.0, overflow);
    Ok(PartialTime::new()
        .with_hour(byte(numbers[HOUR], overflow)?)
        .with_minute(byte(numbers[HOUR + 1], overflow)?)
        .with_second(byte(numbers[HOUR + 2], overflow)?)
        .with_millisecond(small(3)?)
        .with_microsecond(small(4)?)
        .with_nanosecond(small(5)?))
}

fn utc_offset(text: Option<String>) -> Result<Option<UtcOffset>, Throw> {
    text.map(|text| UtcOffset::from_utf8(text.as_bytes())).transpose().map_err(refused)
}

fn duration(numbers: &[f64; FIELDS]) -> Result<Duration, Throw> {
    let big = |at: usize| {
        let value = numbers[at];
        // The first number an i128 does not hold.
        if value.abs() < 170_141_183_460_469_231_731_687_303_715_884_105_728.0 {
            Ok(value as i128)
        } else {
            Err(out_of_range("Duration field out of range."))
        }
    };
    let field = |at: usize| i64::try_from(big(at)?).map_err(|_| out_of_range("Duration field out of range."));
    Duration::new(field(0)?, field(1)?, field(2)?, field(3)?, field(4)?, field(5)?, field(6)?, field(7)?, big(8)?, big(9)?).map_err(refused)
}

fn nanoseconds(value: &BigInt) -> Result<i128, Throw> {
    i128::try_from(value).map_err(|_| out_of_range("Nanoseconds out of range."))
}

/// A property's value, before it is one of JavaScript's.
enum Property {
    Undefined,
    Number(f64),
    Flag(bool),
    Text(String),
    Big(i128),
}

impl<T: Into<f64>> From<Option<T>> for Property {
    fn from(value: Option<T>) -> Self {
        value.map_or(Property::Undefined, |value| Property::Number(value.into()))
    }
}

/// The properties a date has in its calendar.
macro_rules! date_property {
    ($value:expr, $id:expr) => {
        match $id {
            0 => $value.era().map_or(Property::Undefined, |era| Property::Text(era.to_string())),
            1 => $value.era_year().into(),
            2 => Property::Number($value.year().into()),
            3 => Property::Number($value.month().into()),
            4 => Property::Text($value.month_code().as_str().to_string()),
            5 => Property::Number($value.day().into()),
            6 => Property::Number($value.day_of_week().into()),
            7 => Property::Number($value.day_of_year().into()),
            8 => $value.week_of_year().into(),
            9 => $value.year_of_week().into(),
            10 => Property::Number($value.days_in_week().into()),
            11 => Property::Number($value.days_in_month().into()),
            12 => Property::Number($value.days_in_year().into()),
            13 => Property::Number($value.months_in_year().into()),
            14 => Property::Flag($value.in_leap_year()),
            _ => Property::Text($value.calendar().identifier().to_string()),
        }
    };
}

macro_rules! time_property {
    ($value:expr, $id:expr) => {
        Property::Number(match $id {
            16 => $value.hour().into(),
            17 => $value.minute().into(),
            18 => $value.second().into(),
            19 => $value.millisecond().into(),
            20 => $value.microsecond().into(),
            _ => $value.nanosecond().into(),
        })
    };
}

fn zoned_property(value: &ZonedDateTime, id: u32) -> Result<Property, Throw> {
    Ok(match id {
        0..=15 => date_property!(value, id),
        16..=21 => time_property!(value, id),
        22 => Property::Number(value.epoch_milliseconds() as f64),
        23 => Property::Big(value.epoch_nanoseconds().0),
        24 => Property::Text(value.offset()),
        25 => Property::Number(value.offset_nanoseconds() as f64),
        26 => Property::Number(value.hours_in_day().map_err(refused)?),
        _ => Property::Text(value.time_zone().identifier().map_err(refused)?),
    })
}

/// Years to nanoseconds, in the order of their ids.
fn duration_fields(value: &Duration) -> [f64; 10] {
    [
        value.years() as f64,
        value.months() as f64,
        value.weeks() as f64,
        value.days() as f64,
        value.hours() as f64,
        value.minutes() as f64,
        value.seconds() as f64,
        value.milliseconds() as f64,
        value.microseconds() as f64,
        value.nanoseconds() as f64,
    ]
}

fn duration_property(value: &Duration, id: u32) -> Property {
    match duration_fields(value).get(id as usize) {
        Some(&field) => Property::Number(field),
        None if id == 10 => Property::Number(f64::from(value.sign() as i8)),
        None => Property::Flag(value.is_zero()),
    }
}

/// Formats a whole-minute UTC offset in nanoseconds as `±HH:MM` on the stack.
fn fast_offset(ns: i64) -> FastGet {
    if ns % 60_000_000_000 != 0 {
        return FastGet::Miss;
    }
    let sign = if ns < 0 { b'-' } else { b'+' };
    let mins = (ns / 60_000_000_000).unsigned_abs();
    let h = mins / 60;
    let m = mins % 60;
    if h >= 100 {
        return FastGet::Miss;
    }
    let mut buf = [0u8; 16];
    buf[0] = sign;
    buf[1] = b'0' + (h / 10) as u8;
    buf[2] = b'0' + (h % 10) as u8;
    buf[3] = b':';
    buf[4] = b'0' + (m / 10) as u8;
    buf[5] = b'0' + (m % 10) as u8;
    FastGet::Bytes(buf, 6)
}

/// Fast getter function pointer for primitive and short-string properties of a hosted
/// Temporal value. Returns `None` for BigInt properties, which use the JS/host path.
fn fast_getter(of: u32, id: u32) -> Option<FastGetter> {
    macro_rules! date_get {
        ($T:ty) => {
            match id {
                0 => Some(|a| a.downcast_ref::<$T>().map_or(FastGet::Miss, |v| v.era().map_or(FastGet::Undefined, |e| FastGet::bytes(e.as_bytes())))),
                1 => Some(|a| a.downcast_ref::<$T>().map_or(FastGet::Miss, |v| v.era_year().map_or(FastGet::Undefined, |y| FastGet::Number(y.into())))),
                2 => Some(|a| a.downcast_ref::<$T>().map_or(FastGet::Miss, |v| FastGet::Number(v.year().into()))),
                3 => Some(|a| a.downcast_ref::<$T>().map_or(FastGet::Miss, |v| FastGet::Number(v.month().into()))),
                4 => Some(|a| a.downcast_ref::<$T>().map_or(FastGet::Miss, |v| FastGet::bytes(v.month_code().as_str().as_bytes()))),
                5 => Some(|a| a.downcast_ref::<$T>().map_or(FastGet::Miss, |v| FastGet::Number(v.day().into()))),
                6 => Some(|a| a.downcast_ref::<$T>().map_or(FastGet::Miss, |v| FastGet::Number(v.day_of_week().into()))),
                7 => Some(|a| a.downcast_ref::<$T>().map_or(FastGet::Miss, |v| FastGet::Number(v.day_of_year().into()))),
                8 => Some(|a| a.downcast_ref::<$T>().map_or(FastGet::Miss, |v| v.week_of_year().map_or(FastGet::Undefined, |w| FastGet::Number(w.into())))),
                9 => Some(|a| a.downcast_ref::<$T>().map_or(FastGet::Miss, |v| v.year_of_week().map_or(FastGet::Undefined, |y| FastGet::Number(y.into())))),
                10 => Some(|a| a.downcast_ref::<$T>().map_or(FastGet::Miss, |v| FastGet::Number(v.days_in_week().into()))),
                11 => Some(|a| a.downcast_ref::<$T>().map_or(FastGet::Miss, |v| FastGet::Number(v.days_in_month().into()))),
                12 => Some(|a| a.downcast_ref::<$T>().map_or(FastGet::Miss, |v| FastGet::Number(v.days_in_year().into()))),
                13 => Some(|a| a.downcast_ref::<$T>().map_or(FastGet::Miss, |v| FastGet::Number(v.months_in_year().into()))),
                14 => Some(|a| a.downcast_ref::<$T>().map_or(FastGet::Miss, |v| FastGet::Bool(v.in_leap_year()))),
                15 => Some(|a| a.downcast_ref::<$T>().map_or(FastGet::Miss, |v| FastGet::bytes(v.calendar().identifier().as_bytes()))),
                _ => None,
            }
        };
    }
    macro_rules! time_get {
        ($T:ty) => {
            match id {
                16 => Some(|a| a.downcast_ref::<$T>().map_or(FastGet::Miss, |v| FastGet::Number(v.hour().into()))),
                17 => Some(|a| a.downcast_ref::<$T>().map_or(FastGet::Miss, |v| FastGet::Number(v.minute().into()))),
                18 => Some(|a| a.downcast_ref::<$T>().map_or(FastGet::Miss, |v| FastGet::Number(v.second().into()))),
                19 => Some(|a| a.downcast_ref::<$T>().map_or(FastGet::Miss, |v| FastGet::Number(v.millisecond().into()))),
                20 => Some(|a| a.downcast_ref::<$T>().map_or(FastGet::Miss, |v| FastGet::Number(v.microsecond().into()))),
                21 => Some(|a| a.downcast_ref::<$T>().map_or(FastGet::Miss, |v| FastGet::Number(v.nanosecond().into()))),
                _ => None,
            }
        };
    }
    match of {
        DATE => date_get!(PlainDate),
        TIME => time_get!(PlainTime),
        DATE_TIME => if id < 16 { date_get!(PlainDateTime) } else { time_get!(PlainDateTime) },
        ZONED => match id {
            0..=15 => date_get!(ZonedDateTime),
            16..=21 => time_get!(ZonedDateTime),
            22 => Some(|a| a.downcast_ref::<ZonedDateTime>().map_or(FastGet::Miss, |v| FastGet::Number(v.epoch_milliseconds() as f64))),
            24 => Some(|a| a.downcast_ref::<ZonedDateTime>().map_or(FastGet::Miss, |v| fast_offset(v.offset_nanoseconds()))),
            25 => Some(|a| a.downcast_ref::<ZonedDateTime>().map_or(FastGet::Miss, |v| FastGet::Number(v.offset_nanoseconds() as f64))),
            26 => Some(|a| a.downcast_ref::<ZonedDateTime>().map_or(FastGet::Miss, |v| v.hours_in_day().map_or(FastGet::Miss, FastGet::Number))),
            27 => Some(|a| a.downcast_ref::<ZonedDateTime>().map_or(FastGet::Miss, |v| v.time_zone().identifier().map_or(FastGet::Miss, |id| FastGet::bytes(id.as_bytes())))),
            _ => None,
        },
        DURATION => match id {
            0 => Some(|a| a.downcast_ref::<Duration>().map_or(FastGet::Miss, |v| FastGet::Number(v.years() as f64))),
            1 => Some(|a| a.downcast_ref::<Duration>().map_or(FastGet::Miss, |v| FastGet::Number(v.months() as f64))),
            2 => Some(|a| a.downcast_ref::<Duration>().map_or(FastGet::Miss, |v| FastGet::Number(v.weeks() as f64))),
            3 => Some(|a| a.downcast_ref::<Duration>().map_or(FastGet::Miss, |v| FastGet::Number(v.days() as f64))),
            4 => Some(|a| a.downcast_ref::<Duration>().map_or(FastGet::Miss, |v| FastGet::Number(v.hours() as f64))),
            5 => Some(|a| a.downcast_ref::<Duration>().map_or(FastGet::Miss, |v| FastGet::Number(v.minutes() as f64))),
            6 => Some(|a| a.downcast_ref::<Duration>().map_or(FastGet::Miss, |v| FastGet::Number(v.seconds() as f64))),
            7 => Some(|a| a.downcast_ref::<Duration>().map_or(FastGet::Miss, |v| FastGet::Number(v.milliseconds() as f64))),
            8 => Some(|a| a.downcast_ref::<Duration>().map_or(FastGet::Miss, |v| FastGet::Number(v.microseconds() as f64))),
            9 => Some(|a| a.downcast_ref::<Duration>().map_or(FastGet::Miss, |v| FastGet::Number(v.nanoseconds() as f64))),
            10 => Some(|a| a.downcast_ref::<Duration>().map_or(FastGet::Miss, |v| FastGet::Number(f64::from(v.sign() as i8)))),
            11 => Some(|a| a.downcast_ref::<Duration>().map_or(FastGet::Miss, |v| FastGet::Bool(v.is_zero()))),
            _ => None,
        },
        INSTANT => match id {
            22 => Some(|a| a.downcast_ref::<Instant>().map_or(FastGet::Miss, |v| FastGet::Number(v.epoch_milliseconds() as f64))),
            _ => None,
        },
        YEAR_MONTH => match id {
            0 => Some(|a| a.downcast_ref::<PlainYearMonth>().map_or(FastGet::Miss, |v| v.era().map_or(FastGet::Undefined, |e| FastGet::bytes(e.as_bytes())))),
            1 => Some(|a| a.downcast_ref::<PlainYearMonth>().map_or(FastGet::Miss, |v| v.era_year().map_or(FastGet::Undefined, |y| FastGet::Number(y.into())))),
            2 => Some(|a| a.downcast_ref::<PlainYearMonth>().map_or(FastGet::Miss, |v| FastGet::Number(v.year().into()))),
            3 => Some(|a| a.downcast_ref::<PlainYearMonth>().map_or(FastGet::Miss, |v| FastGet::Number(v.month().into()))),
            4 => Some(|a| a.downcast_ref::<PlainYearMonth>().map_or(FastGet::Miss, |v| FastGet::bytes(v.month_code().as_str().as_bytes()))),
            11 => Some(|a| a.downcast_ref::<PlainYearMonth>().map_or(FastGet::Miss, |v| FastGet::Number(v.days_in_month().into()))),
            12 => Some(|a| a.downcast_ref::<PlainYearMonth>().map_or(FastGet::Miss, |v| FastGet::Number(v.days_in_year().into()))),
            13 => Some(|a| a.downcast_ref::<PlainYearMonth>().map_or(FastGet::Miss, |v| FastGet::Number(v.months_in_year().into()))),
            14 => Some(|a| a.downcast_ref::<PlainYearMonth>().map_or(FastGet::Miss, |v| FastGet::Bool(v.in_leap_year()))),
            15 => Some(|a| a.downcast_ref::<PlainYearMonth>().map_or(FastGet::Miss, |v| FastGet::bytes(v.calendar_id().as_bytes()))),
            _ => None,
        },
        MONTH_DAY => match id {
            4 => Some(|a| a.downcast_ref::<PlainMonthDay>().map_or(FastGet::Miss, |v| FastGet::bytes(v.month_code().as_str().as_bytes()))),
            5 => Some(|a| a.downcast_ref::<PlainMonthDay>().map_or(FastGet::Miss, |v| FastGet::Number(v.day().into()))),
            15 => Some(|a| a.downcast_ref::<PlainMonthDay>().map_or(FastGet::Miss, |v| FastGet::bytes(v.calendar_id().as_bytes()))),
            _ => None,
        },
        _ => None,
    }
}

/// Property `id` of `value`, which is of class `of`: null when it is not.
fn get(cx: &mut Cx, value: JsValue, of: u32, id: u32) -> Result<JsValue, Throw> {
    let found = match of {
        DATE => cx.hosted::<PlainDate>(value).map(|value| date_property!(value, id)),
        TIME => cx.hosted::<PlainTime>(value).map(|value| time_property!(value, id)),
        DATE_TIME => cx
            .hosted::<PlainDateTime>(value)
            .map(|value| if id < 16 { date_property!(value, id) } else { time_property!(value, id) }),
        ZONED => cx.hosted::<ZonedDateTime>(value).map(|value| zoned_property(value, id)).transpose()?,
        DURATION => cx.hosted::<Duration>(value).map(|value| duration_property(value, id)),
        INSTANT => cx.hosted::<Instant>(value).map(|value| match id {
            22 => Property::Number(value.epoch_milliseconds() as f64),
            _ => Property::Big(value.as_i128()),
        }),
        YEAR_MONTH => cx.hosted::<PlainYearMonth>(value).map(|value| match id {
            0 => value.era().map_or(Property::Undefined, |era| Property::Text(era.to_string())),
            1 => value.era_year().into(),
            2 => Property::Number(value.year().into()),
            3 => Property::Number(value.month().into()),
            4 => Property::Text(value.month_code().as_str().to_string()),
            11 => Property::Number(value.days_in_month().into()),
            12 => Property::Number(value.days_in_year().into()),
            13 => Property::Number(value.months_in_year().into()),
            14 => Property::Flag(value.in_leap_year()),
            _ => Property::Text(value.calendar_id().to_string()),
        }),
        _ => cx.hosted::<PlainMonthDay>(value).map(|value| match id {
            4 => Property::Text(value.month_code().as_str().to_string()),
            5 => Property::Number(value.day().into()),
            _ => Property::Text(value.calendar_id().to_string()),
        }),
    };
    Ok(match found {
        None => cx.null(),
        Some(Property::Undefined) => cx.undefined(),
        Some(Property::Number(value)) => cx.number(value),
        Some(Property::Flag(value)) => cx.boolean(value),
        Some(Property::Text(value)) => cx.string(&value)?.value(),
        Some(Property::Big(value)) => cx.bigint(value.into()),
    })
}

const WRONG_DATE: &str = "Invalid ISO date.";
const WRONG_TIME: &str = "Invalid time";

fn real_day(year: i64, month: u8, day: u8) -> bool {
    let days = match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    };
    (1..=days).contains(&day)
}

/// Gives `object`, which its constructor made, the value of the numbers.
fn init(cx: &mut Cx, object: JsValue, of: u32, array: Numbers, calendar_id: Option<String>) -> Result<(), Throw> {
    let n = numbers(cx, array)?;
    let byte = |at: usize| n[at] as u8;
    let small = |at: usize| n[at] as u16;
    // What a cast would bring in range is out of it.
    let fits = |at: usize, max: f64| (0.0..=max).contains(&n[at]) || n[at].is_nan();
    let dated = of != TIME && of != DURATION;
    let timed = of == TIME || of == DATE_TIME;
    if (dated && !(fits(MONTH, 255.0) && fits(DAY, 255.0))) || (timed && !(HOUR..HOUR + 6).all(|at| fits(at, 65535.0) && (at > HOUR + 2 || n[at] < 256.0))) {
        return Err(out_of_range(if dated && !(fits(MONTH, 255.0) && fits(DAY, 255.0)) { WRONG_DATE } else { WRONG_TIME }));
    }
    // The crate has other words for both.
    let time = || PlainTime::try_new(byte(4), byte(5), byte(6), small(7), small(8), small(9)).map_err(|_| out_of_range(WRONG_TIME));
    if dated && !real_day(if n[YEAR].is_nan() { 1972 } else { n[YEAR] as i64 }, byte(MONTH), byte(DAY)) {
        return Err(out_of_range(WRONG_DATE));
    }
    match of {
        DATE => {
            let value = PlainDate::try_new(n[YEAR] as i32, byte(MONTH), byte(DAY), calendar(calendar_id)?).map_err(refused)?;
            cx.attach(object, value)
        }
        TIME => {
            let value = time()?;
            cx.attach(object, value)
        }
        DATE_TIME => {
            let calendar = calendar(calendar_id)?;
            time()?;
            let year = n[YEAR] as i32;
            let value = PlainDateTime::try_new(year, byte(MONTH), byte(DAY), byte(4), byte(5), byte(6), small(7), small(8), small(9), calendar);
            cx.attach(object, value.map_err(refused)?)
        }
        DURATION => cx.attach(object, duration(&n)?),
        YEAR_MONTH => {
            let day = (!n[DAY].is_nan()).then_some(byte(DAY));
            let value = PlainYearMonth::try_new(n[YEAR] as i32, byte(MONTH), day, calendar(calendar_id)?).map_err(refused)?;
            cx.attach(object, value)
        }
        _ => {
            let calendar = calendar(calendar_id)?;
            let value = PlainMonthDay::new_with_overflow(byte(MONTH), byte(DAY), calendar, Overflow::Reject, whole(n[YEAR])).map_err(refused)?;
            cx.attach(object, value)
        }
    }
}

/// Direct `new PlainDate(year, month, day, calendar)` without allocating a numbers array.
fn init_date(cx: &mut Cx, object: JsValue, year: f64, month: f64, day: f64, calendar_id: Option<String>) -> Result<(), Throw> {
    if !(0.0..=255.0).contains(&month) || !(0.0..=255.0).contains(&day) || !real_day(year as i64, month as u8, day as u8) {
        return Err(out_of_range(WRONG_DATE));
    }
    let value = PlainDate::try_new(year as i32, month as u8, day as u8, calendar(calendar_id)?).map_err(refused)?;
    cx.attach(object, value)
}

/// [init] for an Instant, or with a time zone a ZonedDateTime.
fn init_epoch(cx: &mut Cx, object: JsValue, epoch: BigInt, zone: Option<String>, calendar_id: Option<String>) -> Result<(), Throw> {
    let epoch = nanoseconds(&epoch)?;
    match zone {
        None => cx.attach(object, Instant::try_new(epoch).map_err(refused)?),
        Some(zone) => {
            let value = ZonedDateTime::try_new(epoch, time_zone(&zone)?, calendar(calendar_id)?).map_err(refused)?;
            cx.attach(object, value)
        }
    }
}

enum Parsed {
    Date(PlainDate),
    Time(PlainTime),
    DateTime(PlainDateTime),
    Zoned(ZonedDateTime),
    Duration(Duration),
    Instant(Instant),
    YearMonth(PlainYearMonth),
    MonthDay(PlainMonthDay),
}

fn parse_bytes(of: u32, text: &[u8], ambiguous: f64, offset: f64) -> TemporalResult<Parsed> {
    match of {
        DATE => PlainDate::from_utf8(text).map(Parsed::Date),
        TIME => PlainTime::from_utf8(text).map(Parsed::Time),
        DATE_TIME => PlainDateTime::from_utf8(text).map(Parsed::DateTime),
        ZONED => ZonedDateTime::from_utf8(text, disambiguation(ambiguous), offset_option(offset)).map(Parsed::Zoned),
        DURATION => Duration::from_utf8(text).map(Parsed::Duration),
        INSTANT => Instant::from_utf8(text).map(Parsed::Instant),
        YEAR_MONTH => PlainYearMonth::from_utf8(text).map(Parsed::YearMonth),
        _ => PlainMonthDay::from_utf8(text).map(Parsed::MonthDay),
    }
}

fn parse(cx: &mut Cx, of: u32, text: JsString, ambiguous: f64, offset: f64) -> Result<JsValue, Throw> {
    let parsed = match cx.with_str(text, |s| parse_bytes(of, s.as_bytes(), ambiguous, offset))? {
        Some(result) => result.map_err(refused)?,
        None => {
            let owned = cx.to_rust_string(text)?;
            parse_bytes(of, owned.as_bytes(), ambiguous, offset).map_err(refused)?
        }
    };
    match parsed {
        Parsed::Date(v) => made(cx, Ok(v)),
        Parsed::Time(v) => made(cx, Ok(v)),
        Parsed::DateTime(v) => made(cx, Ok(v)),
        Parsed::Zoned(v) => made(cx, Ok(v)),
        Parsed::Duration(v) => made(cx, Ok(v)),
        Parsed::Instant(v) => made(cx, Ok(v)),
        Parsed::YearMonth(v) => made(cx, Ok(v)),
        Parsed::MonthDay(v) => made(cx, Ok(v)),
    }
}

/// Direct `PlainDate.from` from ISO calendar fields without a numbers array.
fn from_date(cx: &mut Cx, year: f64, month: f64, day: f64, month_code: Option<String>, over: f64) -> Result<JsValue, Throw> {
    let over = overflow(over);
    let mut fields = CalendarFields::new();
    fields.year = whole(year);
    fields.month = byte(month, over)?;
    fields.month_code = month_code.map(|code| MonthCode::try_from_utf8(code.as_bytes())).transpose().map_err(refused)?;
    fields.day = byte(day, over)?;
    let partial = PartialDate { calendar_fields: fields, calendar: Calendar::default() };
    made(cx, PlainDate::from_partial(partial, Some(over)))
}

/// A value of class `of` from a property bag.
#[allow(clippy::too_many_arguments)]
fn from_fields(
    cx: &mut Cx,
    of: u32,
    array: Numbers,
    month_code: Option<String>,
    era: Option<String>,
    calendar_id: Option<String>,
    offset: Option<String>,
    zone: Option<String>,
) -> Result<JsValue, Throw> {
    let n = numbers(cx, array)?;
    let overflow = Some(overflow(n[OVERFLOW]));
    match of {
        TIME => return made(cx, PlainTime::from_partial(time_fields(&n)?, overflow)),
        DURATION => {
            let value = cx.new_hosted(duration(&n)?)?;
            return Ok(value.value());
        }
        _ => {}
    }
    let calendar = calendar(calendar_id)?;
    let calendar_fields = calendar_fields(&n, month_code, era)?;
    match of {
        DATE => made(cx, PlainDate::from_partial(PartialDate { calendar_fields, calendar }, overflow)),
        DATE_TIME => {
            let fields = DateTimeFields { calendar_fields, time: time_fields(&n)? };
            made(cx, PlainDateTime::from_partial(PartialDateTime { fields, calendar }, overflow))
        }
        YEAR_MONTH => {
            let partial = PartialYearMonth { calendar_fields: month_fields(calendar_fields), calendar };
            made(cx, PlainYearMonth::from_partial(partial, overflow))
        }
        MONTH_DAY => made(cx, PlainMonthDay::from_partial(PartialDate { calendar_fields, calendar }, overflow)),
        _ => {
            let fields = ZonedDateTimeFields { calendar_fields, time: time_fields(&n)?, offset: utc_offset(offset)? };
            let timezone = zone.as_deref().map(time_zone).transpose()?;
            let partial = PartialZonedDateTime { fields, timezone, calendar };
            let (ambiguous, offset) = (disambiguation(n[DISAMBIGUATION]), offset_option(n[OFFSET]));
            made(cx, ZonedDateTime::from_partial(partial, overflow, Some(ambiguous), Some(offset)))
        }
    }
}

fn with(cx: &mut Cx, value: JsValue, array: Numbers, month_code: Option<String>, era: Option<String>, offset: Option<String>) -> Result<JsValue, Throw> {
    let n = numbers(cx, array)?;
    let overflow = Some(overflow(n[OVERFLOW]));
    let of = kind(cx, value);
    if of == TIME {
        let value = carried::<PlainTime>(cx, value)?.with(time_fields(&n)?, overflow);
        return made(cx, value);
    }
    let calendar_fields = calendar_fields(&n, month_code, era)?;
    match of {
        DATE => {
            let value = carried::<PlainDate>(cx, value)?.with(calendar_fields, overflow);
            made(cx, value)
        }
        DATE_TIME => {
            let fields = DateTimeFields { calendar_fields, time: time_fields(&n)? };
            let value = carried::<PlainDateTime>(cx, value)?.with(fields, overflow);
            made(cx, value)
        }
        YEAR_MONTH => {
            let value = carried::<PlainYearMonth>(cx, value)?.with(month_fields(calendar_fields), overflow);
            made(cx, value)
        }
        MONTH_DAY => {
            let value = carried::<PlainMonthDay>(cx, value)?.with(calendar_fields, overflow);
            made(cx, value)
        }
        _ => {
            let fields = ZonedDateTimeFields { calendar_fields, time: time_fields(&n)?, offset: utc_offset(offset)? };
            let (ambiguous, offset) = (disambiguation(n[DISAMBIGUATION]), offset_option(n[OFFSET]));
            let value = carried::<ZonedDateTime>(cx, value)?.with(fields, Some(ambiguous), Some(offset), overflow);
            made(cx, value)
        }
    }
}

/// `value` as class `to`: a copy, or what is left when some of it is dropped.
fn convert(cx: &mut Cx, value: JsValue, to: u32) -> Result<JsValue, Throw> {
    match (kind(cx, value), to) {
        (DATE, DATE_TIME) => {
            let value = carried::<PlainDate>(cx, value)?.to_plain_date_time(None);
            made(cx, value)
        }
        (DATE, YEAR_MONTH) => {
            let value = carried::<PlainDate>(cx, value)?.to_plain_year_month();
            made(cx, value)
        }
        (DATE, MONTH_DAY) => {
            let value = carried::<PlainDate>(cx, value)?.to_plain_month_day();
            made(cx, value)
        }
        (DATE_TIME, DATE) => {
            let value = carried::<PlainDateTime>(cx, value)?.to_plain_date();
            made(cx, Ok(value))
        }
        (DATE_TIME, TIME) => {
            let value = carried::<PlainDateTime>(cx, value)?.to_plain_time();
            made(cx, Ok(value))
        }
        (ZONED, DATE) => {
            let value = carried::<ZonedDateTime>(cx, value)?.to_plain_date();
            made(cx, Ok(value))
        }
        (ZONED, TIME) => {
            let value = carried::<ZonedDateTime>(cx, value)?.to_plain_time();
            made(cx, Ok(value))
        }
        (ZONED, DATE_TIME) => {
            let value = carried::<ZonedDateTime>(cx, value)?.to_plain_date_time();
            made(cx, Ok(value))
        }
        (ZONED, INSTANT) => {
            let value = carried::<ZonedDateTime>(cx, value)?.to_instant();
            made(cx, Ok(value))
        }
        (DATE, _) => copy::<PlainDate>(cx, value),
        (TIME, _) => copy::<PlainTime>(cx, value),
        (DATE_TIME, _) => copy::<PlainDateTime>(cx, value),
        (ZONED, _) => copy::<ZonedDateTime>(cx, value),
        (DURATION, _) => copy::<Duration>(cx, value),
        (INSTANT, _) => copy::<Instant>(cx, value),
        (YEAR_MONTH, _) => copy::<PlainYearMonth>(cx, value),
        _ => copy::<PlainMonthDay>(cx, value),
    }
}

fn copy<T: Any + Clone>(cx: &mut Cx, value: JsValue) -> Result<JsValue, Throw> {
    let value = carried::<T>(cx, value)?;
    made(cx, Ok(value))
}

fn with_calendar(cx: &mut Cx, value: JsValue, id: String) -> Result<JsValue, Throw> {
    let calendar = calendar(Some(id))?;
    match kind(cx, value) {
        DATE => {
            let value = carried::<PlainDate>(cx, value)?.with_calendar(calendar);
            made(cx, Ok(value))
        }
        DATE_TIME => {
            let value = carried::<PlainDateTime>(cx, value)?.with_calendar(calendar);
            made(cx, Ok(value))
        }
        _ => {
            let value = carried::<ZonedDateTime>(cx, value)?.with_calendar(calendar);
            made(cx, Ok(value))
        }
    }
}

/// The day of `value` at `time`, or when it starts.
fn with_time(cx: &mut Cx, value: JsValue, time: JsValue) -> Result<JsValue, Throw> {
    let time = cx.hosted::<PlainTime>(time).copied();
    match kind(cx, value) {
        DATE => {
            let value = carried::<PlainDate>(cx, value)?.to_plain_date_time(time);
            made(cx, value)
        }
        DATE_TIME => {
            let value = carried::<PlainDateTime>(cx, value)?.with_time(time);
            made(cx, value)
        }
        _ => {
            let value = carried::<ZonedDateTime>(cx, value)?.with_plain_time(time);
            made(cx, value)
        }
    }
}

fn to_zoned(cx: &mut Cx, value: JsValue, zone: String, time: JsValue, ambiguous: f64) -> Result<JsValue, Throw> {
    let zone = time_zone(&zone)?;
    match kind(cx, value) {
        DATE => {
            let time = cx.hosted::<PlainTime>(time).copied();
            let value = carried::<PlainDate>(cx, value)?.to_zoned_date_time(zone, time);
            made(cx, value)
        }
        DATE_TIME => {
            let value = carried::<PlainDateTime>(cx, value)?.to_zoned_date_time(zone, disambiguation(ambiguous));
            made(cx, value)
        }
        INSTANT => {
            let value = carried::<Instant>(cx, value)?.to_zoned_date_time_iso(zone);
            made(cx, value)
        }
        _ => {
            let value = carried::<ZonedDateTime>(cx, value)?.with_timezone(zone);
            made(cx, value)
        }
    }
}

/// The date of a PlainYearMonth with a day, or of a PlainMonthDay with a year.
fn complete(cx: &mut Cx, value: JsValue, array: Numbers, era: Option<String>) -> Result<JsValue, Throw> {
    let fields = calendar_fields(&numbers(cx, array)?, None, era)?;
    if cx.hosts::<PlainYearMonth>(value) {
        let value = carried::<PlainYearMonth>(cx, value)?.to_plain_date(Some(fields));
        made(cx, value)
    } else {
        let value = carried::<PlainMonthDay>(cx, value)?.to_plain_date(Some(fields));
        made(cx, value)
    }
}

fn add_with(cx: &mut Cx, of: u32, value: JsValue, amount: Duration, negate: bool, over: f64) -> Result<JsValue, Throw> {
    let amount = if negate { amount.negated() } else { amount };
    let over = overflow(over);
    match of {
        DATE => {
            let value = carried::<PlainDate>(cx, value)?.add(&amount, Some(over));
            made(cx, value)
        }
        TIME => {
            let value = carried::<PlainTime>(cx, value)?.add(&amount);
            made(cx, value)
        }
        DATE_TIME => {
            let value = carried::<PlainDateTime>(cx, value)?.add(&amount, Some(over));
            made(cx, value)
        }
        ZONED => {
            let value = carried::<ZonedDateTime>(cx, value)?.add(&amount, Some(over));
            made(cx, value)
        }
        DURATION => {
            let value = carried::<Duration>(cx, value)?.add(&amount);
            made_duration(cx, value)
        }
        INSTANT => {
            let value = carried::<Instant>(cx, value)?.add(&amount);
            made(cx, value)
        }
        _ => {
            let value = carried::<PlainYearMonth>(cx, value)?.add(&amount, over);
            made(cx, value)
        }
    }
}

/// `value` plus, or when `negate` minus, a duration.
fn add(cx: &mut Cx, value: JsValue, amount: JsValue, negate: bool, over: f64) -> Result<JsValue, Throw> {
    let amount = carried::<Duration>(cx, amount)?;
    let of = kind(cx, value);
    add_with(cx, of, value, amount, negate, over)
}

/// Fast `add`/`subtract` when `value` is of class `of`, `amount` is a `Duration`, and no options exist.
/// Returns `null` if `value` is not of class `of`, or `undefined` if `value` matches but `amount` is not a `Duration`.
fn add_same(cx: &mut Cx, of: u32, value: JsValue, amount: JsValue, negate: bool) -> Result<JsValue, Throw> {
    if kind(cx, value) != of {
        return Ok(cx.null());
    }
    let Some(amount) = cx.hosted::<Duration>(amount).cloned() else {
        return Ok(cx.undefined());
    };
    add_with(cx, of, value, amount, negate, 0.0)
}

/// `add`/`subtract` from a duration property bag without allocating a JS `Duration` object.
fn add_fields(cx: &mut Cx, of: u32, value: JsValue, negate: bool, over: f64, array: Numbers) -> Result<JsValue, Throw> {
    let amount = duration(&numbers(cx, array)?)?;
    add_with(cx, of, value, amount, negate, over)
}

/// Whether two dated values of one class have the same calendar.
fn same_calendars(cx: &mut Cx, a: JsValue, b: JsValue) -> Result<bool, Throw> {
    Ok(match kind(cx, a) {
        DATE => carried::<PlainDate>(cx, a)?.calendar() == carried::<PlainDate>(cx, b)?.calendar(),
        DATE_TIME => carried::<PlainDateTime>(cx, a)?.calendar() == carried::<PlainDateTime>(cx, b)?.calendar(),
        ZONED => carried::<ZonedDateTime>(cx, a)?.calendar() == carried::<ZonedDateTime>(cx, b)?.calendar(),
        _ => carried::<PlainYearMonth>(cx, a)?.calendar() == carried::<PlainYearMonth>(cx, b)?.calendar(),
    })
}

/// From `value` until `other`, of its class, or since it.
#[allow(clippy::too_many_arguments)]
fn difference(cx: &mut Cx, value: JsValue, other: JsValue, since: bool, largest: f64, smallest: f64, step: f64, mode: f64) -> Result<JsValue, Throw> {
    let mut settings = DifferenceSettings::default();
    settings.largest_unit = unit(largest);
    settings.smallest_unit = unit(smallest);
    settings.increment = increment(step)?;
    settings.rounding_mode = rounding_mode(mode);
    macro_rules! between {
        ($class:ty) => {{
            let (value, other) = (carried::<$class>(cx, value)?, carried::<$class>(cx, other)?);
            if since { value.since(&other, settings) } else { value.until(&other, settings) }
        }};
    }
    let result = match kind(cx, value) {
        DATE => between!(PlainDate),
        TIME => between!(PlainTime),
        DATE_TIME => between!(PlainDateTime),
        ZONED => between!(ZonedDateTime),
        INSTANT => between!(Instant),
        _ => between!(PlainYearMonth),
    };
    made_duration(cx, result)
}

/// Fast `until`/`since` when `value` is of class `of`, `other` is of class `of` or a string,
/// and no options are given. Returns `null` on mismatch so JS handles conversions/errors.
fn difference_same(cx: &mut Cx, of: u32, value: JsValue, other: JsValue, since: bool) -> Result<JsValue, Throw> {
    if kind(cx, value) != of {
        return Ok(cx.null());
    }
    if kind(cx, other) == of {
        if !matches!(of, TIME | INSTANT) && !same_calendars(cx, value, other)? {
            return Err(Throw::range_error("Mismatched calendars."));
        }
        return difference(cx, value, other, since, -1.0, -1.0, 1.0, 3.0);
    }
    let Some(text) = cx.as_string(other)? else {
        return Ok(cx.null());
    };
    let parsed = match cx.with_str(text, |s| parse_bytes(of, s.as_bytes(), 0.0, 3.0))? {
        Some(result) => result.map_err(refused)?,
        None => {
            let owned = cx.to_rust_string(text)?;
            parse_bytes(of, owned.as_bytes(), 0.0, 3.0).map_err(refused)?
        }
    };
    let settings = DifferenceSettings::default();
    let result = match parsed {
        Parsed::Date(b) => {
            let a = carried::<PlainDate>(cx, value)?;
            if a.calendar() != b.calendar() {
                return Err(Throw::range_error("Mismatched calendars."));
            }
            if since { a.since(&b, settings) } else { a.until(&b, settings) }
        }
        Parsed::Time(b) => {
            let a = carried::<PlainTime>(cx, value)?;
            if since { a.since(&b, settings) } else { a.until(&b, settings) }
        }
        Parsed::DateTime(b) => {
            let a = carried::<PlainDateTime>(cx, value)?;
            if a.calendar() != b.calendar() {
                return Err(Throw::range_error("Mismatched calendars."));
            }
            if since { a.since(&b, settings) } else { a.until(&b, settings) }
        }
        Parsed::Zoned(b) => {
            let a = carried::<ZonedDateTime>(cx, value)?;
            if a.calendar() != b.calendar() {
                return Err(Throw::range_error("Mismatched calendars."));
            }
            if since { a.since(&b, settings) } else { a.until(&b, settings) }
        }
        Parsed::Instant(b) => {
            let a = carried::<Instant>(cx, value)?;
            if since { a.since(&b, settings) } else { a.until(&b, settings) }
        }
        Parsed::YearMonth(b) => {
            let a = carried::<PlainYearMonth>(cx, value)?;
            if a.calendar() != b.calendar() {
                return Err(Throw::range_error("Mismatched calendars."));
            }
            if since { a.since(&b, settings) } else { a.until(&b, settings) }
        }
        Parsed::Duration(_) | Parsed::MonthDay(_) => return Ok(cx.null()),
    };
    made_duration(cx, result)
}

fn round(cx: &mut Cx, value: JsValue, smallest: f64, step: f64, mode: f64) -> Result<JsValue, Throw> {
    let options = rounding(-1.0, smallest, step, mode)?;
    let of = kind(cx, value);
    if smallest > if matches!(of, TIME | INSTANT) { HOUR_UNIT } else { DAY_UNIT } {
        return Err(out_of_range("Found date unit, expect time unit"));
    }
    match of {
        TIME => {
            let value = carried::<PlainTime>(cx, value)?.round(options);
            made(cx, value)
        }
        DATE_TIME => {
            let value = carried::<PlainDateTime>(cx, value)?.round(options);
            made(cx, value)
        }
        INSTANT => {
            let value = carried::<Instant>(cx, value)?.round(options);
            made(cx, value)
        }
        _ => {
            let value = carried::<ZonedDateTime>(cx, value)?.round(options);
            made(cx, value)
        }
    }
}

fn order(ordering: Ordering) -> f64 {
    f64::from(ordering as i8)
}

fn compare_of(cx: &mut Cx, of: u32, a: JsValue, b: JsValue) -> Result<f64, Throw> {
    Ok(order(match of {
        DATE => carried::<PlainDate>(cx, a)?.compare_iso(&carried(cx, b)?),
        TIME => carried::<PlainTime>(cx, a)?.cmp(&carried(cx, b)?),
        DATE_TIME => carried::<PlainDateTime>(cx, a)?.compare_iso(&carried(cx, b)?),
        ZONED => carried::<ZonedDateTime>(cx, a)?.compare_instant(&carried(cx, b)?),
        INSTANT => carried::<Instant>(cx, a)?.cmp(&carried(cx, b)?),
        _ => carried::<PlainYearMonth>(cx, a)?.compare_iso(&carried(cx, b)?),
    }))
}

fn compare(cx: &mut Cx, a: JsValue, b: JsValue) -> Result<f64, Throw> {
    let of = kind(cx, a);
    compare_of(cx, of, a, b)
}

/// Fast `compare` when both operands are already of class `of`; returns `NaN` otherwise.
fn compare_same(cx: &mut Cx, of: u32, a: JsValue, b: JsValue) -> Result<f64, Throw> {
    if kind(cx, a) != of || kind(cx, b) != of {
        return Ok(f64::NAN);
    }
    compare_of(cx, of, a, b)
}

fn equals(cx: &mut Cx, a: JsValue, b: JsValue) -> Result<bool, Throw> {
    Ok(match kind(cx, a) {
        DATE => carried::<PlainDate>(cx, a)? == carried(cx, b)?,
        TIME => carried::<PlainTime>(cx, a)? == carried(cx, b)?,
        DATE_TIME => carried::<PlainDateTime>(cx, a)? == carried(cx, b)?,
        ZONED => carried::<ZonedDateTime>(cx, a)?.equals(&carried(cx, b)?).map_err(refused)?,
        INSTANT => carried::<Instant>(cx, a)? == carried(cx, b)?,
        YEAR_MONTH => carried::<PlainYearMonth>(cx, a)? == carried(cx, b)?,
        _ => carried::<PlainMonthDay>(cx, a)? == carried(cx, b)?,
    })
}

fn text_of(cx: &mut Cx, of: u32, value: JsValue, shown: u32, digits: f64, smallest: f64, mode: f64, zone: Option<String>) -> Result<String, Throw> {
    let calendar = match shown & 3 {
        0 => DisplayCalendar::Auto,
        1 => DisplayCalendar::Always,
        2 => DisplayCalendar::Never,
        _ => DisplayCalendar::Critical,
    };
    let options = ToStringRoundingOptions {
        precision: if digits < 0.0 { Precision::Auto } else { Precision::Digit(digits as u8) },
        smallest_unit: unit(smallest),
        rounding_mode: rounding_mode(mode),
    };
    match of {
        DATE => Ok(carried::<PlainDate>(cx, value)?.to_ixdtf_string(calendar)),
        YEAR_MONTH => Ok(carried::<PlainYearMonth>(cx, value)?.to_ixdtf_string(calendar)),
        MONTH_DAY => Ok(carried::<PlainMonthDay>(cx, value)?.to_ixdtf_string(calendar)),
        TIME => carried::<PlainTime>(cx, value)?.to_ixdtf_string(options).map_err(refused),
        DATE_TIME => carried::<PlainDateTime>(cx, value)?.to_ixdtf_string(options, calendar).map_err(refused),
        DURATION => carried::<Duration>(cx, value)?.as_temporal_string(options).map_err(refused),
        INSTANT => {
            let zone = zone.as_deref().map(time_zone).transpose()?;
            carried::<Instant>(cx, value)?.to_ixdtf_string(zone, options).map_err(refused)
        }
        _ => {
            let offset = if shown >> 2 & 3 == 0 { DisplayOffset::Auto } else { DisplayOffset::Never };
            let zone = match shown >> 4 & 3 {
                0 => DisplayTimeZone::Auto,
                1 => DisplayTimeZone::Never,
                _ => DisplayTimeZone::Critical,
            };
            carried::<ZonedDateTime>(cx, value)?.to_ixdtf_string(offset, zone, calendar, options).map_err(refused)
        }
    }
}

/// `value` as text. `digits` of a second are -1 for as many as there are; `shown` packs how
/// the calendar, the offset and the time zone are shown, two bits each.
fn text(cx: &mut Cx, value: JsValue, shown: u32, digits: f64, smallest: f64, mode: f64, zone: Option<String>) -> Result<String, Throw> {
    let of = kind(cx, value);
    text_of(cx, of, value, shown, digits, smallest, mode, zone)
}

/// Fast `toString`/`toJSON` with default options: verifies `value` is of class `of` in one
/// host call and returns `null` on mismatch so JS throws the incompatible-receiver TypeError.
fn text_plain(cx: &mut Cx, of: u32, value: JsValue) -> Result<JsValue, Throw> {
    if kind(cx, value) != of {
        return Ok(cx.null());
    }
    let out = text_of(cx, of, value, 0, -1.0, -1.0, 3.0, None)?;
    Ok(cx.string(&out)?.value())
}

/// What a duration's years, months and days are counted from.
fn relative(cx: &Cx, value: JsValue) -> Option<RelativeTo> {
    match cx.hosted::<PlainDate>(value) {
        Some(date) => Some(RelativeTo::PlainDate(date.clone())),
        None => cx.hosted::<ZonedDateTime>(value).map(|zoned| RelativeTo::ZonedDateTime(zoned.clone())),
    }
}

pub fn install(registry: &mut Registry) {
    registry
        .module("vela:node/temporal")
        // The prototypes, in the order of the classes' numbers.
        .function("setClasses", |cx: &mut Cx, protos: Vec<JsValue>| -> Result<(), Throw> {
            let [date, time, date_time, zoned, duration, instant, year_month, month_day] = protos[..] else {
                return Err(Throw::type_error("setClasses takes eight prototypes"));
            };
            cx.set_class::<PlainDate>(date)?;
            cx.set_class::<PlainTime>(time)?;
            cx.set_class::<PlainDateTime>(date_time)?;
            cx.set_class::<ZonedDateTime>(zoned)?;
            cx.set_class::<Duration>(duration)?;
            cx.set_class::<Instant>(instant)?;
            cx.set_class::<PlainYearMonth>(year_month)?;
            cx.set_class::<PlainMonthDay>(month_day)
        })
        // The fields of a duration in text, years first, for Intl: Temporal may not be loaded.
        .and_then(|module| {
            module.function("durationFields", |_: &mut Cx, text: String| -> Result<Vec<f64>, Throw> {
                let value = Duration::from_utf8(text.as_bytes()).map_err(refused)?;
                Ok(duration_fields(&value).to_vec())
            })
        })
        .and_then(|module| module.function("kind", |cx: &mut Cx, value: JsValue| -> u32 { kind(cx, value) }))
        .and_then(|module| module.function("get", get))
        .and_then(|module| {
            module.function("attachGetter", |cx: &mut Cx, getter: JsValue, of: u32, id: u32| -> Result<(), Throw> {
                if let Some(fast) = fast_getter(of, id) {
                    cx.attach_getter(getter, fast)?;
                }
                Ok(())
            })
        })
        .and_then(|module| module.function("init", init))
        .and_then(|module| module.function("initDate", init_date))
        .and_then(|module| module.function("initEpoch", init_epoch))
        .and_then(|module| module.function("parse", parse))
        .and_then(|module| module.function("fromDate", from_date))
        .and_then(|module| module.function("fromFields", from_fields))
        .and_then(|module| module.function("with", with))
        .and_then(|module| module.function("convert", convert))
        .and_then(|module| module.function("withCalendar", with_calendar))
        .and_then(|module| module.function("withTime", with_time))
        .and_then(|module| module.function("toZoned", to_zoned))
        .and_then(|module| module.function("complete", complete))
        .and_then(|module| module.function("add", add))
        .and_then(|module| module.function("addSame", add_same))
        .and_then(|module| module.function("addFields", add_fields))
        .and_then(|module| module.function("difference", difference))
        .and_then(|module| module.function("differenceSame", difference_same))
        .and_then(|module| module.function("round", round))
        .and_then(|module| module.function("compare", compare))
        .and_then(|module| module.function("compareSame", compare_same))
        .and_then(|module| module.function("equals", equals))
        .and_then(|module| module.function("text", text))
        .and_then(|module| module.function("textPlain", text_plain))
        .and_then(|module| {
            module.function("instant", |cx: &mut Cx, milliseconds: f64| -> Result<JsValue, Throw> {
                made(cx, Instant::from_epoch_milliseconds(milliseconds as i64))
            })
        })
        .and_then(|module| {
            module.function("instantOf", |cx: &mut Cx, epoch: BigInt| -> Result<JsValue, Throw> {
                let epoch = nanoseconds(&epoch)?;
                made(cx, Instant::try_new(epoch))
            })
        })
        .and_then(|module| {
            module.function("now", |cx: &mut Cx| -> Result<JsValue, Throw> {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos() as i128);
                made(cx, Instant::try_new(now))
            })
        })
        .and_then(|module| {
            module.function("startOfDay", |cx: &mut Cx, value: JsValue| -> Result<JsValue, Throw> {
                let value = carried::<ZonedDateTime>(cx, value)?.start_of_day();
                made(cx, value)
            })
        })
        .and_then(|module| {
            // The next change of the time zone's offset, or the one before; null for none.
            module.function("transition", |cx: &mut Cx, value: JsValue, next: bool| -> Result<JsValue, Throw> {
                let direction = if next { TransitionDirection::Next } else { TransitionDirection::Previous };
                match carried::<ZonedDateTime>(cx, value)?.get_time_zone_transition(direction).map_err(refused)? {
                    Some(value) => made(cx, Ok(value)),
                    None => Ok(cx.null()),
                }
            })
        })
        .and_then(|module| {
            // When `value` is, were it in UTC: what a DateTimeFormat writes it by.
            module.function("epochMilliseconds", |cx: &mut Cx, value: JsValue| -> Result<f64, Throw> {
                let epoch = match kind(cx, value) {
                    DATE => carried::<PlainDate>(cx, value)?.epoch_ns_for_utc(),
                    TIME => carried::<PlainTime>(cx, value)?.epoch_ns_for_utc(),
                    DATE_TIME => carried::<PlainDateTime>(cx, value)?.epoch_ns_for_utc(),
                    ZONED => return Ok(carried::<ZonedDateTime>(cx, value)?.epoch_milliseconds() as f64),
                    INSTANT => return Ok(carried::<Instant>(cx, value)?.epoch_milliseconds() as f64),
                    YEAR_MONTH => carried::<PlainYearMonth>(cx, value)?.epoch_ns_for_utc(),
                    _ => carried::<PlainMonthDay>(cx, value)?.epoch_ns_for_utc(),
                };
                Ok(epoch.0.div_euclid(1_000_000) as f64)
            })
        })
        .and_then(|module| {
            module.function("sameCalendars", same_calendars)
        })
        .and_then(|module| {
            // The id of the calendar `text` names; not `strict`, a date with one annotated will do.
            module.function("calendar", |_: &mut Cx, text: String, strict: bool| -> Result<String, Throw> {
                let found = if strict { calendar(Some(text))? } else { text.parse::<Calendar>().map_err(|_| out_of_range("Invalid calendar string"))? };
                Ok(found.identifier().to_string())
            })
        })
        .and_then(|module| {
            module.function("timeZone", |_: &mut Cx, text: String, strict: bool| -> Result<String, Throw> {
                let found = if strict {
                    TimeZone::try_from_identifier_str(&text).map_err(refused)?
                } else {
                    TimeZone::try_from_str(&text).map_err(|_| out_of_range("Not a valid time zone string"))?
                };
                found.identifier().map_err(refused)
            })
        })
        .and_then(|module| {
            module.function("checkOffset", |_: &mut Cx, text: String| -> Result<(), Throw> { utc_offset(Some(text)).map(|_| ()) })
        })
        .and_then(|module| {
            module.function("checkMonthCode", |_: &mut Cx, text: String| -> Result<(), Throw> {
                match MonthCode::try_from_utf8(text.as_bytes()) {
                    Ok(_) if text != "M00" => Ok(()),
                    _ => Err(out_of_range("Month code out of range.")),
                }
            })
        })
        .and_then(|module| {
            // The PlainDate or ZonedDateTime that a `relativeTo` in text is.
            module.function("relativeTo", |cx: &mut Cx, text: String| -> Result<JsValue, Throw> {
                match RelativeTo::try_from_str(&text).map_err(refused)? {
                    RelativeTo::PlainDate(date) => made(cx, Ok(date)),
                    RelativeTo::ZonedDateTime(zoned) => made(cx, Ok(zoned)),
                }
            })
        })
        .and_then(|module| {
            module.function("negated", |cx: &mut Cx, value: JsValue| -> Result<JsValue, Throw> {
                let value = carried::<Duration>(cx, value)?.negated();
                made(cx, Ok(value))
            })
        })
        .and_then(|module| {
            module.function("abs", |cx: &mut Cx, value: JsValue| -> Result<JsValue, Throw> {
                let value = carried::<Duration>(cx, value)?.abs();
                made(cx, Ok(value))
            })
        })
        .and_then(|module| {
            module.function(
                "roundDuration",
                |cx: &mut Cx, value: JsValue, largest: f64, smallest: f64, step: f64, mode: f64, from: JsValue| -> Result<JsValue, Throw> {
                    let options = rounding(largest, smallest, step, mode)?;
                    let from = relative(cx, from);
                    let value = carried::<Duration>(cx, value)?.round(options, from);
                    made_duration(cx, value)
                },
            )
        })
        .and_then(|module| {
            module.function("total", |cx: &mut Cx, value: JsValue, of: f64, from: JsValue| -> Result<f64, Throw> {
                let from = relative(cx, from);
                let total = carried::<Duration>(cx, value)?.total(unit(of).unwrap_or(Unit::Auto), from);
                total.map(|total| total.as_inner()).map_err(refused)
            })
        })
        .and_then(|module| {
            module.function("compareDurations", |cx: &mut Cx, a: JsValue, b: JsValue, from: JsValue| -> Result<f64, Throw> {
                let from = relative(cx, from);
                carried::<Duration>(cx, a)?.compare(&carried(cx, b)?, from).map(order).map_err(refused)
            })
        })
        .expect("vela:node/temporal registers once");
}
