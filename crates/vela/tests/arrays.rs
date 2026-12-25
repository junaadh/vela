//! Arrays: literals, indexing, length, the built-in methods, conversions, `for...of`, and
//! arrays crossing the embedding boundary. Expected values come from Node. Every case runs
//! with and without type evidence, each with and without a garbage collection at every
//! safe point.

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
    let source = format!("{source}\n\"\" + run();");
    for gc_stress in [false, true] {
        for typed in [false, true] {
            assert_eq!(
                run(&source, typed, gc_stress),
                Ok(Value::from(expected)),
                "typed {typed}, gc stress {gc_stress}: {source}"
            );
        }
    }
}

#[track_caller]
fn fails(source: &str, message: &str) {
    for typed in [false, true] {
        let error = run(source, typed, false).unwrap_err();
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn literals_and_indexing() {
    agree(
        "function run() { const a = [1, \"two\", true, null, undefined]; return a[0] + \",\" + a[1] + \",\" + a[2] + \",\" + a[3] + \",\" + a[4] + \",\" + a[5] + \",\" + a.length + \",\" + a[\"1\"] + \",\" + a[1.5]; }",
        "1,two,true,null,undefined,undefined,5,two,undefined",
    );
}

#[test]
fn writes_and_growth() {
    agree(
        "function run() { const a = []; for (let i = 0; i < 100; i++) { a[i] = i * 2; } a[a.length] = \"end\"; let s = 0; for (let i = 0; i < 100; i++) { s += a[i]; } return s + \",\" + a.length + \",\" + a[100]; }",
        "9900,101,end",
    );
}

#[test]
fn far_writes_fill_with_undefined() {
    agree(
        "function run() { const a = [1]; a[4] = 5; return a.length + \",\" + a[2] + \",\" + a.join(\"-\"); }",
        "5,undefined,1----5",
    );
}

#[test]
fn length_assignment() {
    agree(
        "function run() { const a = [1, 2, 3, 4, 5]; a.length = 2; const b = a.length; a.length = 4; return b + \",\" + a + \",\" + a.length + \",\" + a[3]; }",
        "2,1,2,,,4,undefined",
    );
}

#[test]
fn push_and_pop() {
    agree(
        "function run() { const a = []; const n = a.push(1, 2); a.push(3); const last = a.pop(); return n + \",\" + last + \",\" + a + \",\" + a.length + \",\" + [].pop(); }",
        "2,3,1,2,2,undefined",
    );
}

#[test]
fn join_and_to_string() {
    agree(
        "function run() { const a = [1, [2, 3], null, undefined, \"x\", {}]; return a.join() + \"|\" + a.join(\" \") + \"|\" + a + \"|\" + [] + \"|\" + [[]] + \"|\" + (\"\" + [1.5, -0, 1e21]); }",
        "1,2,3,,,x,[object Object]|1 2,3   x [object Object]|1,2,3,,,x,[object Object]|||1.5,0,1e+21",
    );
}

#[test]
fn index_of_and_includes() {
    agree(
        "function run() { const a = [1, \"1\", 0 / 0, 2, 1]; return a.indexOf(1) + \",\" + a.indexOf(\"1\") + \",\" + a.indexOf(0 / 0) + \",\" + a.includes(0 / 0) + \",\" + a.indexOf(1, 1) + \",\" + a.indexOf(1, -1) + \",\" + a.includes(3) + \",\" + a.indexOf(9); }",
        "0,1,-1,true,4,4,false,-1",
    );
}

#[test]
fn slice() {
    agree(
        "function run() { const a = [0, 1, 2, 3, 4]; return a.slice(1, 3) + \"|\" + a.slice(-2) + \"|\" + a.slice() + \"|\" + a.slice(3, 1).length + \"|\" + a.slice(-100, 100).length; }",
        "1,2|3,4|0,1,2,3,4|0|5",
    );
}

#[test]
fn arrays_convert_like_their_join() {
    agree(
        "function run() { return ([1, 2] + 1) + \",\" + (+[]) + \",\" + (+[7]) + \",\" + (+[1, 2]) + \",\" + ([2] == 2) + \",\" + ([1, 2] == \"1,2\") + \",\" + ([10] < [9]) + \",\" + ([10] < 9) + \",\" + typeof [] + \",\" + ([] == []) + \",\" + !![]; }",
        "1,21,0,7,NaN,true,true,true,false,object,false,true",
    );
}

#[test]
fn for_of_arrays() {
    agree(
        "function run() { let s = \"\"; for (const x of [3, 1, 2]) { s += x; } let t = 0; const a = [1, 2, 3]; for (let v of a) { v = v * 10; t += v; } return s + \",\" + t; }",
        "312,60",
    );
}

#[test]
fn for_of_sees_pushes() {
    agree(
        "function run() { const a = [1]; let n = 0; for (const x of a) { if (x < 5) { a.push(x + 1); } n++; } return n + \",\" + a; }",
        "5,1,2,3,4,5",
    );
}

#[test]
fn for_of_strings_and_control() {
    agree(
        "function run() { let s = \"\"; outer: for (const c of \"abcdef\") { if (c === \"b\") continue; if (c === \"e\") break outer; s += c; } return s; }",
        "acd",
    );
}

#[test]
fn for_of_var_and_existing() {
    agree(
        "function run() { let x; for (x of [1, 2, 3]) {} for (var y of [\"a\", \"b\"]) {} return x + y; }",
        "3b",
    );
}

#[test]
fn for_of_fresh_bindings() {
    agree(
        "function run() { const fs = []; for (const x of [1, 2, 3]) { fs.push(() => x); } let s = \"\"; for (const f of fs) { s += f(); } return s; }",
        "123",
    );
}

#[test]
fn string_indexing_and_methods() {
    agree(
        "function run() { const s = \"hello\"; return s[1] + s[\"4\"] + s[9] + \",\" + s.indexOf(\"l\") + \",\" + s.indexOf(\"l\", 3) + \",\" + s.indexOf(\"\") + \",\" + s.indexOf(\"z\") + \",\" + s.includes(\"ell\") + \",\" + s.slice(1, -1) + \",\" + s.slice(-3) + \",\" + \"ab\".indexOf(\"\", 9); }",
        "eoundefined,2,3,0,-1,true,ell,llo,2",
    );
}

#[test]
fn nested_arrays_and_objects() {
    agree(
        "function run() { const grid = [[1, 2], [3, 4]]; grid[1][0] += 10; const o = {items: [1, 2]}; o.items.push(3); return grid[1][0] + \",\" + grid + \",\" + o.items.length + \",\" + o.items; }",
        "13,1,2,13,4,3,1,2,3",
    );
}

#[test]
fn methods_on_objects_call_the_property() {
    agree(
        "function run() { const o = {double: (x) => x * 2}; return \"\" + o.double(21) + o[\"double\"](1); }",
        "422",
    );
}

#[test]
fn in_on_arrays() {
    agree(
        "function run() { const a = [5, 6]; return (0 in a) + \",\" + (2 in a) + \",\" + (\"length\" in a) + \",\" + (\"1\" in a); }",
        "true,false,true,true",
    );
}

#[test]
fn arrays_in_closures() {
    agree(
        "function run() { const items = []; const add = (x) => { items.push(x); return items.length; }; add(1); add(2); return add(3) + \",\" + items; }",
        "3,1,2,3",
    );
}

#[test]
fn module_level_arrays() {
    agree(
        "const log = []; function note(x) { log.push(x); } function run() { note(\"a\"); note(\"b\"); return log.join(\"+\"); }",
        "a+b",
    );
}

#[test]
fn arrays_cross_to_the_host_as_snapshots() {
    let source = r#"const a = [1, "x", [true, null], {k: undefined}]; a.push(a.length); a;"#;
    let expected = Value::Array(vec![
        Value::Number(1.0),
        Value::from("x"),
        Value::Array(vec![Value::Boolean(true), Value::Null]),
        Value::Object(vec![("k".encode_utf16().collect(), Value::Undefined)]),
        Value::Number(4.0),
    ]);
    for typed in [false, true] {
        assert_eq!(run(source, typed, false), Ok(expected.clone()));
    }
}

#[test]
fn host_arrays_become_arrays() {
    let module = vela_front::compile_source(
        Path::new("sum.ts"),
        "export function sum(a) { let s = 0; for (const x of a) { s += x; } a.push(0); return s + a.length; }",
        Options::default(),
    )
    .unwrap();
    let program = vela::Program::new(module).unwrap();
    let input = Value::Array(vec![Value::Number(1.0), Value::Number(2.0)]);
    assert_eq!(
        Rt::new().call(&program, "0:sum", &[input]).unwrap(),
        Value::Number(6.0)
    );
}

#[test]
fn cyclic_arrays_fail_to_cross() {
    fails("const a = []; a.push(a); a;", "nested too deeply or cyclic");
}

#[test]
fn named_properties_on_arrays() {
    // What `exec` returns is one: an array with `index`, `input` and `groups`.
    agree(
        r#"function run() {
            const a: any = [1, 2];
            a.name = "n";
            a[Symbol.iterator] = a[Symbol.iterator];
            const keys = Object.keys(a).join();
            const own = Object.getOwnPropertyNames(a).join();
            const has = "name" in a;
            delete a.name;
            Object.defineProperty(a, "hidden", { value: 1 });
            Object.freeze(a);
            let threw = false;
            try { a.hidden = 2; } catch { threw = true; }
            return [keys, own, has, "name" in a, a.hidden, Object.keys(a).join(), threw, Object.isFrozen(a)].join("|");
        }"#,
        "0,1,name|0,1,length,name|true|false|1|0,1|true|true",
    );
}

#[test]
fn index_accessors() {
    // A getter on an element, the way React installs an omitted-object placeholder.
    // Node runs the getter and setter; `length` grows when the index is past the end.
    agree(
        r#"function run() {
  const out = [];
  const a: any = [10, 20, 30];
  let set = "";
  Object.defineProperty(a, "1", {
    get() { return "omitted"; },
    set(v) { set += String(v); },
    enumerable: true,
    configurable: false,
  });
  out.push(a[1], a["1"]);
  a[1] = 7;
  a["1"] = 8;
  out.push(set, a[1], a.length, a[0], a[2]);
  const desc = Object.getOwnPropertyDescriptor(a, "1");
  out.push(desc.enumerable, desc.configurable, typeof desc.get, typeof desc.set, desc.get());
  let del = "ok";
  try { delete a[1]; } catch (e) { del = e.name; }
  out.push(del, 1 in a, Object.keys(a).join(), Object.getOwnPropertyNames(a).join());
  const seen = [];
  a.forEach((v, i) => { seen.push(i + ":" + v); });
  out.push(seen.join(","));
  a[0] = 4;
  out.push(a[0], a[1]);
  const b: any = [1];
  Object.defineProperty(b, 5, {
    get() { return "far"; },
    set() {},
    enumerable: true,
    configurable: true,
  });
  out.push(b.length, b[5], 1 in b, 4 in b, 5 in b, Object.keys(b).join());
  delete b[5];
  out.push(b.length, 5 in b, String(b[5]));
  const c: any = [1, 2];
  Object.freeze(c);
  let frozen = "ok";
  try { Object.defineProperty(c, "0", { get() { return 9; } }); } catch (e) { frozen = e.name; }
  out.push(frozen, c[0]);
  return out.join("|");
}"#,
        "omitted|omitted|78|omitted|3|10|30|true|false|function|function|omitted|TypeError|true|0,1,2|0,1,2,length|0:10,1:omitted,2:30|4|omitted|6|far|false|false|true|0,5|6|false|undefined|TypeError|1",
    );
}

