// Functions that write, done where they are called: what they were taken to do stops holding in the
// middle of them, after they have changed something. Nothing may happen twice or be lost.
const show = v => Object.is(v, -0) ? '-0' : typeof v === 'object' && v !== null ? JSON.stringify(v) : String(v);
const say = (name, ...all) => console.log(name, all.map(show).join(' '));
// Of the innermost two, or three: further out there are arrows that V8 names and Vela does not.
const where = (e, frames = 2) => e.stack.split('\n').slice(1, 1 + frames).map(line => line.trim().replace(/\(.*[\\/]/, '(').replace(/at .*[\\/]/, 'at ')).join(' | ');
// Calls `f` often with what `usual` gives, then with each of `odd`, and often again.
function run(name, f, usual, ...odd) {
  let last;
  const often = n => { for (let i = 0; i < n; i++) last = f(...usual(i)); };
  const once = args => { try { say(name, f(...args()), ...args()); } catch (e) { say(name, e.constructor.name + ': ' + e.message, where(e)); } };
  often(4000); say(name, last);
  for (const args of odd) { once(args); once(args); often(200); say(name, last); once(args); }
  often(4000); say(name, last);
  for (const args of odd) once(args);
}

let conversions = 0;
const counted = { valueOf() { conversions++; return 5; }, toString() { conversions++; return 'c'; } };
class C {
  constructor() { this.n = 0; this.x = 0; this.y = 0; this.big = 1; this.other = null; }
  set(v) { this.n = this.n + 1; this.x = v; this.y = this.x * 2; return this.y; }
  add(v) { this.n++; this.x = v; return this.big + v; }
  read(o) { this.n++; return o.k + this.n; }
  deep(o) { this.x++; const r = this.read(o); this.y++; return r + this.y; }
  deeper(o) { this.big++; const r = this.deep(o); this.other = o; return r; }
  through(o) { const r = this.read(o); this.y = r; return r + o.k; }
}
const c = new C(), k = { k: 1 };
const state = () => [c.n, c.x, c.y, c.big, conversions];
function with_(f) { return function wrapped(v) { return [f(v), ...state()]; }; }
const i7 = i => [i & 7];
const values = [1.5, 2147483647, -0, 'a', counted, undefined, null, 10n].map(v => () => [v]);
run('set', with_(v => c.set(v)), i7, ...values);
c.n = 0; c.x = 0; c.y = 0;
run('add', with_(v => c.add(v)), i7, ...values);
c.n = 0; c.x = 0; c.y = 0; c.big = 2147483000;
run('add big', with_(v => c.add(v)), i7, () => [1000], () => [.5]);
c.big = 1; c.n = 0; c.x = 0; c.y = 0;
const objects = [{ z: 0, k: 2 }, { k: 2147483647 }, { k: 's' }, { k: counted }, {}, null, undefined, 3, 'str', { get k() { c.n += 100; return c.n; } }].map(v => () => [v]);
const usual = () => [k];
run('read', with_(o => c.read(o)), usual, ...objects);
c.n = 0; c.x = 0; c.y = 0;
run('deep', with_(o => c.deep(o)), usual, ...objects);
c.n = 0; c.x = 0; c.y = 0; c.big = 1;
run('deeper', with_(o => c.deeper(o)), usual, ...objects);
c.n = 0; c.y = 0;
run('through', with_(o => c.through(o)), usual, ...objects);

// The written object is another: frozen, with a setter, a proxy, without the property.
const put = (o, v) => { o.a = v; o.b = o.a; return o.b; };
const store = (o, v) => { const r = put(o, v); o.c = r; return [o.a, o.b, o.c]; };
const plain = { a: 0, b: 0, c: 0 };
let sets = 0;
const proxied = new Proxy({ a: 0, b: 0, c: 0 }, { set(t, key, v) { sets++; t[key] = v; return true; } });
run('store', (o, v) => [store(o, v), sets], i => [plain, i & 3], () => [{ c: 0, b: 0, a: 0 }, 1], () => [{ a: 0 }, 2], () => [Object.freeze({ a: 7, b: 8, c: 9 }), 3],
  () => [{ a: 0, set b(v) { this.seen = v; }, get b() { return -1; }, c: 0 }, 4], () => [proxied, 5], () => [{ a: 0, b: Object.freeze, c: 0 }, 6], () => [null, 1]);
const frozen = (o, v) => { 'use strict'; const inner = (o, v) => { o.a = v; o.b = v; return v; }; return inner(o, v); };
run('strict', (o, v) => [frozen(o, v), o.a, o.b], i => [plain, i & 3], () => [Object.defineProperty({ a: 0, b: 0 }, 'b', { writable: false }), 9]);

// Elements.
class Stack {
  constructor() { this.items = [0, 0, 0, 0, 0, 0, 0, 0]; this.at = 0; this.pushes = 0; }
  push(v) { this.pushes++; this.items[this.at] = v; this.at = (this.at + 1) & 7; return this.items.length; }
  top(k) { this.pushes++; const v = this.items[k]; this.at = (this.at + 1) & 7; return v.x; }
}
const s = new Stack();
run('push', v => [s.push(v), s.at, s.pushes, s.items[(s.at + 7) & 7]], i7, () => ['a'], () => [1.5]);
for (const items of [new Float64Array(8), { length: 8 }, [], [0], 'abcdefgh', null]) {
  s.items = items; s.at = 0; s.pushes = 0;
  try { say('push into', s.push(3), s.push(4), s.at, s.pushes, s.items); } catch (e) { say('push into', e.constructor.name, s.pushes, s.at, where(e)); }
}
s.items = [k, k, k, k]; s.at = 0; s.pushes = 0;
run('top', function popped(v) { return [s.top(v), s.at, s.pushes]; }, i => [i & 3], () => [9], () => ['length'], () => [-1]);

// A module variable, and calls in a row of which a later one cannot go on.
let total = 0;
const bump = v => { total = total + v; return total; };
const twice = (a, b) => { const x = bump(a); const y = bump(b); return x + y; };
run('global', (a, b) => [twice(a, b), total], i => [i & 1, 1], () => [1, 'x'], () => [.5, .5], () => [2147483647, 1], () => [counted, 1]);

// Another function, or another method, than before: after the caller's callee has written.
const one = { f(o) { o.n++; return 1; } }, two = { f(o) { o.n += 2; return 2; } };
const call = (o, t) => { o.n++; return t.f(o) + o.n; };
const outer = (o, t) => { o.m++; return call(o, t) + o.m; };
const m = { n: 0, m: 0 };
run('callee', (t) => [outer(m, t), m.n, m.m], () => [one], () => [two], () => [{ f: null }], () => [{ f: o => 'arrow' }], () => [{}]);

// An error inside, with the calls around it in the trace.
function third(o) { return o.a.b; }
function second(c, o) { c.n++; return third(o); }
function first(c, o) { c.n++; const r = second(c, o); c.n++; return r; }
const t = { n: 0 };
run('trace', o => { try { return [first(t, o), t.n]; } catch (e) { return [where(e, 3), t.n]; } }, () => [{ a: { b: 1 } }], () => [{}], () => [{ a: null }], () => [null]);
// The same with code that is certainly hot, and each function's its own.
let counter = 0;
class S1 {
  add(v) { this.n = this.n + 1; return v + v; }
  outer(v) { this.n++; return this.add(v) + this.n; }
}
{
  const o = Object.assign(new S1(), { n: 0 });
  let last;
  for (let i = 0; i < 900000; i++) last = o.outer(i & 7);
  say('s1', last, o.n, conversions);
  for (const v of [2147483647, 1.5, 'a', counted]) {
    try { say('s1', o.outer(v), o.n, conversions); } catch (e) { say('s1', e.constructor.name, where(e, 3), o.n, conversions); }
    for (let i = 0; i < 300000; i++) last = o.outer(i & 7);
    say('s1', last, o.n, conversions);
  }
}
class S2 {
  add(s) { this.n++; return s.k + this.n; }
  outer(s) { this.n++; const r = this.add(s); this.n++; return r; }
}
{
  const o = Object.assign(new S2(), { n: 0, a: { k: 1 } });
  let last;
  for (let i = 0; i < 900000; i++) last = o.outer(o.a);
  say('s2', last, o.n);
  for (const v of [{ z: 1, k: 2 }, { k: 's' }, {}, { get k() { o.n += 100; return 1; } }, null]) {
    try { say('s2', o.outer(v), o.n); } catch (e) { say('s2', e.constructor.name, where(e, 3), o.n); }
    for (let i = 0; i < 300000; i++) last = o.outer(o.a);
    say('s2', last, o.n);
  }
}
class S3 {
  third(v) { this.n++; const r = v * 3; this.n++; return r; }
  second(v) { this.m++; const r = this.third(v); this.m++; return r + 1; }
  outer(v) { this.l++; const r = this.second(v); this.l++; return r + this.n + this.m + this.l; }
}
{
  const o = Object.assign(new S3(), { n: 0, m: 0, l: 0 });
  let last;
  for (let i = 0; i < 900000; i++) last = o.outer(i & 7);
  say('s3', last, o.n, o.m, o.l, conversions);
  for (const v of [2147483647, .5, '2', counted, 3n]) {
    try { say('s3', o.outer(v), o.n, o.m, o.l, conversions); } catch (e) { say('s3', e.constructor.name, where(e, 3), o.n, o.m, o.l, conversions); }
    for (let i = 0; i < 300000; i++) last = o.outer(i & 7);
    say('s3', last, o.n, o.m, o.l, conversions);
  }
}
class S4 {
  third(s) { this.n++; return s.a.b; }
  second(s) { this.n++; return this.third(s); }
  outer(s) { this.n++; const r = this.second(s); this.n++; return r; }
}
{
  const o = Object.assign(new S4(), { n: 0, a: { a: { b: 1 } } });
  let last;
  for (let i = 0; i < 900000; i++) last = o.outer(o.a);
  say('s4', last, o.n);
  for (const v of [{}, { a: null }, null, { a: { c: 0, b: 'x' } }]) {
    try { say('s4', o.outer(v), o.n); } catch (e) { say('s4', e.constructor.name, where(e, 3), o.n); }
    for (let i = 0; i < 300000; i++) last = o.outer(o.a);
    say('s4', last, o.n);
  }
}
class S5 {
  second(t) { this.n++; return t.f(this) + this.n; }
  outer(t) { this.n++; return this.second(t) + this.n; }
}
{
  const o = Object.assign(new S5(), { n: 0, f: { f(o) { o.n++; return 1; } } });
  let last;
  for (let i = 0; i < 900000; i++) last = o.outer(o.f);
  say('s5', last, o.n);
  for (const v of [{ f(o) { o.n += 2; return 2; } }, { f: o => 'arrow' }, { f: null }, {}]) {
    try { say('s5', o.outer(v), o.n); } catch (e) { say('s5', e.constructor.name, where(e, 3), o.n); }
    for (let i = 0; i < 300000; i++) last = o.outer(o.f);
    say('s5', last, o.n);
  }
}
class S6 {
  second(k) { this.n++; const v = this.items[k]; this.items[this.n & 3] = v; this.n++; return v; }
  outer(k) { const r = this.second(k); this.n++; return r; }
}
{
  const o = Object.assign(new S6(), { n: 0, items: [1, 2, 3, 4] });
  let last;
  for (let i = 0; i < 900000; i++) last = o.outer(i & 3);
  say('s6', last, o.n, o.items);
  for (const v of [9, 'length', -1, 1.5]) {
    try { say('s6', o.outer(v), o.n, o.items); } catch (e) { say('s6', e.constructor.name, where(e, 3), o.n, o.items); }
    for (let i = 0; i < 300000; i++) last = o.outer(i & 3);
    say('s6', last, o.n, o.items);
  }
}
class S7 {
  second(v) { counter = counter + 1; this.n = counter; return v; }
  outer(v) { const r = this.second(v); return this.second(r); }
}
{
  const o = Object.assign(new S7(), { n: 0 });
  let last;
  for (let i = 0; i < 900000; i++) last = o.outer(i & 7);
  say('s7', last, o.n, counter);
  for (const v of [1.5, 'a', true, null]) {
    try { say('s7', o.outer(v), o.n, counter); } catch (e) { say('s7', e.constructor.name, where(e, 3), o.n, counter); }
    for (let i = 0; i < 300000; i++) last = o.outer(i & 7);
    say('s7', last, o.n, counter);
  }
}
class S8 {
  put(t, v) { this.n++; t.x = v; return t.x; }
  outer(t) { this.n++; return this.put(t, this.n) + this.n; }
}
{
  const o = Object.assign(new S8(), { n: 0, own: { n: 0, x: 0 } });
  let last;
  for (let i = 0; i < 900000; i++) last = o.outer(o.own);
  say('s8', last, o.n);
  for (const v of [Object.freeze({ n: 0, x: 5 }), { x: 0, n: 0 }, { set x(v) { o.n += 10; }, get x() { return 7; } }, {}, null]) {
    try { say('s8', o.outer(v), o.n); } catch (e) { say('s8', e.constructor.name, where(e, 3), o.n); }
    for (let i = 0; i < 300000; i++) last = o.outer(o.own);
    say('s8', last, o.n);
  }
}

// With what the functions are called on.
const obj = { v: 1, w: 0, get2() { this.w++; return this.v; }, both(o) { this.w++; const a = o.get2(); this.w++; return a + this.v + o.v; } };
run('this', o => [obj.both(o), obj.w, o.w], () => [obj], () => [{ v: 'o', w: 0, get2: obj.get2 }], () => [{ v: 2, w: 0, get2() { return this.v + 1; } }]);

// Functions of Math, done in registers: with what is no number, and after one is another.
const formulas = {
  k: 2,
  len(x, y) { this.k++; return Math.sqrt(x * x + y * y) + this.k; },
  ends(x, y) { this.k++; const lo = Math.min(x, y), hi = Math.max(x, y); return [lo, hi, this.k]; },
  round(x) { this.k++; return [Math.floor(x), Math.ceil(x), Math.trunc(x), Math.abs(x), Math.fround(x), this.k]; },
  ints(x, y) { this.k++; return [Math.imul(x, y), Math.clz32(x), this.k]; },
};
const plainly = (x, y) => { let s = []; for (let j = 0; j < 2; j++) s.push(Math.max(x, y), Math.floor(x / 3), Math.sqrt(y)); return s; };
const numbers = [[1.5, -2], [-0, 0], [0, -0], [NaN, 1], [1, NaN], [-Infinity, Infinity], [2147483647.5, -2147483648.5], [4294967296, 3], [counted, 2], [2, counted], ['9', 1], [true, null], [undefined, 4]].map(all => () => all);
const small = i => [i & 7, (i & 3) + 1];
for (const name of ['len', 'ends', 'round', 'ints']) {
  formulas.k = 0; conversions = 0;
  run('math ' + name, function done(x, y) { return [formulas[name](x, y), conversions]; }, small, ...numbers);
}
run('math plain', function done(x, y) { return [plainly(x, y), conversions]; }, small, ...numbers);
for (const name of ['sqrt', 'max', 'floor']) {
  const original = Math[name];
  let seen = 0;
  const outerly = i => [formulas.len(i & 7, 1), formulas.ends(i & 7, 3), formulas.round(i & 7), plainly(i & 7, 4)];
  formulas.k = 0;
  let last;
  for (let i = 0; i < 30000; i++) last = outerly(i);
  say('before', name, last, formulas.k);
  Math[name] = function (a, b) { seen++; return original(a, b) + 1000; };
  for (let i = 0; i < 30000; i++) last = outerly(i);
  say('after', name, last, formulas.k, seen);
  Math[name] = original;
  for (let i = 0; i < 30000; i++) last = outerly(i);
  say('back', name, last, formulas.k, seen);
}

// Functions that close over variables, done where they are called: each closure has its own.
function counterFrom(start, o) {
  let total = start, steps = 0;
  const add = v => { total = total + v; steps++; return total; };
  const both = v => { const a = add(v); o.seen++; return a + add(o.k) + steps; };
  return { add, both, get: () => [total, steps] };
}
const held = { seen: 0, k: 1 };
const a1 = counterFrom(0, held), a2 = counterFrom(1000000, held);
const drive = c => function driven(v) { return [c.both(v), c.get(), held.seen]; };
for (const [name, c] of [['one', a1], ['two', a2]]) {
  run('closure ' + name, drive(c), i => [i & 7], () => [1.5], () => ['a'], () => [2147483647], () => [counted], () => [null], () => [1n]);
}
let which = a1;
const either = function eithered(v) { return [which.both(v), which.get()]; };
let lastOne;
for (let i = 0; i < 30000; i++) lastOne = either(i & 3);
say('either', lastOne);
for (const c of [a2, a1, a2]) { which = c; for (let i = 0; i < 1000; i++) lastOne = either(i & 3); say('either', lastOne); }
// One that reads what is not there yet.
const peek = () => later + 1;
const early = function early(n) { try { return peek() + n; } catch (e) { return e.constructor.name + ': ' + e.message; } };
for (let i = 0; i < 100; i++) say.length, early(i);
say('early', early(0));
let later = 5;
for (let i = 0; i < 30000; i++) lastOne = early(i & 3);
say('early', lastOne);

// A branch that no call took when the callee was put in its caller.
const list = { seen: 0, head: null, add(p) { this.seen++; if (this.head === null) { this.head = p; } else { p.link = this.head.link; this.head = p.tail.end; } return this.seen; } };
const queue = (p) => { const r = list.add(p); return r + list.seen; };
const item = { link: null }, other = { link: 1 };
const q = function queued(p) { try { return [queue(p), list.seen, p.link]; } catch (e) { return [where(e, 2), list.seen]; } };
list.head = null;
run('cold', p => { list.head = null; return q(p); }, () => [item]);
list.head = other;
for (const p of [{ tail: { end: other } }, { tail: null }, {}, null]) say('cold', q(p));
list.head = null;
for (let i = 0; i < 30000; i++) { list.head = null; q(item); }
for (let i = 0; i < 30000; i++) { q({ tail: { end: other }, link: null }); }
say('cold', q({ tail: { end: other }, link: null }), q({}));

// A write that the example did not get to, or met another structure at, in a function put in its
// caller: the property is the callee's own, not the one the caller names at the same site.
const tie = (child, up, on) => { if (on) child.parent = up; return child.id; };
const bindAll = (node, up, on) => { node.seen = node.seen + 1; return tie(node, up, on) + node.seen; };
const top = { name: 'top' };
const node = () => ({ seen: 0, id: 1, parent: null });
let bound = node(), got = 0;
for (let i = 0; i < 30000; i++) got = bindAll(bound, top, false);
say('unbound', got, bound.seen, bound.parent === null);
for (let i = 0; i < 100; i++) got = bindAll(bound, top, true);
say('bound', got, bound.seen, bound.parent === top, Object.keys(bound));
// Closures made anew on every call, over objects of several structures.
const shapes = [() => ({ id: 1, seen: 0 }), () => ({ seen: 0, id: 2 }), () => ({ a: 0, id: 3, seen: 0, parent: null }), () => ({ b: 0, c: 0, seen: 0, id: 4 })];
function setParents(nodes) {
  const attach = (child, parent) => { child.parent = parent; };
  const bind = (child, parent) => { child.seen = child.seen + 1; attach(child, parent); return child.id; };
  let sum = 0;
  for (let i = 1; i < nodes.length; i++) sum += bind(nodes[i], nodes[i - 1]);
  return sum;
}
for (let round = 0; round < 600; round++) {
  const nodes = [];
  for (let i = 0; i < 24; i++) nodes.push(shapes[round < 100 ? 0 : (i * 7 + round) % 4]());
  const sum = setParents(nodes);
  const wrong = nodes.slice(1).filter((n, i) => n.parent !== nodes[i] || n.seen !== 1);
  if (wrong.length || round % 100 === 99) say('parents', round, sum, wrong.length, wrong.map(Object.keys));
}
