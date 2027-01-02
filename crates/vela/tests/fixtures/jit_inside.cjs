// Functions put where they are called that still make calls: what is called from inside them throws,
// runs out of stack, looks at the stack, collects, writes what those around it read before, takes the
// function in place away, or leaves the machine code for good. With one, two and three functions in
// place. Each has functions of its own, as what is known of one is known wherever it is called.
require('v8').setFlagsFromString('--expose-gc');
const gc = require('vm').runInNewContext('gc');
const out = [];
const show = v => Object.is(v, -0) ? '-0' : typeof v === 'object' && v !== null ? (v.toJSON ? 'with toJSON' : JSON.stringify(v)) : String(v);
const say = (...all) => out.push(all.map(show).join(' '));
// What the stack ended in is named at another column than Node has.
const where = (e, frames = 5) => e.message.startsWith('Maximum') ? 'deep' : e.stack.split('\n').slice(1, 1 + frames).map(line => line.trim().replace(/\(?[^ (]*jit_inside\.cjs:/, '(').replace(/^at /, '')).join(' | ');
const fresh = () => ({ a: 1, b: 2, c: 0, d: { text: 'held' }, e: 0 });
// Calls it often as usual, then with each odd one, and often again.
function run(name, f, odd, n = 30000) {
  let o, last;
  const often = n => { for (let i = 0; i < n; i++) { if (i % 1000 === 0) o = fresh(); last = f(o, i & 3); } };
  const once = v => { o = fresh(); try { say(name, v, f(o, v), o); } catch (e) { say(name, v, e.constructor.name + ': ' + e.message, where(e), o); } };
  often(n); say(name, last, o);
  for (const v of odd) { once(v); once(v); often(300); say(name, last, o); once(v); }
  often(3000); say(name, last, o);
  for (const v of odd) once(v);
}
function deep(n) { return deep(n + 1) + 1; }
function* three(n) { yield n; yield n + 1; return n + 2; }
function churn() { let s = 0; for (let i = 0; i < 3000; i++) { const t = { text: 'new' + i, list: [i] }; s += t.list[0]; } return s; }


function throws1_f0(o, v) { o.e = v; try { if (v === 't') throw new RangeError('odd ' + v); if (v === 'u') return v.x.y; } finally { o.c += 1; } return 3; }
function throws1_f1(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = throws1_f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
function throws1_top(o, v) { const x = o.b; const r = throws1_f1(o, v); return r + x; }
run('throws1', throws1_top, ["t","u"]);

function throws2_f0(o, v) { o.e = v; try { if (v === 't') throw new RangeError('odd ' + v); if (v === 'u') return v.x.y; } finally { o.c += 1; } return 3; }
function throws2_f2(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = throws2_f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
function throws2_f1(o, v) { const b = o.b; const r = throws2_f2(o, v); o.c += 1; return (r + b) * 2 + o.b; }
function throws2_top(o, v) { const x = o.b; const r = throws2_f1(o, v); return r + x; }
run('throws2', throws2_top, ["t","u"]);

function throws3_f0(o, v) { o.e = v; try { if (v === 't') throw new RangeError('odd ' + v); if (v === 'u') return v.x.y; } finally { o.c += 1; } return 3; }
function throws3_f3(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = throws3_f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
function throws3_f2(o, v) { const b = o.b; const r = throws3_f3(o, v); o.c += 1; return (r + b) * 2 + o.b; }
function throws3_f1(o, v) { const r = throws3_f2(o, v); const s = o.a; o.c += 1; o.a = s; return r + o.b + o.a; }
function throws3_top(o, v) { const x = o.b; const r = throws3_f1(o, v); return r + x; }
run('throws3', throws3_top, ["t","u"]);

function overflows1_f0(o, v) { o.e = v; try { if (v === 'd') deep(0); } finally { o.c += 1; } return 3; }
function overflows1_f1(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = overflows1_f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
function overflows1_top(o, v) { const x = o.b; const r = overflows1_f1(o, v); return r + x; }
run('overflows1', overflows1_top, ["d"]);

function overflows2_f0(o, v) { o.e = v; try { if (v === 'd') deep(0); } finally { o.c += 1; } return 3; }
function overflows2_f2(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = overflows2_f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
function overflows2_f1(o, v) { const b = o.b; const r = overflows2_f2(o, v); o.c += 1; return (r + b) * 2 + o.b; }
function overflows2_top(o, v) { const x = o.b; const r = overflows2_f1(o, v); return r + x; }
run('overflows2', overflows2_top, ["d"]);

function overflows3_f0(o, v) { o.e = v; try { if (v === 'd') deep(0); } finally { o.c += 1; } return 3; }
function overflows3_f3(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = overflows3_f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
function overflows3_f2(o, v) { const b = o.b; const r = overflows3_f3(o, v); o.c += 1; return (r + b) * 2 + o.b; }
function overflows3_f1(o, v) { const r = overflows3_f2(o, v); const s = o.a; o.c += 1; o.a = s; return r + o.b + o.a; }
function overflows3_top(o, v) { const x = o.b; const r = overflows3_f1(o, v); return r + x; }
run('overflows3', overflows3_top, ["d"]);

function looks1_f0(o, v) { o.e = v; try { if (v === 's') return where(new Error('here')); if (v === 'k') { const t = {}; Error.captureStackTrace(t); return where(t); } } finally { o.c += 1; } return 3; }
function looks1_f1(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = looks1_f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
function looks1_top(o, v) { const x = o.b; const r = looks1_f1(o, v); return r + x; }
run('looks1', looks1_top, ["s","k"]);

function looks2_f0(o, v) { o.e = v; try { if (v === 's') return where(new Error('here')); if (v === 'k') { const t = {}; Error.captureStackTrace(t); return where(t); } } finally { o.c += 1; } return 3; }
function looks2_f2(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = looks2_f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
function looks2_f1(o, v) { const b = o.b; const r = looks2_f2(o, v); o.c += 1; return (r + b) * 2 + o.b; }
function looks2_top(o, v) { const x = o.b; const r = looks2_f1(o, v); return r + x; }
run('looks2', looks2_top, ["s","k"]);

function looks3_f0(o, v) { o.e = v; try { if (v === 's') return where(new Error('here')); if (v === 'k') { const t = {}; Error.captureStackTrace(t); return where(t); } } finally { o.c += 1; } return 3; }
function looks3_f3(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = looks3_f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
function looks3_f2(o, v) { const b = o.b; const r = looks3_f3(o, v); o.c += 1; return (r + b) * 2 + o.b; }
function looks3_f1(o, v) { const r = looks3_f2(o, v); const s = o.a; o.c += 1; o.a = s; return r + o.b + o.a; }
function looks3_top(o, v) { const x = o.b; const r = looks3_f1(o, v); return r + x; }
run('looks3', looks3_top, ["s","k"]);

function collects1_f0(o, v) { o.e = v; try { if (v === 'g') { gc(); churn(); gc(); churn(); return 5; } } finally { o.c += 1; } return 3; }
function collects1_f1(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = collects1_f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
function collects1_top(o, v) { const x = o.b; const r = collects1_f1(o, v); return r + x; }
run('collects1', collects1_top, ["g"]);

function collects2_f0(o, v) { o.e = v; try { if (v === 'g') { gc(); churn(); gc(); churn(); return 5; } } finally { o.c += 1; } return 3; }
function collects2_f2(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = collects2_f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
function collects2_f1(o, v) { const b = o.b; const r = collects2_f2(o, v); o.c += 1; return (r + b) * 2 + o.b; }
function collects2_top(o, v) { const x = o.b; const r = collects2_f1(o, v); return r + x; }
run('collects2', collects2_top, ["g"]);

function collects3_f0(o, v) { o.e = v; try { if (v === 'g') { gc(); churn(); gc(); churn(); return 5; } } finally { o.c += 1; } return 3; }
function collects3_f3(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = collects3_f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
function collects3_f2(o, v) { const b = o.b; const r = collects3_f3(o, v); o.c += 1; return (r + b) * 2 + o.b; }
function collects3_f1(o, v) { const r = collects3_f2(o, v); const s = o.a; o.c += 1; o.a = s; return r + o.b + o.a; }
function collects3_top(o, v) { const x = o.b; const r = collects3_f1(o, v); return r + x; }
run('collects3', collects3_top, ["g"]);

function writes1_f0(o, v) { o.e = v; try { if (v === 'i') o.a = 100; if (v === 'f') o.a = o.b = 1.5; if (v === 't') { o.a = 'text'; o.b = null; } if (v === 'n') { delete o.b; o.z = 1; } if (v === 'm') { Object.defineProperty(o, 'a', { get() { o.c += 10; return 7; }, configurable: true, enumerable: true }); } } finally { o.c += 1; } return 3; }
function writes1_f1(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = writes1_f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
function writes1_top(o, v) { const x = o.b; const r = writes1_f1(o, v); return r + x; }
run('writes1', writes1_top, ["i","f","t","n","m"]);

function writes2_f0(o, v) { o.e = v; try { if (v === 'i') o.a = 100; if (v === 'f') o.a = o.b = 1.5; if (v === 't') { o.a = 'text'; o.b = null; } if (v === 'n') { delete o.b; o.z = 1; } if (v === 'm') { Object.defineProperty(o, 'a', { get() { o.c += 10; return 7; }, configurable: true, enumerable: true }); } } finally { o.c += 1; } return 3; }
function writes2_f2(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = writes2_f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
function writes2_f1(o, v) { const b = o.b; const r = writes2_f2(o, v); o.c += 1; return (r + b) * 2 + o.b; }
function writes2_top(o, v) { const x = o.b; const r = writes2_f1(o, v); return r + x; }
run('writes2', writes2_top, ["i","f","t","n","m"]);

function writes3_f0(o, v) { o.e = v; try { if (v === 'i') o.a = 100; if (v === 'f') o.a = o.b = 1.5; if (v === 't') { o.a = 'text'; o.b = null; } if (v === 'n') { delete o.b; o.z = 1; } if (v === 'm') { Object.defineProperty(o, 'a', { get() { o.c += 10; return 7; }, configurable: true, enumerable: true }); } } finally { o.c += 1; } return 3; }
function writes3_f3(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = writes3_f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
function writes3_f2(o, v) { const b = o.b; const r = writes3_f3(o, v); o.c += 1; return (r + b) * 2 + o.b; }
function writes3_f1(o, v) { const r = writes3_f2(o, v); const s = o.a; o.c += 1; o.a = s; return r + o.b + o.a; }
function writes3_top(o, v) { const x = o.b; const r = writes3_f1(o, v); return r + x; }
run('writes3', writes3_top, ["i","f","t","n","m"]);

function leaves1_f0(o, v) { o.e = v; try { if (v === 'y') { let s = 0; for (const x of three(3)) s += x; return s + [...three(1)].length; } if (v === 'e') return eval('v + o.a'); if (v === 'f') return new Function('a', 'return a + 1')(o.a); if (v === 'w') { const it = three(2); it.next(); return it.next().value; } } finally { o.c += 1; } return 3; }
function leaves1_f1(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = leaves1_f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
function leaves1_top(o, v) { const x = o.b; const r = leaves1_f1(o, v); return r + x; }
run('leaves1', leaves1_top, ["y","e","f","w"]);

function leaves2_f0(o, v) { o.e = v; try { if (v === 'y') { let s = 0; for (const x of three(3)) s += x; return s + [...three(1)].length; } if (v === 'e') return eval('v + o.a'); if (v === 'f') return new Function('a', 'return a + 1')(o.a); if (v === 'w') { const it = three(2); it.next(); return it.next().value; } } finally { o.c += 1; } return 3; }
function leaves2_f2(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = leaves2_f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
function leaves2_f1(o, v) { const b = o.b; const r = leaves2_f2(o, v); o.c += 1; return (r + b) * 2 + o.b; }
function leaves2_top(o, v) { const x = o.b; const r = leaves2_f1(o, v); return r + x; }
run('leaves2', leaves2_top, ["y","e","f","w"]);

function leaves3_f0(o, v) { o.e = v; try { if (v === 'y') { let s = 0; for (const x of three(3)) s += x; return s + [...three(1)].length; } if (v === 'e') return eval('v + o.a'); if (v === 'f') return new Function('a', 'return a + 1')(o.a); if (v === 'w') { const it = three(2); it.next(); return it.next().value; } } finally { o.c += 1; } return 3; }
function leaves3_f3(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = leaves3_f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
function leaves3_f2(o, v) { const b = o.b; const r = leaves3_f3(o, v); o.c += 1; return (r + b) * 2 + o.b; }
function leaves3_f1(o, v) { const r = leaves3_f2(o, v); const s = o.a; o.c += 1; o.a = s; return r + o.b + o.a; }
function leaves3_top(o, v) { const x = o.b; const r = leaves3_f1(o, v); return r + x; }
run('leaves3', leaves3_top, ["y","e","f","w"]);

function redefines1_f0(o, v) { o.e = v; try { if (v === 'r') { const back = (v, r) => { if (v === 'q') { redefines1_f1 = redefines1_first; redefines1_f1 = redefines1_inner; } return r; }; redefines1_f1 = (o, v) => back(v, -1); redefines1_f1 = (o, v) => back(v, -2); } } finally { o.c += 1; } return 3; }
let redefines1_f1 = function redefines1_f1(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = redefines1_f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; };
const redefines1_first = redefines1_f1, redefines1_inner = redefines1_f1;
function redefines1_top(o, v) { const x = o.b; const r = redefines1_f1(o, v); return r + x; }
run('redefines1', redefines1_top, ["r","q","r","q"]);

function redefines2_f0(o, v) { o.e = v; try { if (v === 'r') { const back = (v, r) => { if (v === 'q') { redefines2_f1 = redefines2_first; redefines2_f2 = redefines2_inner; } return r; }; redefines2_f1 = (o, v) => back(v, -1); redefines2_f2 = (o, v) => back(v, -2); } } finally { o.c += 1; } return 3; }
let redefines2_f2 = function redefines2_f2(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = redefines2_f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; };
let redefines2_f1 = function redefines2_f1(o, v) { const b = o.b; const r = redefines2_f2(o, v); o.c += 1; return (r + b) * 2 + o.b; };
const redefines2_first = redefines2_f1, redefines2_inner = redefines2_f2;
function redefines2_top(o, v) { const x = o.b; const r = redefines2_f1(o, v); return r + x; }
run('redefines2', redefines2_top, ["r","q","r","q"]);

function redefines3_f0(o, v) { o.e = v; try { if (v === 'r') { const back = (v, r) => { if (v === 'q') { redefines3_f1 = redefines3_first; redefines3_f3 = redefines3_inner; } return r; }; redefines3_f1 = (o, v) => back(v, -1); redefines3_f3 = (o, v) => back(v, -2); } } finally { o.c += 1; } return 3; }
let redefines3_f3 = function redefines3_f3(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = redefines3_f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; };
let redefines3_f2 = function redefines3_f2(o, v) { const b = o.b; const r = redefines3_f3(o, v); o.c += 1; return (r + b) * 2 + o.b; };
let redefines3_f1 = function redefines3_f1(o, v) { const r = redefines3_f2(o, v); const s = o.a; o.c += 1; o.a = s; return r + o.b + o.a; };
const redefines3_first = redefines3_f1, redefines3_inner = redefines3_f3;
function redefines3_top(o, v) { const x = o.b; const r = redefines3_f1(o, v); return r + x; }
run('redefines3', redefines3_top, ["r","q","r","q"]);

class M_throws1 {
  f0(o, v) { o.e = v; try { if (v === 't') throw new RangeError('odd ' + v); if (v === 'u') return v.x.y; } finally { o.c += 1; } return 3; }
  f1(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = this.f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
  top(o, v) { const x = o.b; const r = this.f1(o, v); return r + x; }
}
{ const m = new M_throws1(); run('throws1 method', (o, v) => m.top(o, v), ["t","u"]); }

class M_throws2 {
  f0(o, v) { o.e = v; try { if (v === 't') throw new RangeError('odd ' + v); if (v === 'u') return v.x.y; } finally { o.c += 1; } return 3; }
  f2(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = this.f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
  f1(o, v) { const b = o.b; const r = this.f2(o, v); o.c += 1; return (r + b) * 2 + o.b; }
  top(o, v) { const x = o.b; const r = this.f1(o, v); return r + x; }
}
{ const m = new M_throws2(); run('throws2 method', (o, v) => m.top(o, v), ["t","u"]); }

class M_throws3 {
  f0(o, v) { o.e = v; try { if (v === 't') throw new RangeError('odd ' + v); if (v === 'u') return v.x.y; } finally { o.c += 1; } return 3; }
  f3(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = this.f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
  f2(o, v) { const b = o.b; const r = this.f3(o, v); o.c += 1; return (r + b) * 2 + o.b; }
  f1(o, v) { const r = this.f2(o, v); const s = o.a; o.c += 1; o.a = s; return r + o.b + o.a; }
  top(o, v) { const x = o.b; const r = this.f1(o, v); return r + x; }
}
{ const m = new M_throws3(); run('throws3 method', (o, v) => m.top(o, v), ["t","u"]); }

class M_overflows1 {
  f0(o, v) { o.e = v; try { if (v === 'd') deep(0); } finally { o.c += 1; } return 3; }
  f1(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = this.f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
  top(o, v) { const x = o.b; const r = this.f1(o, v); return r + x; }
}
{ const m = new M_overflows1(); run('overflows1 method', (o, v) => m.top(o, v), ["d"]); }

class M_overflows2 {
  f0(o, v) { o.e = v; try { if (v === 'd') deep(0); } finally { o.c += 1; } return 3; }
  f2(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = this.f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
  f1(o, v) { const b = o.b; const r = this.f2(o, v); o.c += 1; return (r + b) * 2 + o.b; }
  top(o, v) { const x = o.b; const r = this.f1(o, v); return r + x; }
}
{ const m = new M_overflows2(); run('overflows2 method', (o, v) => m.top(o, v), ["d"]); }

class M_overflows3 {
  f0(o, v) { o.e = v; try { if (v === 'd') deep(0); } finally { o.c += 1; } return 3; }
  f3(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = this.f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
  f2(o, v) { const b = o.b; const r = this.f3(o, v); o.c += 1; return (r + b) * 2 + o.b; }
  f1(o, v) { const r = this.f2(o, v); const s = o.a; o.c += 1; o.a = s; return r + o.b + o.a; }
  top(o, v) { const x = o.b; const r = this.f1(o, v); return r + x; }
}
{ const m = new M_overflows3(); run('overflows3 method', (o, v) => m.top(o, v), ["d"]); }

class M_looks1 {
  f0(o, v) { o.e = v; try { if (v === 's') return where(new Error('here')); if (v === 'k') { const t = {}; Error.captureStackTrace(t); return where(t); } } finally { o.c += 1; } return 3; }
  f1(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = this.f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
  top(o, v) { const x = o.b; const r = this.f1(o, v); return r + x; }
}
{ const m = new M_looks1(); run('looks1 method', (o, v) => m.top(o, v), ["s","k"]); }

class M_looks2 {
  f0(o, v) { o.e = v; try { if (v === 's') return where(new Error('here')); if (v === 'k') { const t = {}; Error.captureStackTrace(t); return where(t); } } finally { o.c += 1; } return 3; }
  f2(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = this.f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
  f1(o, v) { const b = o.b; const r = this.f2(o, v); o.c += 1; return (r + b) * 2 + o.b; }
  top(o, v) { const x = o.b; const r = this.f1(o, v); return r + x; }
}
{ const m = new M_looks2(); run('looks2 method', (o, v) => m.top(o, v), ["s","k"]); }

class M_looks3 {
  f0(o, v) { o.e = v; try { if (v === 's') return where(new Error('here')); if (v === 'k') { const t = {}; Error.captureStackTrace(t); return where(t); } } finally { o.c += 1; } return 3; }
  f3(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = this.f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
  f2(o, v) { const b = o.b; const r = this.f3(o, v); o.c += 1; return (r + b) * 2 + o.b; }
  f1(o, v) { const r = this.f2(o, v); const s = o.a; o.c += 1; o.a = s; return r + o.b + o.a; }
  top(o, v) { const x = o.b; const r = this.f1(o, v); return r + x; }
}
{ const m = new M_looks3(); run('looks3 method', (o, v) => m.top(o, v), ["s","k"]); }

class M_collects1 {
  f0(o, v) { o.e = v; try { if (v === 'g') { gc(); churn(); gc(); churn(); return 5; } } finally { o.c += 1; } return 3; }
  f1(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = this.f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
  top(o, v) { const x = o.b; const r = this.f1(o, v); return r + x; }
}
{ const m = new M_collects1(); run('collects1 method', (o, v) => m.top(o, v), ["g"]); }

class M_collects2 {
  f0(o, v) { o.e = v; try { if (v === 'g') { gc(); churn(); gc(); churn(); return 5; } } finally { o.c += 1; } return 3; }
  f2(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = this.f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
  f1(o, v) { const b = o.b; const r = this.f2(o, v); o.c += 1; return (r + b) * 2 + o.b; }
  top(o, v) { const x = o.b; const r = this.f1(o, v); return r + x; }
}
{ const m = new M_collects2(); run('collects2 method', (o, v) => m.top(o, v), ["g"]); }

class M_collects3 {
  f0(o, v) { o.e = v; try { if (v === 'g') { gc(); churn(); gc(); churn(); return 5; } } finally { o.c += 1; } return 3; }
  f3(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = this.f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
  f2(o, v) { const b = o.b; const r = this.f3(o, v); o.c += 1; return (r + b) * 2 + o.b; }
  f1(o, v) { const r = this.f2(o, v); const s = o.a; o.c += 1; o.a = s; return r + o.b + o.a; }
  top(o, v) { const x = o.b; const r = this.f1(o, v); return r + x; }
}
{ const m = new M_collects3(); run('collects3 method', (o, v) => m.top(o, v), ["g"]); }

class M_writes1 {
  f0(o, v) { o.e = v; try { if (v === 'i') o.a = 100; if (v === 'f') o.a = o.b = 1.5; if (v === 't') { o.a = 'text'; o.b = null; } if (v === 'n') { delete o.b; o.z = 1; } if (v === 'm') { Object.defineProperty(o, 'a', { get() { o.c += 10; return 7; }, configurable: true, enumerable: true }); } } finally { o.c += 1; } return 3; }
  f1(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = this.f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
  top(o, v) { const x = o.b; const r = this.f1(o, v); return r + x; }
}
{ const m = new M_writes1(); run('writes1 method', (o, v) => m.top(o, v), ["i","f","t","n","m"]); }

class M_writes2 {
  f0(o, v) { o.e = v; try { if (v === 'i') o.a = 100; if (v === 'f') o.a = o.b = 1.5; if (v === 't') { o.a = 'text'; o.b = null; } if (v === 'n') { delete o.b; o.z = 1; } if (v === 'm') { Object.defineProperty(o, 'a', { get() { o.c += 10; return 7; }, configurable: true, enumerable: true }); } } finally { o.c += 1; } return 3; }
  f2(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = this.f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
  f1(o, v) { const b = o.b; const r = this.f2(o, v); o.c += 1; return (r + b) * 2 + o.b; }
  top(o, v) { const x = o.b; const r = this.f1(o, v); return r + x; }
}
{ const m = new M_writes2(); run('writes2 method', (o, v) => m.top(o, v), ["i","f","t","n","m"]); }

class M_writes3 {
  f0(o, v) { o.e = v; try { if (v === 'i') o.a = 100; if (v === 'f') o.a = o.b = 1.5; if (v === 't') { o.a = 'text'; o.b = null; } if (v === 'n') { delete o.b; o.z = 1; } if (v === 'm') { Object.defineProperty(o, 'a', { get() { o.c += 10; return 7; }, configurable: true, enumerable: true }); } } finally { o.c += 1; } return 3; }
  f3(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = this.f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
  f2(o, v) { const b = o.b; const r = this.f3(o, v); o.c += 1; return (r + b) * 2 + o.b; }
  f1(o, v) { const r = this.f2(o, v); const s = o.a; o.c += 1; o.a = s; return r + o.b + o.a; }
  top(o, v) { const x = o.b; const r = this.f1(o, v); return r + x; }
}
{ const m = new M_writes3(); run('writes3 method', (o, v) => m.top(o, v), ["i","f","t","n","m"]); }

class M_leaves1 {
  f0(o, v) { o.e = v; try { if (v === 'y') { let s = 0; for (const x of three(3)) s += x; return s + [...three(1)].length; } if (v === 'e') return eval('v + o.a'); if (v === 'f') return new Function('a', 'return a + 1')(o.a); if (v === 'w') { const it = three(2); it.next(); return it.next().value; } } finally { o.c += 1; } return 3; }
  f1(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = this.f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
  top(o, v) { const x = o.b; const r = this.f1(o, v); return r + x; }
}
{ const m = new M_leaves1(); run('leaves1 method', (o, v) => m.top(o, v), ["y","e","f","w"]); }

class M_leaves2 {
  f0(o, v) { o.e = v; try { if (v === 'y') { let s = 0; for (const x of three(3)) s += x; return s + [...three(1)].length; } if (v === 'e') return eval('v + o.a'); if (v === 'f') return new Function('a', 'return a + 1')(o.a); if (v === 'w') { const it = three(2); it.next(); return it.next().value; } } finally { o.c += 1; } return 3; }
  f2(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = this.f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
  f1(o, v) { const b = o.b; const r = this.f2(o, v); o.c += 1; return (r + b) * 2 + o.b; }
  top(o, v) { const x = o.b; const r = this.f1(o, v); return r + x; }
}
{ const m = new M_leaves2(); run('leaves2 method', (o, v) => m.top(o, v), ["y","e","f","w"]); }

class M_leaves3 {
  f0(o, v) { o.e = v; try { if (v === 'y') { let s = 0; for (const x of three(3)) s += x; return s + [...three(1)].length; } if (v === 'e') return eval('v + o.a'); if (v === 'f') return new Function('a', 'return a + 1')(o.a); if (v === 'w') { const it = three(2); it.next(); return it.next().value; } } finally { o.c += 1; } return 3; }
  f3(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = this.f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
  f2(o, v) { const b = o.b; const r = this.f3(o, v); o.c += 1; return (r + b) * 2 + o.b; }
  f1(o, v) { const r = this.f2(o, v); const s = o.a; o.c += 1; o.a = s; return r + o.b + o.a; }
  top(o, v) { const x = o.b; const r = this.f1(o, v); return r + x; }
}
{ const m = new M_leaves3(); run('leaves3 method', (o, v) => m.top(o, v), ["y","e","f","w"]); }

class M_redefines1 {
  f0(o, v) { o.e = v; try { if (v === 'r') { const P = M_redefines1.prototype, back = (v, r) => { if (v === 'q') { P.f1 = M_redefines1.first; P.f1 = M_redefines1.inner; } return r; }; P.f1 = function (o, v) { return back(v, -1); }; P.f1 = function (o, v) { return back(v, -2); }; } } finally { o.c += 1; } return 3; }
  f1(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = this.f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
  top(o, v) { const x = o.b; const r = this.f1(o, v); return r + x; }
}
M_redefines1.first = M_redefines1.prototype.f1; M_redefines1.inner = M_redefines1.prototype.f1;
{ const m = new M_redefines1(); run('redefines1 method', (o, v) => m.top(o, v), ["r","q","r","q"]); }

class M_redefines2 {
  f0(o, v) { o.e = v; try { if (v === 'r') { const P = M_redefines2.prototype, back = (v, r) => { if (v === 'q') { P.f1 = M_redefines2.first; P.f2 = M_redefines2.inner; } return r; }; P.f1 = function (o, v) { return back(v, -1); }; P.f2 = function (o, v) { return back(v, -2); }; } } finally { o.c += 1; } return 3; }
  f2(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = this.f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
  f1(o, v) { const b = o.b; const r = this.f2(o, v); o.c += 1; return (r + b) * 2 + o.b; }
  top(o, v) { const x = o.b; const r = this.f1(o, v); return r + x; }
}
M_redefines2.first = M_redefines2.prototype.f1; M_redefines2.inner = M_redefines2.prototype.f2;
{ const m = new M_redefines2(); run('redefines2 method', (o, v) => m.top(o, v), ["r","q","r","q"]); }

class M_redefines3 {
  f0(o, v) { o.e = v; try { if (v === 'r') { const P = M_redefines3.prototype, back = (v, r) => { if (v === 'q') { P.f1 = M_redefines3.first; P.f3 = M_redefines3.inner; } return r; }; P.f1 = function (o, v) { return back(v, -1); }; P.f3 = function (o, v) { return back(v, -2); }; } } finally { o.c += 1; } return 3; }
  f3(o, v) { const b = o.b, d = o.d; o.d = null; o.a = o.a + 1; const r = this.f0(o, v); o.d = d; if (d.text !== 'held') say('lost'); return r + o.a + o.c; }
  f2(o, v) { const b = o.b; const r = this.f3(o, v); o.c += 1; return (r + b) * 2 + o.b; }
  f1(o, v) { const r = this.f2(o, v); const s = o.a; o.c += 1; o.a = s; return r + o.b + o.a; }
  top(o, v) { const x = o.b; const r = this.f1(o, v); return r + x; }
}
M_redefines3.first = M_redefines3.prototype.f1; M_redefines3.inner = M_redefines3.prototype.f3;
{ const m = new M_redefines3(); run('redefines3 method', (o, v) => m.top(o, v), ["r","q","r","q"]); }

// Calls of the runtime's, and of several functions, from inside.
const list = []; let text = 'abc\u{1F600}d';
const adds = (o, v) => { const n = list.push(v); if (n > 50) list.length = 0; return n + list.length; };
run('push', (o, v) => adds(o, v) + o.a, ["x", 1.5, null]);
const unit = (s, i) => s.charCodeAt(i) + s.length;
run('unit', (o, v) => unit(text, v) + o.a, [9, -1, 1.5, "1", undefined, 4]);
run('unit of others', (o, v) => unit(v === 'n' ? null : v === 'a' ? [1] : v === 'o' ? { charCodeAt: i => 'mine' + i, length: 2 } : text, 1) + o.a, ['n', 'a', 'o', 3]);
const json = (o, v) => { o.c += 1; const r = JSON.stringify(v); o.c += 1; return r + o.c; };
run('json', function top(o, v) { return json(o, v); }, [{ toJSON() { return 'mine'; } }, { toJSON() { throw new TypeError('no'); } }, 5n, undefined]);
const find = (o, v) => { o.c += 1; const r = [3, 2, 1, 0].findIndex(x => { if (x === v) return true; if (v === 'z' && x === 1) throw new Error('found'); return false; }); o.c += 1; return r + o.c; };
run('findIndex', (o, v) => find(o, v) + o.a, ['z', 7]);
const some = [(o, v) => v + 1, (o, v) => v + 2, (o, v) => { o.c += 1; return v; }, Math.max, String, (o, v, w = 4) => w, class Not { }];
const pick = (o, v, g) => { o.c += 1; const r = g(o, v); o.c += 1; return r + '' + o.c; };
run('several', (o, v) => pick(o, v, some[v === 's' ? 4 : v === 'n' ? 6 : v === 'm' ? 3 : v === 'u' ? 7 : v & 1]), ['s', 'n', 'm', 'u', 2, 5]);
// Closures of one function, each called from the same place.
const counter = step => { let at = 0; return function () { try { at += step; } finally { } return at; }; };
const counters = [1, 10, 100].map(counter);
const tick = (o, k) => { o.c += 1; const r = counters[k](); return r + o.c; };
run('closures', (o, v) => tick(o, v === 3 ? 0 : v), [0, 1, 2, 5]);
// Fewer arguments and more, and one that counts them.
function counts(a, b, c) { try { return arguments.length * 100 + (c === undefined ? 1 : c); } finally { } }
const less = (o, v) => { o.c += 1; return counts(v) + counts(v, 1, 2, 3, 4) + counts() + o.c; };
run('arguments', (o, v) => less(o, v), ['x', undefined]);
// A method by a name that is worked out, on what is no object too, where `this` is made one.
const kind = function (o) { try { o.c += 1; } finally { } return typeof this; }, seen = function (o) { return typeof this + kind(o); };
const named = { kind, seen }; String.prototype.seen = seen; Number.prototype.seen = seen; Number.prototype.kind = kind;
const names = ['kind', 'seen'];
const by = (o, v, k) => { o.c += 1; const r = v[names[k]](o); return r + o.c; };
run('by name', function top(o, v) { return by(o, typeof v === 'number' && v >= 0 ? named : v, 1) + by(o, v === -1 ? 5 : named, 0); }, ['text', -1, null, { seen: 5 }, { seen: String }]);
// Two ways to one place, of which one made a call; and a function that returns from many.
const ways = (o, v) => { let r = 0; if (v === 1) r = counts(v); else if (v === 2) { o.c += 1; r = o.a; } else if (v === 'x') return counts(v, v) + o.c; r += o.b; if (v > 2) return r; return r + counts(r, r, r) + o.c; };
const around = (o, v) => { const a = ways(o, v), b = ways(o, a & 3); return a + b * 2 + ways(o, 1); };
run('ways', (o, v) => around(o, v) + o.c, ['x', 1.5, -1, null]);
// Itself, through another.
const even = (o, n) => n === 0 ? o.a : odd(o, n - 1), odd = (o, n) => { o.c += 1; return n === 0 ? -o.a : even(o, n - 1); };
run('each other', (o, v) => even(o, v === 'big' ? 1000 : v) + o.c, ['big', 2.5 - .5, 7]);
// From far down, where the stack ends in any of them: what was begun is as far as it says.
function end(o) { try { o.c += 1; } finally { } return 1; }
const inner = o => { o.e += 1; const r = end(o); o.e -= 1; return r; }, outer = o => { o.a += 1; const r = inner(o); o.a -= 1; return r; };
function down(o, n) { const r = outer(o); return n === 0 ? r : down(o, n - 1) + r; }
{ const o = fresh(); for (let i = 0; i < 3000; i++) down(o, 20);
  Object.assign(o, fresh()); say('down', down(o, 50), o);
  for (let i = 0; i < 3; i++) { Object.assign(o, fresh()); try { down(o, 1e9); } catch (e) { say('down', e.constructor.name, o.a - 1 >= o.e, o.e <= 1, o.c > 1000); } Object.assign(o, fresh()); say('down', down(o, 50), o); } }
// In a generator and an async function, whose stacks are their own.
const inYield = function* (o) { for (let i = 0; i < 300; i++) yield outer(o) + o.a; };
{ const o = fresh(); let s = 0; for (let i = 0; i < 50; i++) for (const x of inYield(o)) s += x; say('generator', s, o); }
(async () => { const o = fresh(); let s = 0; for (let i = 0; i < 3000; i++) { s += outer(o); if (i % 100 === 0) await null; } say('async', s, o); console.log(out.join('\n')); })();
