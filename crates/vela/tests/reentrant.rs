//! Host functions that call JavaScript while they run (`Cx::call`): what native addons do.

use vela::prelude::*;
use vela::{Rt, Value};

fn rt(stress: bool) -> Rt {
    let mut rt = Rt::new();
    rt.module("host")
        // `call(f, x)`: `f(x)`, what it throws thrown on.
        .function("call", |cx: &mut Cx, f: JsValue, x: JsValue| -> Result<JsValue, Throw> {
            let this = cx.undefined();
            cx.call(f, this, &[x])
        })
        // `attempt(f)`: `"ok:" + f()`, or `"caught:" + its message` when it throws.
        .unwrap()
        .function("attempt", |cx: &mut Cx, f: JsValue| -> Result<String, Throw> {
            let this = cx.undefined();
            match cx.call(f, this, &[]) {
                Ok(value) => Ok(format!("ok:{}", cx.as_number(value)?.unwrap_or(f64::NAN))),
                Err(Throw::Value(thrown)) => {
                    let message = cx.get(thrown, "message")?;
                    let message = match cx.as_string(message)? {
                        Some(text) => cx.to_rust_string(text)?,
                        None => String::from("?"),
                    };
                    Ok(format!("caught:{message}"))
                }
                Err(other) => Err(other),
            }
        })
        .unwrap()
        // `keep(f)`: an object made before `f` runs, kept on the handle stack through it.
        .function("keep", |cx: &mut Cx, f: JsValue| -> Result<JsValue, Throw> {
            let scope = cx.handles_len();
            let object = cx.new_object()?;
            let label = cx.string("kept")?;
            cx.set(object, "label", label)?;
            let held = cx.push_handle(object)?;
            let f = cx.push_handle(f)?;
            for _ in 0..3 {
                let f = cx.handle_at(f)?;
                let this = cx.undefined();
                cx.call(f, this, &[])?;
            }
            let object = cx.handle_at(held)?;
            let label = cx.get(object, "label")?;
            cx.truncate_handles(scope);
            Ok(label)
        })
        .unwrap();
    rt.set_gc_stress(stress);
    rt
}

fn run(source: &str) -> Result<Value, String> {
    let mut results = Vec::new();
    for stress in [false, true] {
        let rt = rt(stress);
        results.push(rt.run_source("main.ts", source).map_err(|error| error.to_string()));
    }
    assert_eq!(results[0], results[1], "with and without GC stress");
    results.pop().unwrap()
}

#[test]
fn host_calls_javascript_and_gets_its_result() {
    let source = r#"
        import { call } from "host";
        const out = [call((x: number) => x * 2, 21)];
        // Nested: JavaScript inside the host call calls the host again.
        out.push(call((x: number) => call((y: number) => y + 1, x) * 2, 1));
        out.push(call(function (this: unknown) { return this === undefined ? "undefined this" : "other"; }, 0));
        out.push(call(Math.max, 7));
        out.join(" ");
    "#;
    assert_eq!(run(source).unwrap(), Value::from("42 4 undefined this 7"));
}

#[test]
fn throws_cross_the_host_call_both_ways() {
    let source = r#"
        import { call, attempt } from "host";
        const out: string[] = [];
        try { call(() => { throw new TypeError("boom"); }, 0); } catch (e) { out.push((e instanceof TypeError) + " " + (e as Error).message); }
        // An error the VM raises inside the callback.
        try { call(() => (null as any).x, 0); } catch (e) { out.push((e as Error).constructor.name); }
        // A non-error value.
        try { call(() => { throw 42; }, 0); } catch (e) { out.push(String(e)); }
        // The host catches it and carries on.
        out.push(attempt(() => { throw new RangeError("handled"); }));
        out.push(attempt(() => 5));
        // A try inside the callback stays inside it.
        out.push(call(() => { try { throw 1; } catch { return "inner"; } }, 0));
        // Nested throws unwind only their own level.
        out.push(attempt(() => call(() => { throw new Error("deep"); }, 0)));
        out.join(" | ");
    "#;
    assert_eq!(
        run(source).unwrap(),
        Value::from("true boom | TypeError | 42 | caught:handled | ok:5 | inner | caught:deep")
    );
}

#[test]
fn generators_on_either_side_of_a_host_call() {
    let source = r#"
        import { call } from "host";
        function* inside() { yield call((x: number) => x + 1, 1); yield call((x: number) => x + 2, 1); }
        const out = [[...inside()].join(",")];
        // A generator made outside, stepped from inside the host call.
        function* counter() { let i = 0; for (;;) yield i++; }
        const it = counter();
        out.push(call(() => it.next().value + it.next().value, 0));
        // A generator made and finished inside, while one outside is suspended.
        function* outer() { yield call(() => [...(function* () { yield 1; yield 2; })()].join("+"), 0); }
        out.push(outer().next().value);
        out.join(" ");
    "#;
    assert_eq!(run(source).unwrap(), Value::from("2,3 1 1+2"));
}

#[test]
fn the_handle_stack_keeps_values_through_javascript() {
    let source = r#"
        import { keep } from "host";
        let garbage: unknown[] = [];
        keep(() => { for (let i = 0; i < 2000; i++) garbage.push({ i, s: "x" + i }); garbage = []; });
    "#;
    assert_eq!(run(source).unwrap(), Value::from("kept"));
}

#[test]
fn nesting_too_deep_is_a_range_error() {
    let source = r#"
        import { call } from "host";
        const deep = (n: number): number => call(deep, n + 1);
        let out = "none";
        try { deep(0); } catch (e) { out = (e as Error).constructor.name + ": " + (e as Error).message; }
        out;
    "#;
    assert_eq!(run(source).unwrap(), Value::from("RangeError: Maximum call stack size exceeded"));
}
