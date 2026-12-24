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
        // `make(name)`: a function with a native body that sums its arguments, says how
        // it was called, and calls back the callback it is given.
        .function("make", |cx: &mut Cx, name: String| -> Result<JsValue, Throw> {
            let function = cx.new_function(&name, 2, |cx, call| {
                let mut sum = 0.0;
                for index in 0..call.args.len() {
                    sum += cx.as_number(cx.argument(call.args, index)?)?.unwrap_or(0.0);
                }
                let construct = cx.kind(call.new_target)? != vela::Kind::Undefined;
                if construct {
                    // `new`: `this` is the new object.
                    cx.set(call.this, "sum", cx.number(sum))?;
                    return Ok(cx.undefined());
                }
                let last = cx.argument(call.args, call.args.len().wrapping_sub(1))?;
                if cx.as_function(last)?.is_some() {
                    let this = call.this;
                    return cx.call(last, this, &[cx.number(sum)]);
                }
                Ok(cx.number(sum))
            })?;
            Ok(function.value())
        })
        .unwrap()
        // `maker()`: a native function that makes native functions.
        .function("maker", |cx: &mut Cx| -> Result<JsValue, Throw> {
            let outer = cx.new_function("maker", 0, |cx, call| {
                let base = cx.as_number(cx.argument(call.args, 0)?)?.unwrap_or(0.0);
                let inner = cx.new_function("adder", 1, move |cx, call| {
                    let x = cx.as_number(cx.argument(call.args, 0)?)?.unwrap_or(0.0);
                    Ok(cx.number(base + x))
                })?;
                Ok(inner.value())
            })?;
            Ok(outer.value())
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
fn functions_with_native_bodies() {
    let source = r#"
        import { make, maker } from "host";
        const add: any = make("add");
        const out: unknown[] = [add(1, 2, 3), add.name, add.length, typeof add, String(add)];
        out.push(add.call({ k: 1 }, 4, function (this: { k: number }, s: number) { return s * 10 + this.k; }));
        const made = new add(5, 6);
        out.push(made.sum, made instanceof add, Object.getPrototypeOf(made) === add.prototype);
        out.push(add.bind(null, 100)(1));
        out.push([1, 2].map((x) => add(x, x)).join(","));
        out.push(Object.getOwnPropertyNames(add).join(","));
        const adder: any = maker()(40);
        out.push(adder(2), adder.name);
        out.join(" | ");
    "#;
    assert_eq!(
        run(source).unwrap(),
        Value::from(
            "6 | add | 2 | function | function add() { [native code] } | 41 | 11 | true | true | 101 | 2,4 | \
             length,name,prototype | 42 | adder"
        )
    );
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

/// The body of a native function goes when the function does, and what the function was
/// made to keep stays as long as it.
#[test]
fn native_bodies_are_collected() {
    use std::rc::Rc;
    let kept = Rc::new(());
    let body = kept.clone();
    let mut rt = Rt::new();
    rt.module("host")
        .function("make", move |cx: &mut Cx, held: JsValue| -> Result<JsValue, Throw> {
            let counted = body.clone();
            let function = cx.new_function_with("held", 0, held, move |_, call| {
                let _ = &counted;
                Ok(call.held)
            })?;
            Ok(function.value())
        })
        .unwrap()
        .function("alive", move |_: &mut Cx| -> Result<f64, Throw> { Ok(Rc::strong_count(&kept) as f64) })
        .unwrap();
    rt.set_gc_stress(true);
    let source = r#"
        import { make, alive } from "host";
        let last: any = null;
        for (let i = 0; i < 50; i++) last = make({ i });
        [last().i, last() === last(), alive() < 10].join(" ");
    "#;
    assert_eq!(rt.run_source("main.ts", source).unwrap(), Value::from("49 true true"));
}

/// Code a run loads goes into the program it runs. A second run of the same program, in the
/// middle of the first or after it, neither meets that code nor adds to it.
#[test]
fn runs_of_one_program_keep_what_they_load_apart() {
    use std::{cell::RefCell, rc::Rc};
    let said: Rc<RefCell<Vec<String>>> = Rc::default();
    let program: Rc<RefCell<Option<Rc<vela::Program>>>> = Rc::default();
    let made = |name: &'static str, between: Option<Rt>| {
        let mut rt = Rt::new();
        let (said, program) = (said.clone(), program.clone());
        rt.module("host")
            .function("say", move |text: String| said.borrow_mut().push(format!("{name}: {text}")))
            .unwrap()
            .function("between", move || {
                let program = program.borrow().clone().unwrap();
                if let Some(rt) = &between {
                    rt.run_program(&program, "@entry").unwrap();
                }
            })
            .unwrap();
        rt
    };
    let outer = made("outer", Some(made("inner", None)));
    let source = r#"
        import { say, between } from "host";
        const make = (body) => Function("n", "f", body);
        const first = make("switch (n) { case 'one': return 'first ' + n + f(1.5); default: return 'lost ' + n }");
        say(first("one", (x) => "<" + x + ">"));
        between();
        const second = make("const g = (s) => { throw new RangeError(s + 12345678901234567890n) }; try { g('second ') } catch (e) { return e.message + f(2.5) }");
        say(second("two", (x) => "[" + x + "]") + " " + first("one", () => "") + " " + first("x"));
    "#;
    *program.borrow_mut() = Some(Rc::new(outer.load_source("runs.ts", source).unwrap()));
    let loaded = program.borrow().clone().unwrap();
    outer.run_program(&loaded, "@entry").unwrap();
    outer.run_program(&loaded, "@entry").unwrap();
    let run = |name: &str| {
        let second = "second 12345678901234567890[2.5] first one lost x";
        [format!("{name}: first one<1.5>"), format!("{name}: {second}")]
    };
    let [[a, d], [b, c]] = [run("outer"), run("inner")];
    let once = [a, b, c, d];
    assert_eq!(*said.borrow(), [once.clone(), once].concat());
}
