//! The standard library: array, string and number methods, `Math`, `Object`, and the
//! conversion functions, from the prelude and its natives. Expected values come from Node (in strict mode). Every case runs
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
fn array_iteration() {
    agree(
        "function run() { const a = [5, 1, 4, 2, 3]; const out = []; a.forEach((x, i) => out.push(x * i)); return [out.join(), a.map((x) => x + 1).join(), a.filter((x) => x % 2 === 1).join(), a.reduce((s, x) => s + x), a.reduce((s, x) => s + \"\" + x, \"\"), a.reduceRight((s, x) => s + \"\" + x, \"\"), a.find((x) => x > 3), a.findIndex((x) => x > 3), a.findLast((x) => x < 3), a.findLastIndex((x) => x > 100), a.some((x) => x > 4), a.every((x) => x > 0), a.indexOf(4), a.lastIndexOf(9)].join(\" | \"); }",
        "0,1,8,6,12 | 6,2,5,3,4 | 5,1,3 | 15 | 51423 | 32415 | 5 | 0 | 2 | -1 | true | true | 2 | -1",
    );
}

#[test]
fn array_reshaping() {
    agree(
        "function run() { const a = [1, 2, 3, 4, 5]; const b = a.slice(); b.reverse(); const c = [1, 2, 3, 4, 5]; const removed = c.splice(1, 2, \"x\", \"y\", \"z\"); const d = [3, 4]; const n = d.unshift(1, 2); const first = d.shift(); return [b.join(), c.join(), removed.join(), n, first, d.join(), a.concat([6, 7], 8).join(), [1, [2, [3, [4]]]].flat().length, [1, [2, [3, [4]]]].flat(Infinity).join(), [1, 2].flatMap((x) => [x, x * 10]).join(), a.at(-1), a.with(0, 9).join(), a.toReversed().join(), new Array(3).length, Array.of(7, 8).join(), Array.from(\"abc\").join(\"-\"), Array.from([1, 2], (x) => x * 3).join(), [0, 0, 0, 0].fill(7, 1, 3).join(), [...a.keys()].join(), [...a.entries()].length, Array.isArray(a), Array.isArray(\"a\")].join(\" | \"); }",
        "5,4,3,2,1 | 1,x,y,z,4,5 | 2,3 | 4 | 1 | 2,3,4 | 1,2,3,4,5,6,7,8 | 3 | 1,2,3,4 | 1,10,2,20 | 5 | 9,2,3,4,5 | 5,4,3,2,1 | 3 | 7,8 | a-b-c | 3,6 | 0,7,7,0 | 0,1,2,3,4 | 5 | true | false",
    );
}

#[test]
fn array_sort() {
    agree(
        "function run() { const words = [\"pear\", \"Apple\", \"fig\", \"banana\"]; const nums = [10, 9, 1, 100, 25]; const people = [{ n: \"a\", age: 30 }, { n: \"b\", age: 25 }, { n: \"c\", age: 30 }, { n: \"d\", age: 25 }]; return [words.slice().sort().join(), nums.slice().sort().join(), nums.slice().sort((x, y) => x - y).join(), people.slice().sort((p, q) => p.age - q.age).map((p) => p.n).join(\"\"), nums.toSorted((x, y) => y - x).join(), nums.join(), [3, undefined, 1].sort().length, String([2, 1].sort())].join(\" | \"); }",
        "Apple,banana,fig,pear | 1,10,100,25,9 | 1,9,10,25,100 | bdac | 100,25,10,9,1 | 10,9,1,100,25 | 3 | 1,2",
    );
}

