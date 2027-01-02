// Loops over typed arrays in the code of the second compiler, where what it took for granted of
// them stops holding: another kind, no element, detached or resized, and numbers that leave i32.
const show = v => Object.is(v, -0) ? '-0' : typeof v === 'object' && v ? '[' + Array.prototype.map.call(v, show).join() + ']' : String(v);
const say = (name, value) => console.log(name, show(value));
// Runs `f` until it is compiled, then on each of `odd`, and on the usual between them.
function run(name, f, usual, ...odd) {
  let last;
  const often = n => { for (let i = 0; i < n; i++) last = f(...usual()); };
  const once = make => { try { say(name, f(...make())); } catch (e) { say(name, e.constructor.name + ': ' + e.message); } };
  often(3000); say(name, last);
  for (const make of odd) { once(make); once(make); often(100); say(name, last); once(make); }
  often(3000); say(name, last);
  for (const make of odd) once(make);
}
const bytes = n => new Uint8Array(n).map((_, i) => i * 7 + 3);
const floats = n => new Float64Array(n).map((_, i) => i % 7 + 0.5);
const resizable = (n, max) => { const b = new ArrayBuffer(n, { maxByteLength: max }); const v = new Uint8Array(b); v.fill(3); return v; };
const holes = () => [1, , 3];

function crc(p: Uint8Array) { let c = -1; for (let i = 0; i < p.length; i++) { c ^= p[i]; for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1)); } return (c ^ -1) >>> 0; }
const p = bytes(3000);
run('crc', crc, () => [p], () => [new Int8Array(p.buffer)], () => [new Int32Array([-1, 1 << 30, 5])], () => [new Float64Array([1.5, NaN, -0, 1e300])],
  () => [[1, 2, '3']], () => [holes()], () => ['123'], () => [new Uint8Array(0)], () => [{ length: 3, 0: 1, 1: 2, 2: 3 }], () => [new DataView(p.buffer)], () => [null]);

function dot(a: Float64Array, b: Float64Array) { let t = 0; for (let i = 0; i < a.length; i++) t += a[i] * b[i]; return t; }
const a = floats(3000), b = floats(3000);
run('dot', dot, () => [a, b], () => [a, floats(10)], () => [new Float64Array([-0]), new Float64Array([1])], () => [new Float64Array([NaN, 1]), b],
  () => [new Float32Array([1.1, 2.2]), new Float32Array([3.3, 4.4])], () => [[1, 2], [3, 4]], () => [a, { 0: 1, 1: 2 }], () => [new BigInt64Array(2), new BigInt64Array(2)],
  () => [new Uint32Array([4294967295, 2]), new Uint32Array([4294967295, 3])]);

// The sign of a zero: a negation that only bit operators read, and one that is looked at.
function signs(p) { let bits = 0, zeros = 0, last = 0; for (let i = 0; i < p.length; i++) { const m = -(p[i] & 1); bits ^= m & 0xabcd; const n = -(p[i] & 2); if (Object.is(n, -0)) zeros++; last = -(p[i] & 4); } return [bits, zeros, last]; }
run('signs', signs, () => [p], () => [new Uint8Array([0])], () => [new Int32Array([-2147483648, 1])], () => [new Float64Array([0.5, -0])]);

// Products and sums of elements that leave i32, and zeros with a sign.
function products(a, b) { let s = 0, inverse = 0; for (let i = 0; i < a.length; i++) { const t = a[i] * b[i]; inverse += 1 / t; s = s + t + a[i] - b[i]; } return [s, inverse]; }
const ints = new Int32Array(3000).map((_, i) => i % 5 + 1), threes = new Int32Array(3000).fill(3);
run('products', products, () => [ints, threes], () => [new Int32Array([0, 1]), new Int32Array([-1, 1])], () => [new Int32Array([-2147483648]), new Int32Array([-1])],
  () => [new Int32Array([2000000000, 2000000000]), new Int32Array([2000000000, 2])], () => [new Uint32Array([4294967295]), new Uint32Array([4294967295])]);

// What is written past the end is still worked out; each kind makes its own of a value.
let worked = 0;
function fill(o, n, value) { for (let i = 0; i < n; i++) o[i] = (worked++, value + i); return [o[0], o[1], o[o.length - 1], o.length, worked]; }
const out = new Uint8Array(3000);
run('fill', fill, () => [out, 3000, 1], () => [new Uint8Array(4), 9, 250], () => [new Uint8ClampedArray(4), 4, -1.5], () => [new Uint8ClampedArray(4), 4, 253.5],
  () => [new Int16Array(4), 4, 70000], () => [new Float32Array(4), 4, 0.1], () => [new Int32Array(4), 4, NaN], () => [new Uint32Array(4), 4, -7], () => [new Float64Array(4), 4, -0],
  () => [[], 3, 1], () => [new Uint8Array(4), 4, '1'], () => [new Uint8Array(4), 4, { valueOf() { return 5; }, toString() { return 'five'; } }], () => [new Uint8Array(4), 2, 3n]);

