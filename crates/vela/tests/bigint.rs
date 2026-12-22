//! BigInts: the operators, conversions, comparisons and the 64-bit typed arrays, and
//! BigInts across the host boundary. Expected values come from Node 26. Every case runs
//! with and without type evidence, each with and without a garbage collection at every
//! safe point.

use std::path::Path;
use vela::prelude::*;
use vela::{Options, Rt, Value};

fn run(source: &str, use_type_evidence: bool, gc_stress: bool) -> Result<Value, String> {
    let mut rt = host();
    rt.set_options(Options { use_type_evidence });
    rt.set_gc_stress(gc_stress);
    rt.run_source(Path::new("case.js"), source)
        .map_err(|error| error.to_string())
}

#[track_caller]
fn agree(body: &str, expected: &str) {
    let source = format!(
        "function run() {{\n  const out = [];\n  {body}\n  return out.join(\"\\n\");\n}}\nmodule.exports = run();"
    );
    for gc_stress in [false, true] {
        for typed in [false, true] {
            assert_eq!(
                run(&source, typed, gc_stress),
                Ok(Value::from(expected)),
                "typed {typed}, gc stress {gc_stress}"
            );
        }
    }
}

/// Operators on BigInts, the errors mixing and limits throw, and the updates.
#[test]
fn arithmetic() {
    agree(
        r##"const t = (f) => { try { out.push(String(f())); } catch (e) { out.push(e.constructor.name + ": " + e.message); } };
  t(() => [1n + 2n, 10n - 25n, 6n * 7n, 7n / 2n, -7n / 2n, 7n % -2n, -7n % 2n, 2n ** 100n, (-3n) ** 3n, 0n ** 0n].join());
  t(() => [5n & 3n, 5n | 3n, 5n ^ 3n, ~5n, -5n & 0xffn, -1n | 0n, 5n ^ -1n, 1n << 70n, -1n << 3n, 1n << -1n, 255n >> 4n, -255n >> 4n, -1n >> 100n, 5n >> -2n].join());
  t(() => { const big = 123456789012345678901234567890n; return [big * big, big / 7n, big % 1000n, big - big, -big, big + 1n, (big * big) / big === big].join(); });
  t(() => { let x = 5n; x++; ++x; x--; const old = x--; x += 10n; x -= 1n; x *= 3n; x **= 2n; x /= 4n; x %= 1000n; x <<= 2n; x >>= 1n; x &= 0xffffn; x |= 1n; x ^= 3n; return old + " " + x; });
  t(() => { let x = 2n ** 64n - 1n; x++; const after = x; x--; return after + " " + x; });
  t(() => -(-(2n ** 63n)) + " " + -0n + " " + (0n === -0n));
  t(() => 1n + 1);
  t(() => 1 * 2n);
  t(() => 1n - "1");
  t(() => +1n);
  t(() => 1n / 0n);
  t(() => 1n % 0n);
  t(() => 2n ** -1n);
  t(() => 2n ** 10000000000n);
  t(() => 1n << 2000000000n);
  t(() => 1n >>> 0n);
  t(() => 1n >>> 1);
  t(() => Math.max(1n, 2n));
  t(() => [1n + "", "" + 2n ** 70n, `${-5n}`, 3n + [4], 1n + true + ""].join("|"));
  t(() => { let x = 5n; return [x | 0] ; });"##,
        r##"3,-15,42,3,-3,1,-1,1267650600228229401496703205376,-27,1
1,7,6,-6,251,-1,-6,1180591620717411303424,-8,0,15,-16,-1,20
15241578753238836750495351562536198787501905199875019052100,17636684144620811271604938270,890,0,-123456789012345678901234567890,123456789012345678901234567891,true
6 880
18446744073709551616 18446744073709551615
9223372036854775808 0 true
TypeError: Cannot mix BigInt and other types, use explicit conversions
TypeError: Cannot mix BigInt and other types, use explicit conversions
TypeError: Cannot mix BigInt and other types, use explicit conversions
TypeError: Cannot convert a BigInt value to a number
RangeError: Division by zero
RangeError: Division by zero
RangeError: Exponent must be positive
RangeError: Maximum BigInt size exceeded
RangeError: Maximum BigInt size exceeded
TypeError: BigInts have no unsigned right shift, use >> instead
TypeError: Cannot mix BigInt and other types, use explicit conversions
TypeError: Cannot convert a BigInt value to a number
TypeError: Cannot mix BigInt and other types, use explicit conversions
TypeError: Cannot mix BigInt and other types, use explicit conversions"##,
    );
}