#[test]
fn array_errors() {
    fails("[1].frobnicate();", "[1].frobnicate is not a function");
    fails("\"abc\".frobnicate();", "\"abc\".frobnicate is not a function");
    fails("for (const x of {}) {}", "{} is not iterable");
    fails("const a = []; a.length = -1;", "Invalid array length");
    fails("const a = []; a[4294967294] = 1; a.push(1);", "Invalid array length");
}

#[test]
fn holes() {
    // Expected values from Node.
    agree(
        r#"function run() {
  const out = [];
  const a = [1, , 3];
  out.push(a.length, 1 in a, a[1], Object.keys(a).join(), JSON_s(a), a.indexOf(undefined), a.includes(undefined));
  const b = new Array(3); out.push(b.length, 0 in b, Object.keys(b).length, b.join("-"));
  const c = Array(2); c[4] = 5; out.push(c.length, Object.keys(c).join(), 3 in c);
  const d = [1, 2, 3]; delete d[1]; out.push(d.length, 1 in d, d[1], d.toString());
  const e = [1, 2]; e.length = 4; out.push(Object.keys(e).join(), e.length);
  let calls = 0; [1, , 3].forEach(() => calls++); out.push(calls);
  const m = [1, , 3].map((x) => x * 2); out.push(m.length, 1 in m, String(m));
  out.push([1, , 3].filter(() => true).length, [, 1, , 2].reduce((s, x) => s + x), [1, , 3].some((x) => x === undefined), [1, , 3].every((x) => x !== undefined));
  out.push([...[1, , 3]].length, 1 in [...[1, , 3]]);
  const it = []; for (const x of [1, , 3]) { it.push(x); } out.push(String(it));
  const fi = []; for (const k in [1, , 3]) { fi.push(k); } out.push(fi.join());
  out.push([3, , 1, undefined, 2].sort().length, 4 in [3, , 1, undefined, 2].sort(), String([3, , 1, undefined, 2].sort()));
  const r = [1, , 3].reverse(); out.push(0 in r, 1 in r, String(r));
  const s = [1, , 3].slice(); out.push(1 in s);
  const cc = [1, , 3].concat([4, , 6]); out.push(cc.length, 1 in cc, 4 in cc);
  out.push([1, , [2, , 3]].flat().length, [1, , 3].flatMap((x) => [x, , x]).length);
  out.push([, 1].findIndex((x) => x === undefined), [, 1].find(() => true), [1, , 3].lastIndexOf(undefined));
  out.push([1, , 3].toSorted().length, 1 in [1, , 3].toReversed(), 1 in [1, , 3].with(0, 9));
  const sh = [1, , 3]; sh.shift(); out.push(0 in sh, String(sh));
  const un = [, 2]; un.unshift(0); out.push(1 in un, un.length);
  const sp = [1, , 3, 4]; sp.splice(0, 1); out.push(0 in sp, sp.length);
  const o = { ...[1, , 3] }; out.push(Object.keys(o).join());
  const f = (a, b, c) => [a, b, c].map(String).join(); out.push(f(...[1, , 3]));
  out.push(Object.getOwnPropertyDescriptor([1, , 3], 1) === undefined, Array.from([1, , 3]).length, 1 in Array.from([1, , 3]));
  const fz = Object.preventExtensions([1, , 3]); try { fz[1] = 2; out.push("no"); } catch (err) { out.push(err.name); }
  const p = [1, , 3].entries(); out.push(String([...p][1]));
  out.push([, "a"].join(), [ , ].length, [1, 2, ,].length);
  return out.join(" | ");
}
function JSON_s(a) { return a.map(String).join(); }"#,
        "3 | false |  | 0,2 | 1,,3 | -1 | true | 3 | false | 0 | -- | 5 | 4 | false | 3 | false |  | 1,,3 | 0,1 | 4 | 2 | 3 | false | 2,,6 | 2 | 3 | false | true | 3 | true | 1,,3 | 0,2 | 5 | false | 1,2,3,, | true | false | 3,,1 | false | 6 | false | false | 3 | 4 | 0 |  | -1 | 3 | true | true | false | ,3 | false | 3 | false | 3 | 0,2 | 1,undefined,3 | true | 3 | true | TypeError | 1, | ,a | 1 | 3",
    );
}