#[test]
fn strings() {
    agree(
        "function run() { const s = \"  Hello, World  \"; const t = s.trim(); return [t, s.trimStart().length, s.trimEnd().length, t.toUpperCase(), t.toLowerCase(), t.split(\", \").join(\"/\"), \"a-b-c\".split(\"-\", 2).join(), \"abc\".split(\"\").join(\".\"), t.startsWith(\"Hell\"), t.endsWith(\"ld\"), t.startsWith(\"World\", 7), \"ab\".repeat(3), \"5\".padStart(3, \"0\"), \"5\".padEnd(4, \"xy\"), \"x\".padStart(1), t.charAt(1), t.charCodeAt(0), t.at(-1), String.fromCharCode(72, 105), \"a.b.c\".replace(\".\", \"!\"), \"a.b.c\".replaceAll(\".\", \"!\"), \"aaa\".replace(\"a\", (m) => m.toUpperCase()), \"hello\".lastIndexOf(\"l\"), \"hello\".substring(4, 1), \"hello\".substr(1, 3), \"abc\".concat(1, 2), \"b\".localeCompare(\"a\"), \"😀\".codePointAt(0)].join(\" | \"); }",
        "Hello, World | 14 | 14 | HELLO, WORLD | hello, world | Hello/World | a,b | a.b.c | true | true | true | ababab | 005 | 5xyx | x | e | 72 | d | Hi | a!b.c | a!b!c | Aaa | 3 | ell | ell | abc12 | 1 | 128512",
    );
}

#[test]
fn numbers_and_math() {
    agree(
        "function run() { return [Math.floor(-2.5), Math.ceil(2.1), Math.round(2.5), Math.round(-2.5), Math.round(1.4), Math.trunc(-3.7), Math.abs(-4), Math.sign(-3), Math.max(), Math.min(4, 2, 8), Math.max(1, NaN), Math.pow(2, 10), Math.sqrt(16), Math.cbrt(27), Math.hypot(3, 4), Math.PI.toFixed(5), (1.005).toFixed(2), (2.5).toFixed(0), (-1.5).toFixed(0), (1234.5678).toFixed(1), (255).toString(16), (255).toString(2), (0.5).toString(2), Number(\"12.5\"), Number(\"\"), Number(\"x\"), Number(true), parseInt(\"42px\"), parseInt(\"0x1A\"), parseInt(\"z\", 36), parseInt(\"abc\"), parseFloat(\"3.14abc\"), parseFloat(\".5\"), parseFloat(\"-Infinity\"), isNaN(\"x\"), isFinite(\"12\"), Number.isInteger(5), Number.isInteger(5.5), Number.isSafeInteger(2 ** 53), Number.MAX_SAFE_INTEGER, String(null), String(12.50), Boolean(\"\"), Boolean(\"0\"), Math.clz32(1), Math.imul(3, 4), Math.atan2(1, 1).toFixed(4)].join(\" | \"); }",
        "-3 | 3 | 3 | -2 | 1 | -3 | 4 | -1 | -Infinity | 2 | NaN | 1024 | 4 | 3 | 5 | 3.14159 | 1.00 | 3 | -2 | 1234.6 | ff | 11111111 | 0.1 | 12.5 | 0 | NaN | 1 | 42 | 26 | 35 | NaN | 3.14 | 0.5 | -Infinity | true | true | true | false | false | 9007199254740991 | null | 12.5 | false | true | 31 | 12 | 0.7854",
    );
}

#[test]
fn objects() {
    agree(
        "function run() { const o = { a: 1, b: \"two\", c: [3] }; const copy = Object.assign({}, o, { d: 4 }); const e = Object.entries(o).map((kv) => kv[0] + \"=\" + kv[1]).join(\"&\"); const back = Object.fromEntries([[\"x\", 1], [\"y\", 2]]); return [Object.keys(o).join(), Object.values(copy).length, e, back.x + back.y, Object.keys([7, 8]).join(), Object.keys(\"hi\").join(), Object.freeze(o) === o].join(\" | \"); }",
        "a,b,c | 4 | a=1&b=two&c=3 | 3 | 0,1 | 0,1 | true",
    );
}