/// Comparisons with BigInts, numbers and strings, and equality wherever JavaScript compares.
#[test]
fn comparisons() {
    agree(
        r##"const t = (f) => { try { out.push(String(f())); } catch (e) { out.push(e.constructor.name + ": " + e.message); } };
  t(() => [1n < 2n, 2n <= 2n, 3n > 2n, 1n >= 2n, 1n < 1.5, 2n > 1.5, -1n < -0.5, 1n <= 1, 1n < Infinity, -1n > -Infinity, 1n < NaN, 1n >= NaN].join());
  t(() => [2n > "1", 1n < "x", "10" > 9n, 1n < "1.5", 1n == "1", 1n == "0x1", 1n == " 1 ", 1n == "1n", 1n == "", 0n == ""].join());
  t(() => [1n == 1, 1n === 1, 0n == false, 1n == true, 2n == true, 1n < true, null < 1n, undefined == 0n, null == 0n, 0n == null].join());
  t(() => [9007199254740993n == 9007199254740992, 9007199254740993n > 9007199254740992, 2n ** 64n == 18446744073709551616, 2n ** 64n < 1e20, 123n == 123.0, 1n == 1.5].join());
  t(() => [Object.is(0n, -0n), Object.is(2n ** 80n, 2n ** 80n), 2n ** 80n === 2n ** 80n, [1n, 2n ** 70n].includes(2n ** 70n), [1n, 2n].indexOf(2n), [1n].includes(1)].join());
  t(() => { const s = new Set([1n, 1n, 2n ** 80n, 2n ** 80n, 1]); const m = new Map([[2n ** 90n, "big"], [5n, "small"]]); return s.size + " " + m.get(2n ** 90n) + " " + m.get(5n) + " " + m.has(5); });
  t(() => [3n, -10n, 2n ** 65n, 0n].sort((a, b) => (a < b ? -1 : a > b ? 1 : 0)).join() + " " + [3n, 10n, 2n].sort().join());
  t(() => { switch (2n ** 70n) { case 2n ** 70n: return "matched"; default: return "no"; } });
  t(() => ({ [1n]: "a", [2n ** 64n]: "b" })[1] + ({ [2n ** 64n]: "b" })["18446744073709551616"]);"##,
        r##"true,true,true,false,true,true,true,true,true,true,false,false
true,false,true,false,true,true,true,false,false,true
true,false,true,true,false,false,true,false,false,false
false,true,true,true,true,false
true,true,true,true,1,false
3 big small false
-10,0,3,36893488147419103232 10,2,3
matched
ab"##,
    );
}

