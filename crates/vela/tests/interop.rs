//! Native interop: typed host functions of any arity, conversions both ways, errors both
//! ways, handles instead of copies, and callbacks kept with `Persistent` and called
//! later from Rust.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use vela::prelude::*;
use vela::{Rt, Value};

fn app() -> Rt {
    let mut rt = Rt::new();
    rt.module("app")
        .function("add", |a: f64, b: f64| a + b)
        .unwrap()
        .function("none", || "nothing")
        .unwrap()
        .function("repeat", |text: &str, times: u32| {
            text.repeat(times as usize)
        })
        .unwrap()
        .function("sum", |values: Vec<f64>| values.iter().sum::<f64>())
        .unwrap()
        .function("pair", |pair: (String, i32)| (pair.1, pair.0))
        .unwrap()
        .function("maybe", |value: Option<f64>| value.map(|n| n * 2.0))
        .unwrap()
        .function("counts", |words: Vec<String>| {
            let mut counts = BTreeMap::new();
            for word in words {
                *counts.entry(word).or_insert(0u32) += 1;
            }
            counts
        })
        .unwrap()
        .function("parse", |text: String| text.parse::<i64>())
        .unwrap()
        .function("strict", |n: i32| -> Result<i32, Throw> {
            if n < 0 {
                Err(Throw::range_error("n must not be negative"))
            } else {
                Ok(n)
            }
        })
        .unwrap()
        .function(
            "throwValue",
            |cx: &mut Cx, value: JsValue| -> Result<(), Throw> {
                let _ = cx;
                Err(Throw::Value(value))
            },
        )
        .unwrap()
        // Handles: reads one property of a big object, copying nothing else.
        .function(
            "userId",
            |cx: &mut Cx, response: Object| -> Result<f64, Throw> {
                let user: Object = response.get(cx, "user")?;
                user.get(cx, "id")
            },
        )
        .unwrap()
        .function("total", |cx: &mut Cx, rows: Array| -> Result<f64, Throw> {
            let mut total = 0.0;
            for row in rows.values(cx)? {
                total += row.get::<f64>(cx, "amount")?;
            }
            Ok(total)
        })
        .unwrap()
        .function(
            "make",
            |cx: &mut Cx, name: String| -> Result<Object, Throw> {
                let object = cx.new_object()?;
                object.set(cx, "name", name)?;
                object.set(cx, "tags", vec!["a", "b"])?;
                Ok(object)
            },
        )
        .unwrap();
    rt
}

fn run(source: &str) -> Result<Value, String> {
    app()
        .run_source("main.ts", source)
        .map_err(|error| error.to_string())
}

fn texts(items: &[&str]) -> Value {
    Value::Array(items.iter().map(|&item| Value::from(item)).collect())
}

#[test]
fn typed_functions_convert_their_arguments_and_results() {
    let source = r#"
        import { add, none, repeat, sum, pair, maybe, counts, make } from "app";
        const made = make("x");
        [
          String(add(20, 22)), none(), repeat("ab", 3), String(sum([1, 2, 3.5])),
          pair(["n", 7]).join(","), String(maybe(4)), String(maybe(undefined)), String(maybe(null)),
          Object.entries(counts(["a", "b", "a"])).join(";"), made.name + made.tags.join(""),
        ];
    "#;
    assert_eq!(
        run(source).unwrap(),
        texts(&[
            "42",
            "nothing",
            "ababab",
            "6.5",
            "7,n",
            "8",
            "undefined",
            "undefined",
            "a,2;b,1",
            "xab"
        ])
    );
}

#[test]
fn wrong_arguments_throw_type_errors_javascript_can_catch() {
    let source = r#"
        import { add, repeat, sum, strict } from "app";
        const out: string[] = [];
        const attempt = (f: () => unknown) => {
          try { f(); out.push("no error"); } catch (e) { out.push((e as Error).name + ": " + (e as Error).message); }
        };
        attempt(() => add(1, "2" as any));
        // @ts-ignore: a missing argument is undefined.
        attempt(() => add(1));
        attempt(() => repeat("x", 1.5));
        attempt(() => repeat("x", -1));
        attempt(() => sum([1, "x"] as any));
        attempt(() => strict(-1));
        out;
    "#;
    assert_eq!(
        run(source).unwrap(),
        texts(&[
            "TypeError: The \"arg1\" argument must be of type number. Received type string ('2')",
            "TypeError: The \"arg1\" argument must be of type number. Received undefined",
            "RangeError: The \"arg1\" argument must be an integer >= 0 and <= 4294967295. Received 1.5",
            "RangeError: The \"arg1\" argument must be an integer >= 0 and <= 4294967295. Received -1",
            "TypeError: The \"arg0\" argument: [1] must be of type number. Received type string ('x')",
            "RangeError: n must not be negative",
        ])
    );
}

