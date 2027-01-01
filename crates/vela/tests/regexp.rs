//! Regular expressions: `RegExp`, its prototype's methods, the string methods that take a
//! pattern, and literals. Expected output comes from Node 26; errors compare by class,
//! since their messages are Vela's own. Every case runs with and without type evidence,
//! each with and without a garbage collection at every safe point.

use std::path::{Path, PathBuf};
use vela::{Options, Rt, Value};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/regexp")
        .join(name)
}

fn run(rt: &Rt, path: &Path, source: Option<&str>) -> Result<String, String> {
    let result = match source {
        Some(source) => rt.run_source(path, source),
        None => rt.run(path),
    };
    result
        .map_err(|error| error.to_string())
        .map(|value| match value {
            Value::String(units) => String::from_utf16_lossy(&units),
            other => format!("{other:?}"),
        })
}

/// What `source` (or the fixture at `path`) gives in every configuration.
fn outcomes(path: &Path, source: Option<&str>) -> Vec<Result<String, String>> {
    let mut out = Vec::new();
    for gc_stress in [false, true] {
        for use_type_evidence in [false, true] {
            let mut rt = Rt::new();
            rt.set_options(Options { use_type_evidence });
            rt.set_gc_stress(gc_stress);
            out.push(run(&rt, path, source));
        }
    }
    out
}

#[track_caller]
fn agree(source: &str, expected: &str) {
    for got in outcomes(Path::new("case.ts"), Some(source)) {
        assert_eq!(got, Ok(expected.to_string()), "{source}");
    }
}

#[test]
fn regexp_matches_node() {
    for name in ["probe", "plain"] {
        let expected = std::fs::read_to_string(fixture(&format!("{name}.txt"))).unwrap();
        for got in outcomes(&fixture(&format!("{name}.mjs")), None) {
            assert_eq!(got.as_deref().map(str::trim_end), Ok(expected.trim_end()));
        }
    }
}

#[test]
fn literals_make_a_regexp_each_time() {
    agree(
        r#"const make = () => /a+/g;
        const [x, y] = [make(), make()];
        x.lastIndex = 2;
        [x === y, y.lastIndex, String(x), x instanceof RegExp].join();"#,
        "false,0,/a+/g,true",
    );
}

#[test]
fn string_methods_take_patterns() {
    agree(
        r#"const date = /(?<y>\d{4})-(?<m>\d{2})/u;
        [
            "on 2026-12 and 2027-01".replace(/(\d{4})-(\d{2})/g, "$2/$1"),
            "2026-12".replace(date, "$<m>.$<y>"),
            "a1b22c333".split(/\d+/).join("|"),
            [..."x1y2".matchAll(/\d/g)].map((m) => m.index).join(),
            "abc".search(/c/),
            "aaa".replaceAll(/a/g, (m, at) => String(at)),
            "x".includes("x"),
        ].join(" ");"#,
        "on 12/2026 and 01/2027 12.2026 a|b|c| 1,3 2 012 true",
    );
}

#[test]
fn invalid_literals_are_early_errors() {
    for source in [
        "const ok = 1;\nconst r = /a(b/;",
        "function never() { return /[z-a]/; }",
    ] {
        for got in outcomes(Path::new("case.js"), Some(source)) {
            let error = got.unwrap_err();
            assert!(
                error.contains("SyntaxError: Invalid regular expression"),
                "{error}"
            );
        }
    }
}

#[test]
fn invalid_patterns_throw_syntax_errors() {
    agree(
        r#"const names = [];
        for (const [source, flags] of [["(", ""], ["a", "gg"], ["a", "uv"], ["a", "x"]]) {
            try { new RegExp(source, flags); } catch (e) { names.push(e.name); }
        }
        names.join();"#,
        "SyntaxError,SyntaxError,SyntaxError,SyntaxError",
    );
}

#[test]
fn sticky_patterns_split_between_whole_characters() {
    agree(
        r#"const face = String.fromCodePoint(0x1f600), text = face + "x" + face + "a";
        const not = "(?!" + face + ")";
        [[not, "yu"], [not, "yv"], [not, "u"], ["x", "yu"], ["(x)|(q)", "yu"], ["(?:)", "yu"]]
            .map(([source, flags]) => text.split(new RegExp(source, flags))
                .map((part) => part === undefined ? "none" : [...part].map((c) => c.codePointAt(0).toString(16)).join("+")).join())
            .join(" ");"#,
        "1f600,78+1f600,61 d83d,de00,78+d83d,de00,61 d83d,de00,78+d83d,de00,61 1f600,1f600+61 1f600,78,none,1f600+61 1f600,78,1f600,61",
    );
}