// The array changes under the loop, by what it calls.
// One with a loop, which is not put where it is called: the code calls it.
function poke(p, change) { for (let i = 0; i < 1; i++) change(p); }
function under(p: Uint8Array, at, change) { let s = 0, n = 0; for (let i = 0; i < p.length; i++) { if (i === at) poke(p, change); s += p[i]; n++; if (n > 5000) break; } return [s, n, p.length]; }
// And where the loop does not ask for the length again.
function fixed(p: Uint8Array, at, change) { let s = 0, missing = 0; for (let i = 0; i < 3000; i++) { if (i === at) poke(p, change); const v = p[i]; if (v === undefined) missing++; else s += v; } return [s, missing]; }
const none = () => {};
const rounds = bytes(3000);
run('under', under, () => [rounds, 7, none],
  () => [resizable(3000, 4000), 100, v => v.buffer.resize(200)],
  () => [resizable(3000, 4000), 100, v => v.buffer.resize(3500)],
  () => [resizable(3000, 4000), 100, v => v.buffer.resize(0)],
  () => [bytes(3000), 100, v => v.buffer.transfer()],
  () => [bytes(3000), 100, v => Object.defineProperty(v, 'length', { value: 200 })],
  () => [bytes(3000), 100, v => Object.defineProperty(v, 'length', { get() { return 4000; } })],
  () => [bytes(3000), 100, v => v.fill(1)]);

run('fixed', fixed, () => [rounds, 7, none],
  () => [resizable(3000, 4000), 100, v => v.buffer.resize(200)],
  () => [resizable(3000, 4000), 100, v => v.buffer.resize(3500)],
  () => [resizable(3000, 4000), 100, v => v.buffer.resize(0)],
  () => [bytes(3000), 100, v => v.buffer.transfer()],
  () => [bytes(3000), 100, v => Object.defineProperty(v, 'length', { value: 200 })],
  () => [bytes(3000), 100, v => Object.defineProperty(v, 'length', { get() { return 4000; } })],
  () => [bytes(3000), 100, v => v.fill(1)]);

// The same where the read is past the end: `undefined`, not NaN.
function past(p, n) { let last = 0, missing = 0; for (let i = 0; i < n; i++) { const v = p[i]; if (v === undefined) missing++; else last = v; } return [last, missing]; }
run('past', past, () => [p, 3000], () => [p, 3010], () => [new Uint8Array(0), 3], () => [resizable(8, 16), 12]);

// Indices made with arithmetic, by widths that are no small whole number.
function grid(p, w, h, by) { let s = 0, missing = 0; for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) { const v = p[(y * w + x) * by + (x - x)]; if (v === undefined) missing++; else s += v; } return [s, missing]; }
function wrapped(p, n, base) { let s = 0; for (let i = 0; i < n; i++) s += p[(base + i) | 0] ?? -1; return s; }
run('grid', grid, () => [p, 50, 40, 1], () => [p, 2.5, 4, 1], () => [p, NaN, 4, 1], () => [p, 50, 4, -1], () => [p, 50, 4, 0.5], () => [p, 3, 4, 2 ** 53], () => [p, 50, 4, -0], () => [p, 70000, 1, 70000]);
run('wrapped', wrapped, () => [p, 3000, 0], () => [p, 10, -5], () => [p, 10, 2147483640], () => [p, 10, 4294967296], () => [p, 10, 1e300], () => [p, 10, 0.5]);

// Two views of one buffer, where a write to one changes what the other reads.
function both(x, y, n) { let s = 0; for (let i = 0; i < n; i++) { x[i] = i + 0.5; s = (s + y[2 * i + 1]) | 0; y[2 * i + 1] = 0x3ff00000; s = (s + x[i]) | 0; } return s; }
const shared = new ArrayBuffer(8 * 1000);
run('both', both, () => [new Float64Array(shared), new Uint32Array(shared), 1000], () => [new Float64Array(shared), new Int32Array(shared), 1001]);

// A sum that starts as a whole number, and one that stops being a number.
function sum(p, first) { let t = first; for (let i = 0; i < p.length; i++) t += p[i]; return t; }
run('sum', sum, () => [a, 0], () => [a, 'x'], () => [new Uint8Array([1, 2]), -0], () => [new Float64Array([-0, -0]), -0], () => [ints, 2147483647], () => [[1, 2n], 0]);