/// `BigInt()`, the conversions out, the methods and `asIntN`/`asUintN`.
#[test]
fn conversions() {
    agree(
        r##"const t = (f) => { try { out.push(String(f())); } catch (e) { out.push(e.constructor.name + ": " + e.message); } };
  t(() => [typeof 1n, typeof (2n ** 64n), typeof BigInt(1)].join());
  t(() => [0n ? "t" : "f", 1n ? "t" : "f", !0n, !!(2n ** 64n), 0n || "x", 0n ?? "x"].join());
  t(() => [BigInt(true), BigInt(false), BigInt("  12  "), BigInt("0x1f"), BigInt("0o17"), BigInt("0b101"), BigInt(""), BigInt("-0"), BigInt(" -12 "), BigInt(2 ** 60), BigInt(1e21), BigInt(-0), BigInt(Number.MAX_SAFE_INTEGER)].join());
  t(() => BigInt(Number.MAX_VALUE) % 1000n);
  t(() => BigInt({ valueOf() { return 7; } }) + BigInt({ toString() { return "8"; } }));
  t(() => BigInt(1.5));
  t(() => BigInt(NaN));
  t(() => BigInt("x"));
  t(() => BigInt("1n"));
  t(() => BigInt("-0x10"));
  t(() => BigInt("1_000"));
  t(() => BigInt("1.0"));
  t(() => BigInt(undefined));
  t(() => BigInt(null));
  t(() => BigInt(Symbol("s")));
  t(() => new BigInt(1));
  t(() => [Number(123n), Number(-5n), Number(2n ** 64n), Number(2n ** 1100n), Number(-(2n ** 1100n)), Number(9007199254740993n), parseInt("12n"), String(2n ** 64n), String(-0n)].join());
  t(() => [(255n).toString(16), (-255n).toString(2), (2n ** 64n).toString(36), (10n).toString(), (1234567n).toLocaleString(), (-1234n).toLocaleString(), (12n).toLocaleString()].join());
  t(() => (1n).toString(1));
  t(() => BigInt.prototype.toString.call(1));
  t(() => BigInt.prototype.valueOf.call("1"));
  t(() => [BigInt.asIntN(8, 255n), BigInt.asUintN(8, -1n), BigInt.asIntN(64, 2n ** 63n), BigInt.asUintN(64, -1n), BigInt.asIntN(0, 5n), BigInt.asUintN(1, 3n), BigInt.asIntN(3, -5n), BigInt.asIntN(200, -5n)].join());
  t(() => BigInt.asUintN(-1, 1n));
  t(() => BigInt.asIntN(8, 1));
  t(() => BigInt.asIntN(2 ** 53 - 1, -5n) + " " + BigInt.asUintN(2 ** 53 - 1, 5n));
  t(() => BigInt.asUintN(2 ** 53 - 1, -1n));
  t(() => [(1n).constructor === BigInt, Object.prototype.toString.call(1n), (5n).valueOf() === 5n, BigInt.name, BigInt.length].join());
  t(() => isNaN(1n));
  t(() => Math.abs(-1n));"##,
        r##"bigint,bigint,bigint
f,t,true,true,x,0
1,0,12,31,15,5,0,0,-12,1152921504606846976,1000000000000000000000,0,9007199254740991
368
15
RangeError: The number 1.5 cannot be converted to a BigInt because it is not an integer
RangeError: The number NaN cannot be converted to a BigInt because it is not an integer
SyntaxError: Cannot convert x to a BigInt
SyntaxError: Cannot convert 1n to a BigInt
SyntaxError: Cannot convert -0x10 to a BigInt
SyntaxError: Cannot convert 1_000 to a BigInt
SyntaxError: Cannot convert 1.0 to a BigInt
TypeError: Cannot convert undefined to a BigInt
TypeError: Cannot convert null to a BigInt
TypeError: Cannot convert Symbol(s) to a BigInt
TypeError: BigInt is not a constructor
123,-5,18446744073709552000,Infinity,-Infinity,9007199254740992,12,18446744073709551616,0
ff,-11111111,3w5e11264sgsg,10,1,234,567,-1,234,12
RangeError: toString() radix argument must be between 2 and 36
TypeError: BigInt.prototype.toString requires that 'this' be a BigInt
TypeError: BigInt.prototype.valueOf requires that 'this' be a BigInt
-1,255,-9223372036854775808,18446744073709551615,0,1,3,-5
RangeError: Invalid value: not (convertible to) a safe integer
TypeError: Cannot convert 1 to a BigInt
-5 5
RangeError: Maximum BigInt size exceeded
true,[object BigInt],true,BigInt,1
TypeError: Cannot convert a BigInt value to a number
TypeError: Cannot convert a BigInt value to a number"##,
    );
}

