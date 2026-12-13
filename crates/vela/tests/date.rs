//! `Date`: time values, the UTC and local fields, the string forms, parsing and the
//! setters. Expected values come from Node 26. The cases hold in any local time zone:
//! local fields are checked against what the zone's offset says they must be. Every
//! case runs with and without type evidence, each with and without a garbage
//! collection at every safe point.

use std::path::Path;
use vela::{Options, Rt, Value};

fn run(source: &str, use_type_evidence: bool, gc_stress: bool) -> Result<Value, String> {
    let mut rt = Rt::new();
    rt.set_options(Options { use_type_evidence });
    rt.set_gc_stress(gc_stress);
    rt.run_source(Path::new("case.ts"), source)
        .map_err(|error| error.to_string())
}

#[track_caller]
fn agree(source: &str, expected: &str) {
    for gc_stress in [false, true] {
        for typed in [false, true] {
            assert_eq!(
                run(source, typed, gc_stress),
                Ok(Value::from(expected)),
                "typed {typed}, gc stress {gc_stress}: {source}"
            );
        }
    }
}

#[test]
fn utc_fields_and_strings() {
    agree(
        r#"const d = new Date(Date.UTC(2026, 11, 13, 2, 42, 5, 7));
        [d.getTime(), d.getUTCFullYear(), d.getUTCMonth(), d.getUTCDate(), d.getUTCDay(),
         d.getUTCHours(), d.getUTCMinutes(), d.getUTCSeconds(), d.getUTCMilliseconds(),
         d.toISOString(), d.toUTCString(), d.toJSON()].join("|");"#,
        "1797129725007|2026|11|13|0|2|42|5|7|2026-12-13T02:42:05.007Z|Sun, 13 Dec 2026 02:42:05 GMT|2026-12-13T02:42:05.007Z",
    );
}

#[test]
fn time_values_and_their_limits() {
    agree(
        r#"[Date.UTC(2026), Date.UTC(99, 1), Date.UTC(-1, 0), Date.UTC(275760, 8, 13),
         Date.UTC(275760, 8, 13, 0, 0, 0, 1), Date.UTC(), new Date(8.64e15 + 1).getTime(),
         new Date(-1e14).toISOString(), new Date(1e15).toISOString(),
         new Date(Date.UTC(-1, 0)).toUTCString()].join("|");"#,
        "1767225600000|917827200000|-62198755200000|8640000000000000|NaN|NaN|NaN|-001199-02-15T14:13:20.000Z|+033658-09-27T01:46:40.000Z|Fri, 01 Jan -0001 00:00:00 GMT",
    );
}

#[test]
fn local_fields_follow_the_zone() {
    // Whatever the zone, local fields are the UTC ones moved by the offset.
    agree(
        r#"const d = new Date(Date.UTC(2026, 11, 13, 2, 42, 5, 7));
        const shifted = new Date(d.getTime() - d.getTimezoneOffset() * 60000);
        const same = [
            d.getFullYear() === shifted.getUTCFullYear(),
            d.getMonth() === shifted.getUTCMonth(),
            d.getDate() === shifted.getUTCDate(),
            d.getHours() === shifted.getUTCHours(),
            d.getMinutes() === shifted.getUTCMinutes(),
            new Date(2026, 0, 15, 10, 30).getHours() === 10,
            new Date(2026, 13, 1).getMonth() === 1,
            new Date(2026, 0, 0).getDate() === 31,
            new Date(99, 0).getFullYear() === 1999,
            Date.parse(d.toString()) === Math.floor(d.getTime() / 1000) * 1000,
            Date.parse("2026-12-13T10:20") === new Date(2026, 11, 13, 10, 20).getTime(),
        ];
        same.join();"#,
        "true,true,true,true,true,true,true,true,true,true,true",
    );
}

#[test]
fn parsing() {
    agree(
        r#"["2026-12-13", "2026-12", "2026-12-13T10:20:30.5Z", "2026-12-13T10:20:30.123456Z",
         "2026-12-13T10:20:30+05:30", "+002026-12-13T00:00:00Z", "-000001-01-01T00:00:00Z",
         "-000000-01-01T00:00:00Z", "2026-02-30", "2026-13-01", "2026-12-13T24:01Z",
         "13 Dec 2026 10:00 GMT", "Sun, 13 Dec 2026 02:42:05 GMT",
         "Sun Dec 13 2026 07:42:05 GMT+0500 (Maldives Time)", "Dec 13 2026 10:00 EST",
         "Dec 13 2026 10:00:00.250 UTC", "Thu, 01 Jan 1970 00:00:00 GMT+0100", "garbage", ""]
            .map(Date.parse).join("|");"#,
        "1797120000000|1796083200000|1797157230500|1797157230123|1797137430000|1797120000000|-62198755200000|NaN|1772409600000|NaN|NaN|1797156000000|1797129725000|1797129725000|1797174000000|1797156000250|-3600000|NaN|NaN",
    );
}

#[test]
fn setters() {
    agree(
        r#"const x = new Date(Date.UTC(2026, 11, 13, 2, 42, 5, 7));
        const r = [x.setUTCHours(5), x.setUTCMinutes(1, 2, 3), x.setUTCSeconds(59),
            x.setUTCMilliseconds(999), x.setUTCDate(31), x.setUTCMonth(1),
            x.setUTCFullYear(2024, 1, 29), x.setTime(0), x.setTime("12")];
        const n = new Date(NaN);
        r.push(n.setHours(1), n.setUTCFullYear(2020, 5), new Date(0).setUTCMinutes());
        r.join("|");"#,
        "1797140525007|1797138062003|1797138119003|1797138119999|1798693319999|1772514119999|1709182919999|0|12|NaN|1590969600000|NaN",
    );
}

#[test]
fn conversions_and_errors() {
    agree(
        r#"const d = new Date(5);
        const names: string[] = [];
        for (const f of [() => new Date(NaN).toISOString(), () => Date.prototype.getTime.call({}),
                         () => (d as any)[Symbol.toPrimitive]("x")]) {
            try { f(); } catch (e) { names.push((e as Error).name); }
        }
        [d + 1 === d.toString() + "1", d.valueOf() - 0, +d, String(new Date(NaN)),
         new Date(NaN).toJSON(), Object.prototype.toString.call(d), typeof Date(), Date.length,
         new Date(d).getTime(), new Date({ valueOf() { return 9; } }).getTime(),
         new Date(null).getTime(), names.join()].join("|");"#,
        "true|5|5|Invalid Date||[object Date]|string|7|5|9|0|RangeError,TypeError,TypeError",
    );
}
