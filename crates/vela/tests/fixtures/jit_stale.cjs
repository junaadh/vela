// What a function knew of an object before a call that changes it, where the call is made in a function put in
// place: hot enough for the second compiler in a plain run. argv: reads, writes or method, and how often.
const which = process.argv[2] || 'reads', N = Number(process.argv[3] || 12000000);
const change = { get(o) { Object.defineProperty(o, 'b', { get() { return 1000; }, configurable: true, enumerable: true }); }, freeze(o) { Object.freeze(o); }, remove(o) { delete o.a; }, lose(o) { delete o.b; }, none(o) { o.c = 4; } };
function leaf(o, v) { try { change[v](o); } finally { } return 1; }
function mid(o, v) { const r = leaf(o, v); return r + 1; }
function reads(o, v) { const x = o.b; const r = mid(o, v); return o.b + x + r; }
function writes(o, v) { const x = o.b; const r = mid(o, v); o.b = 70; return x + r; }
class K { constructor() { this.a = 1; this.b = 2; this.c = 3; }
  mid(v) { const r = leaf(this, v); return r + 1; }
  reads(v) { const x = this.b; const r = this.mid(v); return this.b + x + r; } }
const fresh = () => ({ a: 1, b: 2, c: 3 });
const [f, make] = { reads: [reads, fresh], writes: [writes, fresh], method: [(o, v) => o.reads(v), () => new K()] }[which];
const names = ['get', 'freeze', 'remove', 'lose', 'none'];
for (let i = 0; i < 100000; i++) leaf(make(), names[i % 5]);
let o = make(); for (let i = 0; i < N; i++) { if (i % 1000 === 0) o = make(); f(o, 'none'); }
for (let j = 0; j < 2; j++) for (const v of names) { const o = make(); let r; try { r = f(o, v); } catch (e) { r = e.constructor.name; } console.log(which, v, r, JSON.stringify(o)); }