#[test]
fn shift_unshift_and_splice_move_the_rest() {
    agree(
        "function run() {
            const a = [1, 2, 3, 4, 5];
            const out = [a.shift(), a.unshift(8, 9), a.join()];
            out.push(a.splice(1, 2, 'x', 'y', 'z').join(), a.join(), a.splice(-2).join(), a.join());
            a.unshift(); a.splice(1, 0); out.push(a.join(), a.length, 1 in a);
            const long = []; for (let i = 0; i < 5000; i++) long.push({ i });
            let sum = 0; while (long.length) sum += long.shift().i;
            out.push(sum, [].shift());
            return out.join('|');
        }",
        "1|6|8,9,2,3,4,5|9,2|8,x,y,z,3,4,5|4,5|8,x,y,z,3|8,x,y,z,3|5|true|12497500|",
    );
    // Holes, array-likes, subclasses and frozen arrays take the long way.
    agree(
        "function run() {
            const holes = [1, , 3]; holes.shift();
            const like = { length: 2, 0: 'a', 1: 'b' };
            class Sub extends Array {} const sub = new Sub(1, 2, 3); sub.shift(); sub.unshift(7);
            let frozen = ''; try { Object.freeze([1, 2]).shift(); } catch (e) { frozen = e.name; }
            return [0 in holes, holes.length, Array.prototype.unshift.call([], 1), sub.join(), sub instanceof Sub, frozen].join('|');
        }",
        "false|2|1|7,2,3|true|TypeError",
    );
}

