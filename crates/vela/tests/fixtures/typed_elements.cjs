'use strict';
// Every kind's conversions, element by element, in both byte orders, and over views that
// share, move and lose their bytes.
const kinds = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array];
if (globalThis.Float16Array) kinds.push(Float16Array);
const values = [0, -0, 1, -1, 1.5, 2.5, -1.5, 127, 128, -129, 255, 256, 65535, 65536, -65537, 2147483647, 2147483648, 4294967295, 4294967296.7, -4294967297,
  9007199254740993, 9.2e18, -9.3e18, 1.8446744073709552e19, 1e21, -1e300, NaN, Infinity, -Infinity, 0.1];
for (const Kind of kinds) {
  const a = new Kind(2);
  const out = values.map((v) => { a[1] = v; return Object.is(a[1], -0) ? '-0' : String(a[1]); });
  console.log(Kind.name, out.join(), a[0], a[2], a[-1]);
  const view = new DataView(new ArrayBuffer(8));
  const name = Kind.name.replace('Array', '').replace('Clamped', '');
  console.log([true, false].map((little) => values.slice(0, 16).map((v) => { view['set' + name](0, v, little); return view['get' + name](0, little) + ':' + view.getUint8(0); }).join()).join(' '));
}
for (const Kind of [BigInt64Array, BigUint64Array]) {
  const a = new Kind(1);
  console.log(Kind.name, [0n, 1n, -1n, 2n ** 63n, -(2n ** 63n) - 1n, 2n ** 64n + 5n].map((v) => { a[0] = v; return String(a[0]); }).join());
}
const buffer = new ArrayBuffer(8);
const whole = new Uint8Array(buffer);
const part = new Uint16Array(buffer, 2, 2);
part[0] = 0x0201;
part[1] = 0x0403;
console.log(whole.join(), part.join());
const shared = structuredClone(new Uint8Array(new SharedArrayBuffer(4)));
const moved = buffer.transfer(16);
console.log(whole[2], whole.length, part[0], new Uint8Array(moved).join(), shared[0]);
whole[2] = 9;
console.log(whole[2], new Uint8Array(moved)[2]);
const grow = new ArrayBuffer(2, { maxByteLength: 8 });
const tracking = new Uint8Array(grow);
grow.resize(6);
tracking[5] = 7;
console.log(tracking.length, tracking[5]);
grow.resize(1);
tracking[5] = 8;
console.log(tracking.length, tracking[5], tracking[0]);
