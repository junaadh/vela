// `DataView`'s get and set, which compiled code does itself, and where its guesses break.
const out = [];
const log = (...a) => out.push(a.map(x => Object.is(x, -0) ? '-0' : String(x)).join(' '));
const tried = (f) => { try { return f(); } catch (e) { return e.constructor.name + (e.code ? ' ' + e.code : ''); } };

const bytes = new Uint8Array(64).map((_, i) => (i * 37 + 130) & 255);
const view = new DataView(bytes.buffer, 3, 48);

// Loops, every kind and both orders, at offsets that nothing is aligned at.
function gets(d, little) {
  let s = [0, 0, 0, 0, 0, 0, 0, 0];
  for (let i = 0; i < 40; i++) {
    s[0] += d.getInt8(i); s[1] += d.getUint8(i); s[2] += d.getInt16(i, little); s[3] += d.getUint16(i, little);
    s[4] += d.getInt32(i, little); s[5] += d.getUint32(i, little); s[6] += d.getFloat32(i, little) * 0 + 1; s[7] ^= d.getFloat64(i, little) > 0;
  }
  return s.join();
}
function big(d) { let s = 0; for (let i = 0; i < 40; i++) s = (s + d.getInt16(i) + d.getUint32(i) % 1000) | 0; return s; }
function sets(d, little) {
  const values = [1, -1, 300.7, -300.7, 70000, 4294967297, NaN, -0, 1e300, true, -2.5, Infinity];
  let seen = '';
  for (let i = 0; i < values.length; i++) {
    const v = values[i];
    d.setInt8(0, v); d.setUint8(1, v); d.setInt16(2, v, little); d.setUint16(4, v, little);
    d.setInt32(6, v, little); d.setUint32(10, v, little); d.setFloat32(14, v, little); d.setFloat64(18, v, little);
    for (let j = 0; j < 26; j++) seen += d.getUint8(j).toString(36);
    seen += ',' + d.getFloat32(14, little) + ',' + d.getFloat64(18, little) + ';';
  }
  return seen;
}
// The same in functions that a loop calls.
const get = (d, at, little) => d.getInt16(at, little) + d.getUint32(at + 2, little) + d.getFloat64(at + 6, little) * 0;
const set = (d, at, v, little) => { d.setInt16(at, v, little); d.setFloat32(at + 2, v, little); return d.getInt32(at); };
const f32 = (d, at) => d.getFloat32(at);
const f64 = (d, at) => d.getFloat64(at);
const raw = new DataView(new ArrayBuffer(32));

for (let round = 0; round < 300; round++) {
  const a = gets(view, round % 2 === 0), b = big(view), c = sets(raw, round % 3 === 0);
  let s = 0, t = 0;
  for (let i = 0; i < 40; i++) s = (s + get(view, i % 30, i % 2 === 0)) % 1000003;
  for (let i = 0; i < 20; i++) t ^= set(raw, i % 8, i * 1000.5 - 3000, i % 2);
  if (round === 0 || round === 299) log(a, b, c, s, t);
}
raw.setUint32(0, 0x7fc00001); raw.setUint32(8, 0xfff80000); log(f32(raw, 0), f64(raw, 8));

// Past the end in the middle of a loop: what was written before stays, and it is written once.
function fill(d, n) { for (let i = 0; i < n; i++) d.setUint16(i * 2, i + 1); }
function walk(d, n) { let s = 0; for (let i = 0; i < n; i++) s += d.getUint16(i * 2); return s; }
for (let i = 0; i < 400; i++) { fill(raw, 16); walk(raw, 16); get(view, 1, true); }
log(tried(() => fill(raw, 17)), walk(raw, 16));
log(tried(() => walk(raw, 17)), tried(() => get(view, 40, true)), tried(() => get(view, -1, true)), tried(() => get(view, 1.5, true)), tried(() => get(view, 2 ** 32, true)));
log(tried(() => get(view, NaN)), tried(() => get(view, undefined)), tried(() => get(view, -0)), tried(() => get(view, '3')));
log(get(view, 1, 'yes'), get(view, 1, 0), get(view, 1), tried(() => set(raw, 0, undefined) && 'nan'), tried(() => set(raw, 0, null)), tried(() => set(raw, 0, '12')), tried(() => set(raw, 0, 1n)));
log(set(raw, 0, { valueOf() { log('valueOf'); return 5; } }, true));

// A buffer that shrinks, and one that is detached.
const grows = new ArrayBuffer(16, { maxByteLength: 32 });
const tracking = new DataView(grows), fixed = new DataView(grows, 0, 16);
for (let i = 0; i < 400; i++) { walk(tracking, 8); walk(fixed, 8); }
grows.resize(8);
log(walk(tracking, 4), tried(() => walk(tracking, 5)), tried(() => walk(fixed, 1)));
grows.resize(32);
log(walk(tracking, 16), walk(fixed, 8));
grows.transfer();
log(tried(() => walk(tracking, 1)), tried(() => walk(fixed, 1)), tried(() => fill(fixed, 1)), tried(() => get(fixed, 0)));