#[test]
fn array_from_constructs_subclasses() {
    agree(r#"
function run() {
  const args = [];
  class Sub extends Array {
    constructor(...values) { super(...values); args.push(values.length + ":" + values.join()); }
  }
  const a = Sub.from([3, 5], (v, i) => v + i);
  const b = Sub.from({length: 2, 0: "x", 1: "y"});
  const c = Sub.from("a🍏");
  return [a instanceof Sub, b instanceof Sub, c instanceof Sub, a, b, c.length, args].join("|");
}
"#,
        "true|true|true|3,6|x,y|2|0:,1:2,0:",
    );
}

#[test]
fn array_from_closes_the_iterator_when_mapping_throws() {
    agree(
        r#"function run() {
          class Sub extends Array {}
          const log = [];
          const source = { *[Symbol.iterator]() {
            try { yield 1; yield 2; } finally { log.push("closed"); }
          }};
          try { Sub.from(source, x => { log.push(x); throw Error("stop"); }); }
          catch (e) { log.push(e.message); }
          return log.join();
        }"#,
        "1,closed,stop",
    );
}

#[test]
fn array_prototype_identity() {
    agree(
        r#"
function run() {
  const p = Array.prototype;
  const d = Object.getOwnPropertyDescriptor(p,"length");
  return [Array.isArray(p),Array.isArray(new Proxy(p,{})),Array.isArray(Object.create(p)),
    Object.prototype.toString.call(p),JSON.stringify(p),p.length,d.enumerable,d.configurable,d.writable,
    Object.getPrototypeOf(p) === Object.prototype,Object.getPrototypeOf([]) === p].join("|");
}
        "#,
        "true|true|false|[object Array]|[]|0|false|false|true|true|true",
    );
}

#[test]
fn array_prototype_length() {
    agree(
        r#"
function run() {
  const p = Array.prototype;
  p[2] = 7;
  const out = [p.length, [,,,][2], JSON.stringify(p)];
  p.length = 0;
  out.push(2 in p);
  Object.defineProperty(p, "4", {value: 1, writable: true, configurable: true});
  out.push(p.length);
  Object.defineProperty(p, "length", {value: 0});
  out.push(4 in p);
  try {p.length = -1;} catch(e) {out.push(e.name);}
  return out.join("|");
}
        "#,
        "3|7|[null,null,7]|false|5|false|RangeError",
    );
}