/// `BigInt64Array`, `BigUint64Array` and the `DataView` BigInt methods.
#[test]
fn typed() {
    agree(
        r##"const t = (f) => { try { out.push(String(f())); } catch (e) { out.push(e.constructor.name + ": " + e.message); } };
  t(() => { const a = new BigInt64Array(3); a[0] = 2n ** 63n; a[1] = -1n; a[2] = 2n ** 64n + 5n; return a.join() + " " + a.length + " " + a.byteLength; });
  t(() => { const a = new BigUint64Array([-1n, 2n ** 64n, 2n ** 46n, 2n ** 46n - 1n]); return a.join() + " " + typeof a[0]; });
  t(() => { const a = new BigInt64Array(1); a[0] = 1; });
  t(() => { const a = new BigInt64Array(1); a[0] = "12"; a[0] += 1n; return a[0]; });
  t(() => { const a = new BigInt64Array(1); a[0] = "x"; });
  t(() => { const a = new BigInt64Array(1); a[0] = { valueOf() { return 9n; } }; return a[0]; });
  t(() => { const a = new BigInt64Array(1); a[0] = true; return a[0]; });
  t(() => new BigInt64Array([1, 2]));
  t(() => new Int8Array([1n]));
  t(() => { const a = new Float64Array(1); a[0] = 1n; });
  t(() => new BigInt64Array(new Int8Array(2)));
  t(() => new Float64Array(new BigInt64Array(2)));
  t(() => new BigUint64Array(new BigInt64Array([-1n, -2n])).join());
  t(() => [BigInt64Array.BYTES_PER_ELEMENT, BigUint64Array.name, new BigUint64Array(2).fill(3n).join(), Object.prototype.toString.call(new BigInt64Array(0))].join(" "));
  t(() => new BigInt64Array(2).fill(3));
  t(() => BigInt64Array.from([1n, 2n], (x) => x * 2n).join() + " " + BigInt64Array.of(-1n, 5n).join());
  t(() => new BigInt64Array([3n, -1n, 2n ** 62n, 0n]).sort().join() + " " + new BigUint64Array([3n, -1n, 0n]).sort().join());
  t(() => new BigInt64Array([3n, 1n]).sort((a, b) => Number(b - a)).join());
  t(() => { const a = new BigInt64Array([3n, 2n ** 60n]); return [a.indexOf(3), a.indexOf(3n), a.includes(2n ** 60n), a.map((x) => x + 1n).join(), a.reduce((s, x) => s + x, 0n), a.with(0, 7n).join(), [...a].join()].join(" "); });
  t(() => new BigInt64Array([1n]).with(0, 1));
  t(() => { const a = new BigInt64Array(2); a.set([5n, 6n]); const b = new BigInt64Array(4); b.set(a, 1); return b.join() + " " + b.subarray(1, 3).join() + " " + b.slice(-2).join(); });
  t(() => { const a = new BigInt64Array(2); a.set([1, 2]); });
  t(() => { const v = new DataView(new ArrayBuffer(16)); v.setBigInt64(0, -2n); v.setBigUint64(8, 2n ** 64n - 1n, true); return [v.getBigUint64(0), v.getBigInt64(0, true), v.getBigInt64(0), v.getBigUint64(8, true), v.getBigInt64(8), v.getUint8(7), v.getUint8(8)].join(" "); });
  t(() => { const v = new DataView(new ArrayBuffer(8)); v.setBigUint64(0, 1); });
  t(() => { const v = new DataView(new ArrayBuffer(8)); v.setBigInt64(4, 1n); });
  t(() => { const v = new DataView(new ArrayBuffer(8)); v.setFloat64(0, 1n); });
  t(() => { const b = new ArrayBuffer(8); new DataView(b).setBigInt64(0, 0x0102030405060708n, true); return new Uint8Array(b).join() + " " + new BigInt64Array(b)[0]; });"##,
        r##"-9223372036854775808,-1,5 3 24
18446744073709551615,0,70368744177664,70368744177663 bigint
TypeError: Cannot convert 1 to a BigInt
13
SyntaxError: Cannot convert x to a BigInt
9
1
TypeError: Cannot convert 1 to a BigInt
TypeError: Cannot convert a BigInt value to a number
TypeError: Cannot convert a BigInt value to a number
TypeError: Cannot mix BigInt and other types, use explicit conversions
TypeError: Cannot mix BigInt and other types, use explicit conversions
18446744073709551615,18446744073709551614
8 BigUint64Array 3,3 [object BigInt64Array]
TypeError: Cannot convert 3 to a BigInt
2,4 -1,5
-1,0,3,4611686018427387904 0,3,18446744073709551615
3,1
-1 0 true 4,1152921504606846977 1152921504606846979 7,1152921504606846976 3,1152921504606846976
TypeError: Cannot convert 1 to a BigInt
0,5,6,0 5,6 6,0
TypeError: Cannot convert 1 to a BigInt
18446744073709551614 -72057594037927937 -2 18446744073709551615 -1 254 255
TypeError: Cannot convert 1 to a BigInt
RangeError: Offset is outside the bounds of the DataView
TypeError: Cannot convert a BigInt value to a number
8,7,6,5,4,3,2,1 72623859790382856"##,
    );
}

