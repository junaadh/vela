//! The garbage collector: memory stays bounded while garbage piles up, live values
//! survive collections, the heap limit holds, and strings sharing a block stay intact.

use std::path::Path;
use vela::{Limits, Options, Rt, Value};

fn rt(typed: bool, heap_bytes: usize) -> Rt {
    let mut rt = Rt::new();
    rt.set_options(Options {
        use_type_evidence: typed,
    });
    rt.set_limits(Limits {
        heap_bytes,
        steps: u64::MAX,
        ..Default::default()
    });
    rt
}

fn run(rt: &Rt, source: &str) -> Result<Value, String> {
    rt.run_source(Path::new("gc.ts"), source)
        .map_err(|error| error.to_string())
}

/// A million short-lived strings and closures, far more than the 4 MB limit would hold if
/// none were freed.
#[test]
fn garbage_is_reclaimed_within_the_limit() {
    let source = r#"
        function run(n: number) {
            let kept = 0;
            for (let i = 0; i < n; i++) {
                const s = "item-" + i;
                const f = () => s;
                kept = kept + (f() === "" ? 0 : 1);
            }
            return kept;
        }
        run(1000000);
    "#;
    for typed in [false, true] {
        let rt = rt(typed, 4 << 20);
        assert_eq!(run(&rt, source), Ok(Value::Number(1_000_000.0)));
        assert!(rt.collections() > 0, "typed {typed}: no collection ran");
    }
}

/// Live data past the limit fails the call instead of growing without bound.
#[test]
fn live_data_over_the_limit_fails() {
    let source = r#"
        function run(n: number) {
            let s = "";
            for (let i = 0; i < n; i++) { s = s + "0123456789"; }
            return s === "";
        }
        run(1000000);
    "#;
    let rt = rt(true, 1 << 20);
    assert_eq!(run(&rt, source), Err("heap limit exceeded".into()));
}

/// Values reachable only through closures, cells and globals survive collection at every
/// safe point.
#[test]
fn reachable_values_survive_collection() {
    let source = r#"
        let saved = "start";
        function make(tag) {
            let count = 0;
            return () => { count = count + 1; saved = saved + tag; return tag + count; };
        }
        function run() {
            const a = make("a");
            const b = make("b");
            let out = "";
            for (let i = 0; i < 50; i++) { out = out + a() + b(); }
            return (out === "") + "/" + saved;
        }
        run();
    "#;
    let expected = format!("false/start{}", "ab".repeat(50));
    for typed in [false, true] {
        let rt = rt(typed, 1 << 30);
        rt.set_gc_stress(true);
        assert_eq!(run(&rt, source), Ok(Value::from(expected.as_str())));
        assert!(rt.collections() > 100);
    }
}

/// Appending in place writes past the end of the longest string in a block. A shorter
/// string sharing the block must copy instead, or it would overwrite the longer one.
#[test]
fn strings_sharing_a_block_stay_intact() {
    let source = r#"
        function run() {
            const base = "" + 12;
            const x = base + "x";
            const y = base + "y";
            const xx = x + "x";
            const xy = x + "y";
            return base + "," + x + "," + y + "," + xx + "," + xy;
        }
        run();
    "#;
    for gc_stress in [false, true] {
        let rt = rt(true, 1 << 30);
        rt.set_gc_stress(gc_stress);
        assert_eq!(run(&rt, source), Ok(Value::from("12,12x,12y,12xx,12xy")));
    }
}

