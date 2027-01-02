// A fraction that a function in the place of its call pushes: computed there, given, kept from before, -0 and NaN.
class List { constructor() { this.all = []; this.n = 0; }
  half(v) { this.n++; this.all.push(v * 0.5); return this.n; }
  given(v) { this.n++; this.all.push(v); return this.n; }
  both(a, b) { const s = a * 1.5 + b, d = a - b * 0.25; this.all.push(s); this.all.push(d); return s + d; }
  sum(v) { let t = 0.1; t = t + v; this.n += t; this.all.push(t); return t; }
  wide(v) { this.n++; this.all.push(v * 4294967296); return this.n; } }
function use(list, i) { return list.half(i) + list.given(i + 0.25) + list.both(i, 3) + list.sum(i) + list.wide(i); }
const mix = (all) => { let h = 0; for (const v of all) h = (h * 31 + Math.floor(v * 8)) % 1000003; return h; };
let out = 0, seen = [];
for (let r = 0; r < 4000; r++) { const list = new List(); for (let i = 0; i < 100; i++) out += use(list, i); seen = list.all; if (r % 500 === 499) console.log(r, out, mix(seen), seen.length, seen.every((v) => typeof v === 'number')); }
const odd = new List(); for (const v of [-0, NaN, Infinity, 1e300, -1.5, 2147483648, 0.1]) { odd.half(v); odd.given(v); }
console.log(odd.all.map((v) => Object.is(v, -0) ? '-0' : String(v)).join());
