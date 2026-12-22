//! `ArrayBuffer`, the typed arrays and `DataView`: element conversions, views sharing a
//! buffer, the methods, integer-indexed properties and the errors. Expected values come
//! from Node 26. Every case runs with and without type evidence, each with and without a
//! garbage collection at every safe point.

use std::path::Path;
use vela::{Options, Rt, Value};

fn run(source: &str, use_type_evidence: bool, gc_stress: bool) -> Result<Value, String> {
    let mut rt = Rt::new();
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

#[test]
fn conversions() {
    agree(
        r#"const kinds = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float16Array, Float32Array, Float64Array];
  const vals = [0, -0, 1, -1, 1.5, 2.5, -2.5, 127, 128, 255, 256, 300, -129, 32767, 32768, 65535, 65536, 2147483647, 2147483648, 4294967295, 4294967296, -4294967297, 1e10, 0.1, 1 / 3, 65504, 65520, 1e-8, 6e-8, NaN, Infinity, -Infinity, "12", "0x10", true, null, undefined, { valueOf() { return 7; } }, [3], "abc"];
  for (const K of kinds) {
    const a = new K(vals.length);
    for (let i = 0; i < vals.length; i++) { a[i] = vals[i]; }
    out.push(K.name + " " + Array.from(a).map((x) => (Object.is(x, -0) ? "-0" : String(x))).join(" "));
  }
  out.push(new Uint8ClampedArray([1.5, 2.5, -1, 999, 254.5, 0.5000001]).join());"#,
        r#"Int8Array 0 0 1 -1 1 2 -2 127 -128 -1 0 44 127 -1 0 -1 0 -1 0 -1 0 -1 0 0 0 -32 -16 0 0 0 0 0 12 16 1 0 0 7 3 0
Uint8Array 0 0 1 255 1 2 254 127 128 255 0 44 127 255 0 255 0 255 0 255 0 255 0 0 0 224 240 0 0 0 0 0 12 16 1 0 0 7 3 0
Uint8ClampedArray 0 0 1 0 2 2 0 127 128 255 255 255 0 255 255 255 255 255 255 255 255 0 255 0 0 255 255 0 0 0 255 0 12 16 1 0 0 7 3 0
Int16Array 0 0 1 -1 1 2 -2 127 128 255 256 300 -129 32767 -32768 -1 0 -1 0 -1 0 -1 -7168 0 0 -32 -16 0 0 0 0 0 12 16 1 0 0 7 3 0
Uint16Array 0 0 1 65535 1 2 65534 127 128 255 256 300 65407 32767 32768 65535 0 65535 0 65535 0 65535 58368 0 0 65504 65520 0 0 0 0 0 12 16 1 0 0 7 3 0
Int32Array 0 0 1 -1 1 2 -2 127 128 255 256 300 -129 32767 32768 65535 65536 2147483647 -2147483648 -1 0 -1 1410065408 0 0 65504 65520 0 0 0 0 0 12 16 1 0 0 7 3 0
Uint32Array 0 0 1 4294967295 1 2 4294967294 127 128 255 256 300 4294967167 32767 32768 65535 65536 2147483647 2147483648 4294967295 0 4294967295 1410065408 0 0 65504 65520 0 0 0 0 0 12 16 1 0 0 7 3 0
Float16Array 0 -0 1 -1 1.5 2.5 -2.5 127 128 255 256 300 -129 32768 32768 Infinity Infinity Infinity Infinity Infinity Infinity -Infinity Infinity 0.0999755859375 0.333251953125 65504 Infinity 0 5.960464477539063e-8 NaN Infinity -Infinity 12 16 1 0 NaN 7 3 NaN
Float32Array 0 -0 1 -1 1.5 2.5 -2.5 127 128 255 256 300 -129 32767 32768 65535 65536 2147483648 2147483648 4294967296 4294967296 -4294967296 10000000000 0.10000000149011612 0.3333333432674408 65504 65520 9.99999993922529e-9 5.99999978589949e-8 NaN Infinity -Infinity 12 16 1 0 NaN 7 3 NaN
Float64Array 0 -0 1 -1 1.5 2.5 -2.5 127 128 255 256 300 -129 32767 32768 65535 65536 2147483647 2147483648 4294967295 4294967296 -4294967297 10000000000 0.1 0.3333333333333333 65504 65520 1e-8 6e-8 NaN Infinity -Infinity 12 16 1 0 NaN 7 3 NaN
2,2,0,255,254,1"#,
    );
}

#[test]
fn views() {
    agree(
        r#"const b = new ArrayBuffer(16); const f = new Float64Array(b); f[0] = Math.PI; f[1] = -1;
  out.push(new Uint8Array(b).join(), new Int16Array(b, 2, 3).join(), new Uint32Array(b, 8).join());
  const sub = new Uint8Array([1, 2, 3, 4]); const tail = sub.subarray(1); tail[0] = 50; sub.set(sub.subarray(0, 2), 2);
  out.push(sub.join(), tail.join(), tail.byteOffset, tail.buffer === sub.buffer);
  const shared = new ArrayBuffer(8); const bytes = new Uint8Array(shared); bytes.set([1, 2, 3, 4, 5, 6, 7, 8]); new Uint16Array(shared).set(bytes.subarray(0, 4));
  out.push(bytes.join());
  const ab = new ArrayBuffer(5); new Uint8Array(ab).set([1, 2, 3, 4, 5]);
  out.push(new Uint8Array(ab.slice(1, 3)).join(), ab.slice(-2).byteLength, ab.byteLength, ab.maxByteLength, ab.resizable, ab.detached);
  out.push(ArrayBuffer.isView(new Uint8Array(1)), ArrayBuffer.isView(new DataView(ab)), ArrayBuffer.isView(ab), ArrayBuffer.isView([]));"#,
        r#"24,45,68,84,251,33,9,64,0,0,0,0,0,0,240,191
21572,8699,16393
0,3220176896
1,50,1,50
50,1,50
1
true
1,0,2,0,3,0,4,0
2,3
2
5
5
false
false
true
true
false
false"#,
    );
}

#[test]
fn resizing() {
    agree(
        r#"const kind = (f) => { try { return String(f()); } catch (e) { return e.constructor.name; } };
  const b = new ArrayBuffer(8, { maxByteLength: 16 });
  const all = new Uint8Array(b); const fixed = new Uint8Array(b, 4, 4); const wide = new Uint32Array(b, 4); const d = new DataView(b, 6); const df = new DataView(b, 4, 4);
  all.set([1, 2, 3, 4, 5, 6, 7, 8]);
  const show = () => out.push([b.byteLength, all.join(), fixed.length, fixed.byteOffset, kind(() => fixed.join()), wide.length, wide.byteOffset, kind(() => d.byteLength), kind(() => d.byteOffset), kind(() => df.byteLength), kind(() => df.getInt8(0)), kind(() => df.setInt8(0, 5))].join(" "));
  show();
  for (const n of [5, 3, 8, 13, 16, 0]) { b.resize(n); show(); }
  out.push(b.maxByteLength, b.resizable, all[0], kind(() => b.resize(17)), kind(() => b.resize(-1)), kind(() => new ArrayBuffer(4).resize(2)), kind(() => ArrayBuffer.prototype.resize.call({}, 1)), ArrayBuffer.prototype.resize.length);
  const s = new SharedArrayBuffer(2, { maxByteLength: 6 }); const sv = new Uint8Array(s); sv[1] = 9; s.grow(5);
  out.push(sv.join(), s.byteLength, s.growable, kind(() => s.grow(4)), kind(() => s.grow(7)), kind(() => new SharedArrayBuffer(1).grow(1)));"#,
        r#"8 1,2,3,4,5,6,7,8 4 4 5,6,7,8 1 4 2 6 4 5 undefined
5 1,2,3,4,5 0 0 TypeError 0 4 TypeError TypeError TypeError TypeError TypeError
3 1,2,3 0 0 TypeError 0 0 TypeError TypeError TypeError TypeError TypeError
8 1,2,3,0,0,0,0,0 4 4 0,0,0,0 1 4 2 6 4 0 undefined
13 1,2,3,0,5,0,0,0,0,0,0,0,0 4 4 5,0,0,0 2 4 7 6 4 5 undefined
16 1,2,3,0,5,0,0,0,0,0,0,0,0,0,0,0 4 4 5,0,0,0 3 4 10 6 4 5 undefined
0  0 0 TypeError 0 0 TypeError TypeError TypeError TypeError TypeError
16
true

RangeError
RangeError
TypeError
TypeError
1
0,9,0,0,0
5
true
RangeError
RangeError
TypeError"#,
    );
}

#[test]
fn data_view() {
    agree(
        r#"const d = new DataView(new ArrayBuffer(16), 2);
  d.setInt16(0, -2); d.setUint32(2, 0xdeadbeef, true); d.setFloat32(6, 1.1); d.setFloat64(6, 2.5, true); d.setFloat16(12, 1 / 3);
  out.push(d.getInt16(0), d.getUint16(0, true), d.getUint32(2, true), d.getUint32(2), d.getInt8(2), d.getUint8(5), d.getFloat64(6, true), d.getFloat16(12), d.getFloat32(6), d.byteLength, d.byteOffset);
  out.push(new Uint8Array(d.buffer).join());
  const small = new DataView(new ArrayBuffer(4), 1, 2); small.setUint16(0, 258);
  out.push(small.getUint8(1), small.byteLength, String(small), DataView.prototype.setInt8.length, DataView.prototype.getInt16.length, DataView.length);"#,
        r#"-2
65279
3735928559
4022250974
-17
222
2.939664974108368e+102
0.333251953125
0
14
2
0,0,255,254,239,190,173,222,0,0,0,0,0,0,53,85
2
2
[object DataView]
2
1
1"#,
    );
}

#[test]
fn methods() {
    agree(
        r#"const a = new Int16Array([5, -3, 10, 0, -0, 7]);
  out.push(a.length, a.byteLength, a.at(-1), a.indexOf(10), a.includes(-3), a.lastIndexOf(7), a.slice(1, -1).join(), a.subarray(2).join(), a.toReversed().join(), a.toSorted().join(), a.with(0, 99).join(), a.join(";"), String(a), a.toLocaleString());
  const f = new Float32Array([3, NaN, -1, -0, 0, Infinity, 2]); f.sort();
  out.push(Array.from(f).map((x) => (Object.is(x, -0) ? "-0" : x)).join());
  const u = new Uint8Array([3, 1, 2]); u.sort((x, y) => y - x);
  out.push(u.join(), u.map((x) => x * 100).join(), u.filter((x) => x > 1).join(), u.reduce((s, x) => s + x), u.reduceRight((s, x) => s + "-" + x, ""));
  out.push(u.find((x) => x < 3), u.findIndex((x) => x < 3), u.findLast((x) => x > 1), u.findLastIndex((x) => x > 9), u.every((x) => x), u.some((x) => x > 2));
  const g = new Uint8Array(6); g.fill(7, 1, -1); g.set([1, 2], 4); g.copyWithin(0, 3);
  out.push(g.join(), [...g.keys()].join(), [...g.entries()].join("|"), [...g.values()].join());
  out.push(new Uint8Array(4).fill("2").join(), new Float64Array(2).fill({ valueOf: () => 1.5 }).join());
  out.push(Float32Array.from([1.1, 2], (x) => x * 2).join(), Int8Array.of(127, 128, -129).join(), new Uint8Array(new Set([4, 5])).join(), new Float64Array(new Int8Array([-1, 2])).join(), new Uint8Array("3").length);
  out.push(new Uint8Array({ length: 2, 0: 7 }).join(), Uint8Array.from("123", (x) => x * 2).join(), Uint8Array.of(1, 300).join());"#,
        r#"6
12
7
2
true
5
-3,10,0,0
10,0,0,7
7,0,0,10,-3,5
-3,0,0,5,7,10
99,-3,10,0,0,7
5;-3;10;0;0;7
5,-3,10,0,0,7
5,-3,10,0,0,7
-1,-0,0,2,3,Infinity,NaN
3,2,1
44,200,100
3,2
6
-1-2-3
2
1
2
-1
true
true
7,1,2,7,1,2
0,1,2,3,4,5
0,7|1,1|2,2|3,7|4,1|5,2
7,1,2,7,1,2
2,2,2,2
1.5,1.5
2.200000047683716,4
127,-128,127
4,5
-1,2
3
7,0
2,4,6
1,44"#,
    );
}

#[test]
fn properties() {
    agree(
        r#"const a = new Uint8Array(3); a.x = 5; a[1] = 9; a["2"] = 4; a[5] = 1; a[-0] = 3; a["1.5"] = 4; a[-1] = 4; a["01"] = 4;
  out.push(Object.keys(a).join(), Object.entries(a).join("|"), 1 in a, 3 in a, "x" in a, "-0" in a, a[5], a["01"], a[-1]);
  let s = ""; for (const k in a) { s += k; } for (const v of a) { s += v; } out.push(s);
  out.push(Object.getOwnPropertyNames(new Uint8Array(2)).join(), Object.keys(new Uint8Array(3)).join());
  const p = new Uint8Array([1, 2]); const [x, ...rest] = p; const m = Math.max(...p); out.push(x + ":" + rest, m, [...p, 3].length);
  const w = new Uint8Array(2); w[0] = { valueOf() { w[1] = 9; return 3; } }; out.push(w.join());
  class My extends Uint8Array { sum() { return this.reduce((acc, v) => acc + v, 0); } }
  const my = new My([1, 2, 3]); out.push(my.sum(), my instanceof Uint8Array, my.constructor.name, Object.prototype.toString.call(my), my.map((v) => v + 1) instanceof My);
  out.push(Object.prototype.toString.call(new Float32Array(1)), Object.prototype.toString.call(new ArrayBuffer(1)), Object.prototype.toString.call(new DataView(new ArrayBuffer(1))));
  out.push(Object.getPrototypeOf(Int8Array) === Object.getPrototypeOf(Float64Array), Object.getPrototypeOf(Int8Array).name, Uint8Array.BYTES_PER_ELEMENT, Float64Array.prototype.BYTES_PER_ELEMENT, Uint8Array.length, Uint8Array.prototype.fill.length);
  out.push(Uint8Array.prototype[Symbol.iterator] === Uint8Array.prototype.values, Uint8Array.prototype.toString === Array.prototype.toString, Object.getPrototypeOf(Uint8Array.prototype)[Symbol.toStringTag]);
  out.push(Object.getOwnPropertyNames(Object.getPrototypeOf(Int8Array.prototype)).join());
  out.push(Object.getOwnPropertyNames(Object.getPrototypeOf(Int8Array)).join(), Object.getOwnPropertyNames(Int8Array).join());"#,
        r#"0,1,2,x,01
0,3|1,9|2,4|x,5|01,4
true
false
true
false

4

012x01394
0,1
0,1,2
1:2
2
3
3,9
6
true
My
[object Uint8Array]
true
[object Float32Array]
[object ArrayBuffer]
[object DataView]
true
TypedArray
1
8
3
1
true
true

constructor,buffer,byteLength,byteOffset,length,entries,keys,values,at,copyWithin,every,fill,filter,find,findIndex,findLast,findLastIndex,forEach,includes,indexOf,join,lastIndexOf,map,reverse,reduce,reduceRight,set,slice,some,sort,subarray,toReversed,toSorted,with,toLocaleString,toString
length,name,prototype,of,from
length,name,prototype,BYTES_PER_ELEMENT"#,
    );
}

#[test]
fn errors() {
    agree(
        r#"const cases = [
    () => new ArrayBuffer(-1), () => ArrayBuffer(4), () => Uint8Array(4), () => new Uint8Array(-1),
    () => new Int32Array(new ArrayBuffer(8), 1), () => new Int32Array(new ArrayBuffer(7)), () => new Int32Array(new ArrayBuffer(8), 12), () => new Int32Array(new ArrayBuffer(8), 4, 2),
    () => Uint8Array.prototype.fill.call({}, 1), () => Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), "length").get.call({}),
    () => new DataView({}), () => new DataView(new ArrayBuffer(4), 5), () => new DataView(new ArrayBuffer(4), 1, 4), () => new DataView(new ArrayBuffer(4)).getInt32(1),
    () => new DataView(new ArrayBuffer(4)).getInt32(-1), () => DataView.prototype.getInt8.call({}, 0), () => new (Object.getPrototypeOf(Uint8Array))(),
    () => new Uint8Array(new ArrayBuffer(4), 1).set([1, 2, 3, 4]), () => new Uint8Array(1).set(null), () => new Uint8Array(3).with(5, 1),
    () => Object.freeze(new Uint8Array(1)), () => Object.seal(new Uint8Array(1)), () => new Uint8Array(3).map(1), () => new Uint8Array(3).sort(1), () => new Uint8Array(0).reduce((a, b) => a),
  ];
  for (const c of cases) { try { c(); out.push("no error"); } catch (e) { out.push(e.constructor.name + ": " + e.message); } }
  out.push(Object.freeze(new Uint8Array(0)).length, Object.isFrozen(Object.preventExtensions(new Uint8Array(1))), Object.isSealed(Object.preventExtensions(new Uint8Array(1))));"#,
        r#"RangeError: Invalid array buffer length
