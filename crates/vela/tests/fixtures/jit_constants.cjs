// Variables that nothing writes again are built into code; here are those that only look so.
const rounds = +process.argv[2] || 2, times = +process.argv[3] || 400;
const out = [];
function say(name, run) { const all = []; for (let r = 0; r < rounds; r++) { let v; try { v = run(r) } catch (e) { v = e.constructor.name + ' ' + e.message } all.push(typeof v === 'object' ? JSON.stringify(v) : String(v)) } out.push(name + ': ' + [...new Set(all)].join(' | ')) }
const hot = (f, n = times * 20) => { let s = 0; for (let i = 0; i < n; i++) s = (s + f(i)) % 1000003; return s };

// One that is never written, a function and a number, through closures of several makers.
say('never', () => { const kn = 3; const add = (a, b) => a + b * kn; function call(i) { return add(i, kn) } return hot(call) });
// Each closure has its own, and the code is for one of them.
say('makers', () => { function make(km) { const by = km * 2; const f = x => x + by; return i => f(i) + by } const a = make(1), b = make(5), c = make(0.5); return [hot(a), hot(b), hot(c), hot(i => a(i) + b(i) + c(i)), hot(a)] });
// A `var` is undefined, then has its value; code is made before and after.
say('late var', () => { let seen = ''; function get(i) { return late === undefined ? 1 : late + i } seen += hot(get); var late = 7; seen += ' ' + hot(get); return seen });
say('var branch', r => { function get(i) { return br ? br.n + i : i } const a = hot(get); if (r % 2 === 0) { var br = { n: 5 } } return [a, hot(get)] });
say('var twice', () => { function get(i) { return tw + i } var tw = 1; const a = hot(get); var tw = 2; return [a, hot(get)] });
say('var loop', () => { const all = []; function get(i) { return lo + i } for (let k = 1; k < 4; k++) { var lo = k * 10; all.push(hot(get)) } return all });
say('var label', () => { const all = []; function get(i) { return la + i } let k = 0; again: do { k++; { var la = k } all.push(hot(get)); if (k < 3) continue again } while (k < 3); return all });
say('var for', () => { const all = []; function get(i) { return fo.length + i } for (var fo of ['a', 'bb', 'ccc']) all.push(hot(get)); return all });
say('var in', () => { const all = []; function get(i) { return fi.length + i } for (var fi in { a: 1, bb: 2 }) all.push(hot(get)); return all });
say('var case', () => { const all = []; function get(i) { return ca + i } for (const k of [1, 2]) switch (k) { case 1: var ca = 1; default: all.push(hot(get)) } return all });
// A function declared again, and one that a `var` takes the place of.
say('again', () => { function f() { return 1 } function g(i) { return f() + i } const a = hot(g); function f() { return 2 } return [a, hot(g)] });
say('var over function', () => { function f() { return 1 } function g(i) { return f() + i } const a = hot(g); var f = () => 3; return [a, hot(g)] });
say('block function', r => { const g = i => (typeof f === 'function' ? f() : 0) + i; const a = hot(g); if (r % 2 === 0) { function f() { return 4 } } return [a, hot(g)] });
// Written by the code itself while it runs, in what it calls, and from another closure.
say('self', () => { let n = 1; function f(i) { const a = n; if (i === 3000) n = 100; return a + n } return hot(f) });
say('callee', () => { let n = 1, op = (a, b) => a + b; const other = i => { if (i === 3000) { n = 50; op = (a, b) => a - b } return 0 }; function f(i) { const a = op(i, n); other(i); return a * 2 + op(i, n) } return hot(f) });
say('closure', () => { let op = a => a; const get = i => op(i) + 1; const a = hot(get); [x => x * 2, x => x * 3].forEach(f => { op = f }); return [a, hot(get)] });
say('pattern', () => { let op = a => a, k = 1; const get = i => op(i) + k; const a = hot(get); ({ op, k = 4 } = { op: x => x * 5 }); return [a, hot(get)] });
// Before it has a value.
say('unset', () => { const get = i => later + i; let errors = 0; for (let i = 0; i < times; i++) try { get(i) } catch (e) { errors += e instanceof ReferenceError } const later = 11; return [errors, hot(get)] });
say('recursive unset', () => { const all = []; function enter(d) { const get = i => own + i; if (d) enter(d - 1); try { get(0) } catch (e) { all.push(e.name) } const own = d * 10; all.push(hot(get)) } enter(3); return all });
// Code that text has, and `with`.
say('eval', () => { var n = 1; const op = a => a; const get = i => op(i) + n; const a = hot(get); eval('n = 30'); return [a, hot(get)] });
say('eval inside', () => { var n = 1; const get = i => n + i; const set = text => eval(text); const a = hot(get); set('n = 8'); return [a, hot(get)] });
say('with', () => { var n = 1; const get = i => n + i; const a = hot(get); with ({ n: 0 }) { n = 5 } const b = hot(get); with ({}) { n = 6 } return [a, b, hot(get)] });
// Parameters: a default, and `arguments`.
say('default', () => { function make(k = 4) { return i => i + k } return [hot(make()), hot(make(undefined)), hot(make(9))] });
say('arguments', () => { function f(k) { const get = i => k + i; const a = hot(get); arguments[0] = 20; return [a, hot(get)] } return f(1) });
say('default sees', () => { function f(g = i => later + i, later = 2) { const a = hot(g); later = 3; return [a, hot(g)] } return f() });
// A generator's and an async function's, which wait between.
say('generator', () => { function* g() { var ge = 1; const get = i => ge + i; yield hot(get); const w = { n: 2 }; const more = i => w.n + get(i); yield hot(more); w.n = 6; yield hot(more); while (true) { const each = Math.random() < 2 ? 3 : 4; yield hot(i => each + i) } } const it = g(); return [it.next().value, it.next().value, it.next().value, it.next().value, it.next().value] });
// The names of a class, a function expression and a caught value.
say('names', () => { class A { static n = 2; static of(i) { return A.n + i } } const f = function own(i) { return i > 2 ? own(i - 3) + 1 : 0 }; let caught; try { throw { n: 3 } } catch (e) { caught = i => e.n + i } return [hot(A.of), hot(i => f(i % 30)), hot(caught)] });
say('class again', () => { class A { static v() { return 1 } } const get = i => A.v() + i; const a = hot(get); A = { v: () => 2 }; return [a, hot(get)] });
// One of a name that another function's is written by, and one whose name an inner scope writes to.
say('same name', () => { function one() { let token = 1; const get = i => token + i; const a = hot(get); token = 9; return [a, hot(get)] } function other() { var token = { n: 4 }; const get = i => token.n + i; return hot(get) } return [one(), other(), one()] });
say('inner', () => { const box = { n: 1 }; const get = i => box.n + i; const a = hot(get); { let box = 1; box = 2; out.length += box - 2 } const more = (box = { n: 7 }) => { box = { n: box.n + 1 }; return hot(i => box.n + i) }; return [a, more(), hot(get)] });
say('caught var', () => { const all = []; try { throw { n: 1 } } catch (err) { const get = i => err.n + i; all.push(hot(get)); var err = { n: 9 }; all.push(hot(get)) } return all });
say('default writes', () => { let made = a => a; const get = i => made(i); const a = hot(get); function f(x = (made = b => b * 2)) { var made = 3; return made } f(); return [a, hot(get)] });
// Loops that a running function comes in by, for two closures of it.
say('loops', () => { function make(k) { const by = { n: k }; const add = (a, b) => a + b.n; return n => { let s = 0; for (let i = 0; i < n; i++) { s = add(s, by) % 1000003 } return s } } const a = make(1), b = make(7); return [a(times * 50), b(times * 50), a(times * 50), b(5)] });
// What is called throws, and the trace is the same.
say('trace', () => { const bad = i => { if (i === 2500) throw new Error('at ' + i); return i }; function f(i) { return bad(i) + 1 } try { hot(f) } catch (e) { return e.stack.split('\n').slice(0, 3).map(l => l.trim().replace(/\(.*[\\/]/, '(')) } });
// Many closures of one function, made and let go of, so that places are used again.
say('collected', () => { let s = 0; for (let r = 0; r < 200; r++) { const own = { n: r }; const kc = r; const get = i => own.n + kc + i; for (let i = 0; i < times; i++) s = (s + get(i)) % 1000003; new Array(1000).fill(0).map(i => () => i) } return s });
console.log(out.join('\n'));
