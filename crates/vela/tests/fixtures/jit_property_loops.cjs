// Loops over an object's properties go over into the second compiler's code, with the module's variables in registers:
// what is met late there (a getter, a setter, a proxy, another structure) reads and writes those variables.
const N = 3000000;
const show = (...all) => console.log(...all.map(x => Object.is(x, -0) ? '-0' : typeof x === 'object' ? JSON.stringify(x) : String(x)));
let s = 0, i = 0, count = 0;
const state = () => [s, i, count].join();
const plain = { v: 1 };
const getter = { get v() { count++; s = s + 1000; return i; } };
const proxy = new Proxy({}, { get() { count++; return s & 7; } });
const wider = { a: 0, b: 1, v: 2.5 }, text = { v: 'x' }, inherits = Object.create({ v: 3 });
for (const late of [getter, proxy, wider, inherits, {}, text]) {
  let from = plain; s = 0; count = 0;
  for (i = 0; i < N; i++) { if (i === N - 5) from = late; s = (s + from.v) & 0xffffff; }
  show('reads', state());
}
const setter = { set v(x) { count++; s = s ^ x; i = i + 1; } }, frozen = Object.freeze({ v: 9 });
for (const late of [setter, frozen, { w: 1 }, 5]) {
  let into = { v: 0 }; s = 1; count = 0;
  for (i = 0; i < N; i++) { if (i === N - 8) into = late; into.v = s; s = (s * 5 + 1) & 0xffff; }
  show('writes', state(), into);
}
try { let from = plain; for (i = 0; i < N; i++) { if (i === N - 3) from = null; s = (s + from.v) & 255; } } catch (e) { show(e.constructor.name, state()); }
// The same in a function, where the object changes its structure or what it has in the loop.
function sums(o, n, change) { for (let i = 0; i < n; i++) { o.a = (o.a + o.b) & 1023; if (i === n - 4) change(o); } return o; }
const changes = [o => { o.b = 1.5; }, o => { delete o.a; }, o => { o.c = 1; }, o => { Object.defineProperty(o, 'b', { get() { return 7; } }); }, Object.freeze, o => { o.a = -0; o.b = 'y'; }];
for (const change of changes) show('sums', sums({ a: 1, b: 3 }, N, change));
function plainSums(o, n) { for (let i = 0; i < n; i++) o.a = (o.a + o.b) & 1023; return o; }
show('plain', plainSums({ a: 1, b: 3 }, N), plainSums({ b: -5, a: 2 }, N), plainSums({ a: 0.5, b: 0.25 }, 9));
// A sum that is written to a property: it wraps only where nothing but its bits is read.
function bits(o, n) { let b = 0; for (let i = 0; i < n; i++) { const s = o.n + 2000000011; o.raw = s; b ^= s | 0; o.n = s | 0; } return [o.n, o.raw, b]; }
function negates(o, n) { for (let i = 0; i < n; i++) { o.c = o.a + o.b; o.a = (o.a + o.b) | 0; o.b = -o.b | 0; } return [o.a, o.b, o.c]; }
show('bits', bits({ n: 1, raw: 0 }, N), negates({ a: 1, b: 2147483647, c: 0 }, N), negates({ a: -5, b: -2147483648, c: 0 }, N + 1));