// Other receivers, and methods that are the program's own.
const fake = { getUint16: (i) => i * 10, setUint16() { log('own set'); } };
log(walk(fake, 5), tried(() => fill(fake, 2)));
const borrowed = { getUint16: DataView.prototype.getUint16 };
log(tried(() => walk(borrowed, 1)), tried(() => walk(new Proxy(raw, {}), 1)), tried(() => walk(null, 1)));
class Sub extends DataView {}
const sub = new Sub(new ArrayBuffer(16));
fill(sub, 8); log(walk(sub, 8));
const own = new DataView(new ArrayBuffer(16));
fill(own, 8); log(walk(own, 8));
own.getUint16 = () => 2;
log(walk(own, 8), walk(raw, 8));

// The prototype's method replaced while a loop runs, which forgets what the loop found.
const real = DataView.prototype.getUint16;
function swaps(d, o, at) {
  let s = 0;
  for (let i = 0; i < 8; i++) {
    if (i === at) o.getUint16 = function () { return 1000; };
    s += d.getUint16(i * 2);
  }
  return s;
}
const other = {};
for (let i = 0; i < 400; i++) swaps(raw, other, 99);
log(swaps(raw, other, 99), swaps(raw, DataView.prototype, 4), walk(raw, 8), get(view, 1, true));
DataView.prototype.getUint16 = real;
log(walk(raw, 8), swaps(raw, other, 99));

// A property that a loop reads of a prototype, and one that it then writes.
const base = { step: 1 };
const child = Object.create(base);
function steps(o, b, at) { let s = 0; for (let i = 0; i < 50; i++) { if (i === at) b.step = 100; s += o.step; } return s; }
const elsewhere = { step: 0 };
for (let i = 0; i < 400; i++) steps(child, elsewhere, 99);
log(steps(child, elsewhere, 99), steps(child, base, 10), steps(child, elsewhere, 99));
child.step = 5; log(steps(child, elsewhere, 99));

// A typed array's `length` in a function, and what changes it.
const length = (a, i) => i < a.length ? a[i] : -1;
const many = new Uint8Array(8).fill(1);
const sum = (a) => { let s = 0; for (let i = 0; i < 20; i++) s += length(a, i); return s; };
for (let i = 0; i < 400; i++) sum(many);
const resizable = new ArrayBuffer(4, { maxByteLength: 16 });
const follows = new Uint8Array(resizable);
log(sum(many), sum(follows));
resizable.resize(12); log(sum(follows));
resizable.resize(0); log(sum(follows));
many.buffer.transfer(); log(sum(many));
const shadowed = new Uint8Array(8);
Object.defineProperty(shadowed, 'length', { value: 2 });
log(sum(shadowed));
const typed = Object.getPrototypeOf(Uint8Array.prototype);
const getter = Object.getOwnPropertyDescriptor(typed, 'length');
const again = new Uint8Array(8);
log(sum(again));
Object.defineProperty(typed, 'length', { get() { return 3; }, configurable: true });
log(sum(again));
Object.defineProperty(typed, 'length', getter);
log(sum(again));

console.log(out.join('\n'));

{
// A NaN's bytes: its sign and payload are kept by compiled code as by the interpreter.
const bytes = (d, n) => Array.from(new Uint8Array(d.buffer, 0, n), (x) => x.toString(16).padStart(2, '0')).join('');
const F64 = new Float64Array(1), F32 = new Float32Array(1), D = new DataView(new ArrayBuffer(8)), E = new DataView(new ArrayBuffer(4));
function put(v) { F64[0] = v; F32[0] = v; D.setFloat64(0, v); E.setFloat32(0, v, true); return bytes(F64, 8) + ' ' + bytes(F32, 4) + ' ' + bytes(D, 8) + ' ' + bytes(E, 4); }
const negated = (v) => put(-v);
const nans = { nan: () => NaN, zeros: (z) => z / z, root: () => Math.sqrt(-1), logs: () => Math.log(-1), minus: (z) => -(z / z), parsed: () => parseFloat('x') };
// Of `Math.log(-1)`'s NaN, which signals, Node quiets what goes into a `Float64Array` only at times.
for (const [name, make] of Object.entries(nans)) {
  const seen = new Set();
  for (let i = 0; i < 400; i++) { const all = put(make(0)) + ' / ' + negated(make(0)); seen.add(name === 'logs' ? all.split(' ').filter((_, at) => at % 5 !== 0).join(' ') : all); }
  console.log(name, ...seen);
}
const L = new Float64Array(4), S = new Float32Array(4), V = new DataView(new ArrayBuffer(32));
// From an array, so that neither engine knows the sign ahead of time.
const given = [NaN, -NaN, 0 / 0, Math.sqrt(-1)];
for (let i = 0; i < 300000; i++) { const x = -given[i & 3]; L[i & 3] = x; S[i & 3] = x; V.setFloat64((i & 3) * 8, x, true); }
console.log(bytes(L, 32), bytes(S, 16), bytes(V, 32));
}
