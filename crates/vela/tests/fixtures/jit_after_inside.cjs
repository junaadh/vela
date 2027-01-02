// Hot in a plain run: what a call from inside leaves behind. Each line has one thing that may go wrong.
let mode = '', runs = 0, seen = '';
const N = Number(process.argv[2] || 12000000);
const names = e => e.stack.split('\n').slice(1, 5).map(l => l.trim().split(' ')[1]).join(' ');
const change = { none(o) { o.c = 4; }, remove(o) { delete o.a; }, text(o) { o.b = 'text'; }, trace(o) { seen = names(new Error('x')); } };
function leaf(o) { runs++; try { change[mode || 'none'](o); } finally { } return 1; }
// Reads the object again itself after the call.
function again1(o) { const x = o.b; const r = leaf(o); return x + r + o.b; }
function again(o) { const r = again1(o); return r + 1; }
// A number that is text after the call, with a value from before it read later.
function text1(o, k) { const x = o.c + k; const r = leaf(o); const y = o.b + 1; return x + r + y; }
function text(o, k) { const z = k + 5; const r = text1(o, k); return r + z; }
// What a method is called on, which nothing reads any more.
class K { constructor() { this.a = 1; this.b = 2; this.c = 3; }
  one(k) { const r = leaf(this); return r + k; } two(k) { const r = this.one(k); return r + 1; } }
function trace(o, k) { const r = new Array(1) && o.two(k); return r + 1; }
const tops = { again: [again, () => ({ a: 1, b: 2, c: 3 }), 'remove'], text: [text, () => ({ a: 1, b: 2, c: 3 }), 'text'], trace: [trace, () => new K(), 'trace'] };
for (const [name, [f, make, odd]] of Object.entries(tops)) {
  for (let i = 0; i < 100000; i++) { mode = i & 1 ? odd : 'none'; leaf(make()); } mode = '';
  let o = make(); for (let i = 0; i < N; i++) { if (i % 1000 === 0) o = make(); f(o, i & 7); }
  for (let j = 0; j < 2; j++) { const o = make(); runs = 0; seen = ''; mode = odd; let r; try { r = f(o, j); } catch (e) { r = e.message; } mode = ''; console.log(name, r, runs, seen, JSON.stringify(o)); }
}