TypeError: Constructor ArrayBuffer requires 'new'
TypeError: Constructor Uint8Array requires 'new'
RangeError: Invalid typed array length: -1
RangeError: start offset of Int32Array should be a multiple of 4
RangeError: byte length of Int32Array should be a multiple of 4
RangeError: Start offset 12 is outside the bounds of the buffer
RangeError: Invalid typed array length: 2
TypeError: this is not a typed array.
TypeError: Method get TypedArray.prototype.length called on incompatible receiver #<Object>
TypeError: First argument to DataView constructor must be an ArrayBuffer
RangeError: Start offset 5 is outside the bounds of the buffer
RangeError: Invalid DataView length 4
RangeError: Offset is outside the bounds of the DataView
RangeError: Offset is outside the bounds of the DataView
TypeError: Method DataView.prototype.getInt8 called on incompatible receiver #<Object>
TypeError: Abstract class TypedArray not directly constructable
RangeError: offset is out of bounds
TypeError: Cannot convert undefined or null to object
RangeError: Invalid typed array index
TypeError: Cannot freeze array buffer views with elements
TypeError: Cannot seal array buffer views with elements
TypeError: 1 is not a function
TypeError: The comparison function must be either a function or undefined: 1
TypeError: Reduce of empty array with no initial value
0
false
true"#,
    );
}