/// Text put in front of a long string is written into the room before it. Only one string
/// can have that room, and the strings that were there before stay as they are.
#[test]
fn long_strings_share_their_units_with_longer_ones() {
    let source = r#"
        function run(last) {
            const body = "0123456789".repeat(9000) + last;
            const same = (text, ...parts) => text.length === parts.join("").length && text === parts.join("");
            const part = body.slice(5, 70000);
            const one = "<a>" + body;
            // The room before it is taken: a copy.
            const two = "<bc>" + body;
            const both = "[" + one;
            const more = both + "]";
            const other = both + ")";
            const wide = "€" + body;
            const inner = body.slice(80000);
            let far = body;
            for (let i = 0; i < 40; i++) { far = "prefix of some length ".repeat(20) + far; }
            return [
                same(body, "0123456789".repeat(9000), last), same(part, body.slice(5, 70000)),
                same(one, "<a>", body), same(two, "<bc>", body), same(both, "[<a>", body),
                same(more, "[<a>", body, "]"), same(other, "[<a>", body, ")"),
                same(wide, "€", body), same(inner, "0123456789".repeat(1000), last),
                same(far, "prefix of some length ".repeat(800), body),
            ].join();
        }
        run("z") + "/" + run("€");
    "#;
    let all = ["true"; 10].join(",");
    for gc_stress in [false, true] {
        let rt = rt(true, 1 << 30);
        rt.set_gc_stress(gc_stress);
        assert_eq!(run(&rt, source), Ok(Value::from(format!("{all}/{all}").as_str())));
    }
}

/// A million short-lived objects, some growing past their first storage chunk.
#[test]
fn garbage_objects_are_reclaimed() {
    let source = r#"
        function run(n: number) {
            let total = 0;
            for (let i = 0; i < n; i++) {
                const o = {a: i, b: 1, c: 2, d: 3};
                o.e = 4;
                total = total + o.a - i + o.e;
            }
            return total;
        }
        run(1000000);
    "#;
    for typed in [false, true] {
        let rt = rt(typed, 4 << 20);
        assert_eq!(run(&rt, source), Ok(Value::Number(4_000_000.0)));
        assert!(rt.collections() > 0, "typed {typed}: no collection ran");
    }
}

/// A linked list reachable only through object properties survives collection at every
/// safe point.
#[test]
fn object_graphs_survive_collection() {
    let source = r#"
        function run() {
            let list = null;
            for (let i = 0; i < 200; i++) {
                list = {value: "v" + i, next: list};
            }
            let out = "";
            let count = 0;
            while (list !== null) {
                if (count < 3) { out = out + list.value; }
                count++;
                list = list.next;
            }
            return out + "/" + count;
        }
        run();
    "#;
    for typed in [false, true] {
        let rt = rt(typed, 1 << 30);
        rt.set_gc_stress(true);
        assert_eq!(run(&rt, source), Ok(Value::from("v199v198v197/200")));
    }
}

#[test]
fn garbage_arrays_are_reclaimed() {
    let source = r#"
        function run(n: number) {
            let total = 0;
            for (let i = 0; i < n; i++) {
                const a = [i, 1];
                a.push(2);
                a[3] = 3;
                total = total + a[0] - i + a.length;
            }
            return total;
        }
        run(500000);
    "#;
    for typed in [false, true] {
        let rt = rt(typed, 4 << 20);
        assert_eq!(run(&rt, source), Ok(Value::Number(2_000_000.0)));
        assert!(rt.collections() > 0, "typed {typed}: no collection ran");
    }
}

/// Elements reachable only through arrays, some grown past their first chunk, survive
/// collection at every safe point.
#[test]
fn array_elements_survive_collection() {
    let source = r#"
        function run() {
            const rows = [];
            for (let i = 0; i < 50; i++) {
                const row = [];
                for (let j = 0; j < 10; j++) { row.push("r" + i + "c" + j); }
                rows.push(row);
            }
            return rows[49][9] + rows[0].join("") .slice(0, 8) + rows.length + rows[25].slice(-1);
        }
        run();
    "#;
    for typed in [false, true] {
        let rt = rt(typed, 1 << 30);
        rt.set_gc_stress(true);
        assert_eq!(run(&rt, source), Ok(Value::from("r49c9r0c0r0c150r25c9")));
    }
}