#[test]
fn callbacks_see_closures_and_errors() {
    agree(
        "function run() { let total = 0; [1, 2, 3].forEach((x) => { total += x; }); let caught = \"\"; try { [1, 2].map((x) => { if (x === 2) { throw new RangeError(\"two\"); } return x; }); } catch (e) { caught = e.name + \":\" + e.message; } let reduced = \"\"; try { [].reduce((a, b) => a + b); } catch (e) { reduced = e.name; } return total + \",\" + caught + \",\" + reduced; }",
        "6,RangeError:two,TypeError",
    );
}

#[test]
fn library_errors_are_javascript_errors() {
    fails("\"x\".repeat(-1);", "RangeError: Invalid count value: -1");
    fails(
        "[].reduce((a, b) => a + b);",
        "TypeError: Reduce of empty array with no initial value",
    );
    fails("(1).toFixed(101);", "toFixed() digits argument must be between 0 and 100");
    agree(
        "function run() { try { (1).toString(1); } catch (e) { return e.name; } }",
        "RangeError",
    );
    agree(
        "function run() { try { Object.keys(null); } catch (e) { return e.name + \": \" + e.message; } }",
        "TypeError: Cannot convert undefined or null to object",
    );
}

#[test]
fn objects_convert_through_value_of_and_to_string() {
    agree(
        "class Money { constructor(c) { this.c = c; } valueOf() { return this.c / 100; } toString() { return \"$\" + (this.c / 100).toFixed(2); } }\nclass Tag { toString() { return \"<tag>\"; } }\nfunction run() { const m = new Money(250); const e = new RangeError(\"bad\"); return [\"\" + e, e + \"!\", `${new Tag()}`, \"x\" + new Tag(), m + 1, String(m), Number(m), \"\" + {}, String(e), [1, new Tag()].join(), [new Tag()].join(\"+\")].join(\" | \"); }",
        "RangeError: bad | RangeError: bad! | <tag> | x<tag> | 3.5 | $2.50 | 2.5 | [object Object] | RangeError: bad | 1,<tag> | <tag>",
    );
    fails(
        "class Bad { toString() { return {}; } valueOf() { return []; } } \"\" + new Bad();",
        "TypeError: Cannot convert object to primitive value",
    );
}

#[test]
fn conversions_without_arguments() {
    agree(
        "function run() { return [String(), String(undefined), String(null), Number(), Number(undefined), Boolean(), Boolean(undefined)].join(); }",
        ",undefined,null,0,NaN,false,false",
    );
}

#[test]
fn every_operator_converts_objects() {
    agree(
        "class N { constructor(v, log) { this.v = v; this.log = log; } valueOf() { this.log.push(\"v\" + this.v); return this.v; } } class S { toString() { return \"7\"; } } class Bad { valueOf() { return {}; } toString() { return {}; } } function run() { const log = []; const a = new N(3, log), b = new N(5, log); const out = [a - b, a * b, b / a, b % a, a ** 2, -a, ~a, a & b, a | b, a ^ b, a << 1, b >> 1, b >>> 1, a < b, a <= b, b < a, a == 3, a == \"3\", 3 == a, a == null, a == a, a === 3, +a, new S() * 2, new S() < 10, new S() == 7, {} - 1, String({} < {})]; let n = 0; for (let i = 0; i < new N(4, log); i++) { n++; } out.push(n); let k = 0; while (k < b) { k++; } out.push(k); try { new Bad() - 1; } catch (e) { out.push(e.name); } return out.join(\",\") + \" | \" + log.join(\"\"); }",
        "-2,15,1.6666666666666667,2,9,-3,-4,1,7,6,6,2,2,true,true,false,true,true,true,false,true,false,3,14,true,true,NaN,false,4,5,TypeError | v3v5v3v5v5v3v5v3v3v3v3v3v5v3v5v3v5v3v5v5v3v5v3v5v5v3v3v3v3v3v4v4v4v4v4v5v5v5v5v5v5",
    );
}