#[test]
fn rust_errors_become_javascript_errors_and_values_can_be_thrown() {
    let source = r#"
        import { parse, throwValue } from "app";
        const out: string[] = [];
        try { parse("12x"); } catch (e) { out.push(String(e instanceof Error) + " " + (e as Error).message); }
        try { throwValue({ code: 7 }); } catch (e) { out.push("code " + (e as any).code); }
        out.push(String(parse("-12")));
        out;
    "#;
    assert_eq!(
        run(source).unwrap(),
        texts(&["true invalid digit found in string", "code 7", "-12"])
    );
}

#[test]
fn handles_read_only_what_they_need() {
    let source = r#"
        import { userId, total } from "app";
        const rows = [];
        for (let i = 0; i < 1000; i++) rows.push({ amount: i, note: "row " + i });
        const response = { user: { id: 42, name: "x", history: rows }, rows };
        [userId(response), total(rows)];
    "#;
    assert_eq!(
        run(source).unwrap(),
        Value::Array(vec![Value::Number(42.0), Value::Number(499_500.0)])
    );
}

#[test]
fn an_uncaught_host_error_names_its_class() {
    let error = run(r#"import { strict } from "app"; strict(-5);"#).unwrap_err();
    assert!(
        error.contains("RangeError: n must not be negative"),
        "{error}"
    );
}

#[test]
fn callbacks_are_kept_and_called_later_from_rust() {
    let mut rt = app();
    let handlers: Rc<RefCell<Vec<Persistent<Function>>>> = Rc::default();
    let kept = handlers.clone();
    rt.module("events")
        .function("on", move |handler: Persistent<Function>| {
            kept.borrow_mut().push(handler)
        })
        .unwrap();
    let program = rt
        .load_source(
            "main.ts",
            r#"
            import { on } from "events";
            const seen: string[] = [];
            on((name: string, n: number) => { seen.push(name + n); return n * 2; });
            on((name: string) => { Promise.resolve().then(() => seen.push("microtask after " + name)); return 0; });
            seen;
            "#,
        )
        .unwrap();
    let mut run = rt.start(&program).unwrap();
    run.run_until_idle().unwrap();
    let doubled: f64 = run.call(&handlers.borrow()[0], ("click", 21.0)).unwrap();
    assert_eq!(doubled, 42.0);
    let _: f64 = run.call(&handlers.borrow()[1], ("key",)).unwrap();
    // The handle survives collections: it is a root.
    run.enter(|cx| {
        let seen: Vec<String> = Vec::from_js(cx, cx.result()).unwrap();
        assert_eq!(seen, ["click21", "microtask after key"]);
    })
    .unwrap();
    // A throw from the callback comes back as the error.
    let program = rt
        .load_source(
            "main.ts",
            r#"import { on } from "events"; on(() => { throw new TypeError("boom"); }); 0;"#,
        )
        .unwrap();
    handlers.borrow_mut().clear();
    let mut run = rt.start(&program).unwrap();
    run.run_until_idle().unwrap();
    let error = run.call::<f64>(&handlers.borrow()[0], ()).unwrap_err();
    assert!(error.to_string().contains("TypeError: boom"), "{error}");
}

#[test]
fn stale_handles_are_refused() {
    let mut rt = Rt::new();
    let kept: Rc<RefCell<Option<JsValue>>> = Rc::default();
    let store = kept.clone();
    let load = kept.clone();
    rt.module("app")
        .function("keep", move |value: JsValue| {
            *store.borrow_mut() = Some(value)
        })
        .unwrap()
        .function("read", move |cx: &mut Cx| -> Result<f64, Throw> {
            let value = load.borrow().expect("kept");
            f64::from_js(cx, value)
        })
        .unwrap();
    let error = rt
        .run_source(
            "main.ts",
            r#"import { keep, read } from "app"; keep(1); read();"#,
        )
        .unwrap_err();
    assert!(error.to_string().contains("root it to keep it"), "{error}");
}

#[test]
fn declarations_follow_the_rust_types() {
    let rt = app();
    let declaration = rt.declaration("app").unwrap();
    for expected in [
        "(arg0: number, arg1: number): number;",
        "(): string;",
        "(arg0: string, arg1: number): string;",
        "(arg0: number[]): number;",
        "(arg0: [string, number]): [number, string];",
        "(arg0: number | undefined | null): number | undefined;",
        "(arg0: string[]): Record<string, number>;",
        "(arg0: object): number;",
        "(arg0: unknown[]): number;",
    ] {
        assert!(
            declaration.contains(expected),
            "{expected} in:\n{declaration}"
        );
    }
}