/// `"" + text` is the text, not a copy: a hundred of a long one fit where two copies would
/// not. Appending to one leaves the others alone.
#[test]
fn adding_to_the_empty_string_shares_the_text() {
    let source = r#"
        function run() {
            const text = "ab".repeat(200000);
            const empty = text.slice(0, 0);
            const kept = [];
            for (let i = 0; i < 100; i++) { kept.push(empty + text); }
            const longer = kept[0] + "!";
            return [kept.length, kept[99] === text, kept[0].length, longer.length, longer.slice(-2), typeof ("" + 1)].join();
        }
        run();
    "#;
    for typed in [false, true] {
        let rt = rt(typed, 8 << 20);
        assert_eq!(run(&rt, source), Ok(Value::from("100,true,400000,400001,b!,string")));
    }
}

/// A long slice shares its string's units: they outlive the string, appending to either
/// leaves the other alone, and a slice of a slice keeps them too.
#[test]
fn long_slices_outlive_their_string() {
    let source = r#"
        function part() {
            let text = "";
            for (let i = 0; i < 400; i++) { text = text + (i % 10); }
            const view = text.slice(5, 305);
            const inner = view.slice(10, 210);
            const head = text.slice(0, 200);
            const longer = view + "!";
            const grown = head + "?";
            text = text + "!";
            return [view, inner, head, longer, grown, text.slice(-3)];
        }
        function run() {
            const p = part();
            let noise = "";
            for (let i = 0; i < 2000; i++) { noise = noise + "zzzzzzzz"; }
            const digits = (n, from) => { let s = ""; for (let i = 0; i < n; i++) { s = s + ((i + from) % 10); } return s; };
            return [
                p[0] === digits(300, 5), p[1] === digits(200, 5), p[2] === digits(200, 0),
                p[3] === digits(300, 5) + "!", p[4] === digits(200, 0) + "?", p[5], noise.length,
            ].join();
        }
        run();
    "#;
    for gc_stress in [false, true] {
        for typed in [false, true] {
            let rt = rt(typed, 1 << 30);
            rt.set_gc_stress(gc_stress);
            assert_eq!(run(&rt, source), Ok(Value::from("true,true,true,true,true,89!,16000")));
        }
    }
}

#[test]
fn host_collection_request_runs_at_the_return_safe_point() {
    let mut rt = Rt::new();
    rt.module("collector")
        .function("collect", |cx: &mut vela::Cx| cx.request_collection())
        .unwrap();
    let value = run(&rt, r#"
        import { collect } from "collector";
        const live = {value: 42};
        for (let i = 0; i < 8; i++) collect();
        live.value;
    "#).unwrap();
    assert_eq!(value, Value::Number(42.0));
    assert!(rt.collections() >= 8);
}

/// Weak stores through collections at every safe point: live keys keep their values, also
/// through other weak maps, and tables stay right as entries die between them.
#[test]
fn weak_stores_survive_a_collection_at_every_step() {
    let source = r#"
        function run() {
            const maps = [new WeakMap<object, unknown>(), new WeakMap<object, unknown>()];
            const kept: object[] = [];
            const head = {};
            let at: object = head;
            for (let i = 0; i < 60; i++) {
                const next = { i };
                maps[i % 2].set(at, next);
                maps[1 - i % 2].set({ i }, { i });
                at = next;
                if (i % 5 === 0) { kept.push(next); }
            }
            const seen = new WeakSet<object>(kept);
            for (let i = 0; i < 40; i++) { seen.add({ i }); }
            seen.delete(kept[3]);
            const ref = new WeakRef(kept[1]);
            const registry = new FinalizationRegistry(() => {});
            for (let i = 0; i < 40; i++) { registry.register({ i }, { i }, i % 2 ? kept[0] : { i }); }
            let steps = 0;
            for (let node: object | undefined = head; node !== undefined; steps++) {
                node = (maps[0].get(node) ?? maps[1].get(node)) as object | undefined;
            }
            return [steps, kept.filter((k) => seen.has(k)).length, ref.deref() === kept[1],
                registry.unregister(kept[0]), registry.unregister(kept[0])].join();
        }
        run();
    "#;
    for typed in [false, true] {
        let rt = rt(typed, 64 << 20);
        rt.set_gc_stress(true);
        assert_eq!(run(&rt, source), Ok(Value::String("61,11,true,true,false".encode_utf16().collect())), "typed {typed}");
    }
}