/// Large BigInts made and dropped in loops: interned entries the collector frees.
#[test]
fn collected() {
    agree(
        r##"const t = (f) => { try { out.push(String(f())); } catch (e) { out.push(e.constructor.name + ": " + e.message); } };
  t(() => { let f = 1n; for (let i = 1n; i <= 40n; i++) { f *= i; } let back = f; for (let i = 40n; i > 1n; i--) { back /= i; } return f + " " + back; });
  t(() => { const keep = new Map(); for (let i = 0; i < 200; i++) { const k = 2n ** 70n + BigInt(i % 10); keep.set(k, (keep.get(k) ?? 0) + 1); } let total = 0; for (const v of keep.values()) total += v; return keep.size + " " + total + " " + keep.get(2n ** 70n + 3n); });
  t(() => { let s = 0n; for (let i = 0; i < 300; i++) { s += 2n ** 80n + BigInt(i); s -= 2n ** 80n; } return s; });"##,
        r##"815915283247897734345611269596115894272000000000 1
10 200 20
44850"##,
    );
}

/// `n!`, which outgrows every Rust integer.
#[vela::function]
fn factorial(n: u32) -> BigInt {
    (1..=n).fold(BigInt::from(1), |product, i| product * i)
}

/// How many decimal digits `n` has.
#[vela::function]
fn digits(n: BigInt) -> usize {
    n.magnitude().to_string().len()
}

/// The sum of a `BigInt64Array`, borrowed.
#[vela::function]
fn total(words: &[i64]) -> BigInt {
    words.iter().map(|&word| BigInt::from(word)).sum()
}

/// Adds 1 to each element of a `BigUint64Array`, wrapping, in place.
#[vela::function]
fn bump(words: &mut [u64]) {
    for word in words {
        *word = word.wrapping_add(1);
    }
}

fn host() -> Rt {
    let mut rt = Rt::new();
    rt.module("big")
        .functions(vela::functions![factorial, digits, total, bump])
        .unwrap();
    rt
}

#[test]
fn host_functions_take_and_return_bigints() {
    let source = r##"
        import { factorial, digits, total, bump } from "big";
        const words = new BigUint64Array([2n ** 64n - 1n, 1n]);
        bump(words);
        const out = [String(factorial(25)), typeof factorial(3), digits(2n ** 100n), digits(-12n), String(total(new BigInt64Array([1n, -2n, 2n ** 62n]))), words.join()];
        try { digits(5 as any); } catch (e) { out.push((e as Error).message); }
        try { total(new Float64Array(1) as any); } catch (e) { out.push((e as Error).message); }
        out.join(" | ");
    "##;
    assert_eq!(
        host()
            .run_source(Path::new("main.ts"), source)
            .map_err(|error| error.to_string()),
        Ok(Value::from(
            "15511210043330985984000000 | bigint | 31 | 2 | 4611686018427387903 | 0,2 | \
             The \"n\" argument must be of type bigint. Received type number (5) | \
             The \"words\" argument must be an instance of BigInt64Array. Received an instance of Float64Array"
        ))
    );
}

#[test]
fn bigints_cross_as_values() {
    let rt = Rt::new();
    let value = rt
        .run_source(Path::new("main.js"), "module.exports = [2n ** 70n, -5n, 0n];")
        .unwrap();
    let expected = ["1180591620717411303424", "-5", "0"].map(|n| Value::BigInt(n.parse().unwrap()));
    assert_eq!(value, Value::Array(expected.to_vec()));
}

#[test]
fn declarations_say_bigint() {
    let declaration = host().declaration("big").unwrap();
    for wanted in [
        "(n: number): bigint;",
        "(n: bigint): number;",
        "(words: BigInt64Array): bigint;",
        "(words: BigUint64Array): void;",
    ] {
        assert!(declaration.contains(wanted), "{wanted} in\n{declaration}");
    }
}