#[test]
fn classes_called_without_new() {
    agree(
        "class P { constructor(x) { this.x = x; } } function run() { const out = []; try { P(1); } catch (e) { out.push(e.name); } const e1 = Error(\"a\"); const e2 = TypeError(\"b\"); out.push(e1 instanceof Error, e1.message, e2 instanceof TypeError, e2 instanceof Error, e2.name, String(12), Number(\"3\") + 1, Boolean(\"\"), Array(3).length, Array(1, 2).join()); try { throw RangeError(\"r\"); } catch (e) { out.push(e.name + \":\" + e.message); } return out.join(\",\"); }",
        "TypeError,true,a,true,true,TypeError,12,4,false,3,1,2,RangeError:r",
    );
}

#[test]
fn math_random_is_in_range_and_varies() {
    agree(
        "function run() { const xs = []; for (let i = 0; i < 100; i++) { xs.push(Math.random()); } return xs.every((x) => x >= 0 && x < 1) && distinct(xs) > 90; } function distinct(xs) { const seen = {}; let n = 0; for (const x of xs) { if (!(x in seen)) { seen[x] = 1; n++; } } return n; }",
        "true",
    );
}

#[test]
fn callbacks_take_this_arg_and_must_be_functions() {
    agree(
        "class Acc { constructor() { this.total = 0; } add(x) { this.total += x; } } function run() { const acc = new Acc(); [1, 2, 3].forEach(function (x) { this.add(x); }, acc); const scale = { k: 10 }; const out = [acc.total, [1, 2].map(function (x) { return x * this.k; }, scale).join(), [1, 2, 3].filter(function (x) { return x > this.min; }, { min: 1 }).join(), [5].some(function (x) { return this === undefined; }), Array.from([1, 2], function (x) { return x + this.d; }, { d: 1 }).join()]; for (const bad of [() => [].map(5), () => [].forEach(undefined), () => [].reduce(null, 0), () => [2, 1].sort(3), () => [].filter({})]) { try { bad(); out.push(\"no\"); } catch (e) { out.push(e.name); } } return out.join(\" | \"); }",
        "6 | 10,20 | 2,3 | true | 2,3 | TypeError | TypeError | TypeError | TypeError | TypeError",
    );
}

#[test]
fn symbol_to_primitive() {
    // Its hint: "default" for `+` and `==`, "number" for arithmetic, "string" for
    // `String` and `join`; V8's errors for one that is not a function or returns an object.
    agree(
        "function run() { const o = { [Symbol.toPrimitive](hint) { return hint; } }; const n = { [Symbol.toPrimitive]() { return 42; } }; const out = [o + \"\", String(o), o == \"default\", n * 2, n + 1, [o].join() === \"string\" ? \"join-string\" : \"join-other\"]; try { ({ [Symbol.toPrimitive]: 1 }) + 1; } catch (e) { out.push(e.message); } try { ({ [Symbol.toPrimitive]() { return {}; } }) + 1; } catch (e) { out.push(e.message); } return out.join(\" | \"); }",
        "default | string | true | 84 | 43 | join-string | number 1 is not a function | Cannot convert object to primitive value",
    );
}

#[test]
fn string_search_and_slices_at_the_edges() {
    agree(
        "function run() { const s = 'ab'.repeat(200) + 'abc'; const long = 'x'.repeat(150); return [s.indexOf('abc'), s.indexOf(''), s.indexOf('', 999), s.indexOf('abc', 401), s.indexOf('a', -5), s.includes('cab'), 'ab'.indexOf('abc'), 'null1'.indexOf(null), s.charCodeAt(402), s.charCodeAt(403), s.slice(300, 100) === '', s.slice(0) === s, ('  ' + long + '\\t').trim() === long, (long + ',' + long + ',').split(',').map((p) => p.length).join('/'), 'a--b'.split('-').join('/'), 'abc'.split('').join('/'), 'abc'.split('', 2).join('/'), 'abc'.split().length, ''.split(',').length, 'aaa'.split('aa').join('/')].join(' | '); }",
        "400 | 0 | 403 | -1 | 0 | false | -1 | 0 | 99 | NaN | true | true | true | 150/150/0 | a//b | a/b/c | a/b | 1 | 1 | /a",
    );
}
