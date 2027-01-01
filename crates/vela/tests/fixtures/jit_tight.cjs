// Code of the second compiler where what it took for granted stops holding.
const show = v => Object.is(v, -0) ? '-0' : Array.isArray(v) ? '[' + v.map(show).join() + ']' : String(v);
const say = (name, value) => console.log(name, show(value));
// Calls `f` often with the arguments `usual`, then once with each of `odd`, and often again.
function run(name, f, usual, ...odd) {
  let last;
  const often = n => { for (let i = 0; i < n; i++) last = f(...usual(i)); };
  const once = args => { try { say(name, f(...args)); } catch (e) { say(name, e.constructor.name + ': ' + e.message); } };
  often(4000); say(name, last);
  for (const args of odd) { once(args); once(args); often(200); say(name, last); once(args); }
  often(4000); say(name, last);
  for (const args of odd) once(args);
}
const node = { toString() { return 'n'; }, valueOf() { return 7; } };
const ints = i => [i & 15, 3];
const odd = [[1.5, 3], [NaN, 3], [-0, -0], [0, -1], [2147483647, 1], [-2147483648, -1], [65536, 65536], ['a', 3], [3, 'b'], [true, null], [undefined, 1], [node, node], [10n, 3n], [1], [1, 2, 3], []];
run('add', (a, b) => a + b, ints, ...odd);
run('sub', (a, b) => a - b, ints, ...odd);
run('mul', (a, b) => a * b, ints, ...odd, [0, -5], [-3, 0]);
run('div', (a, b) => a / b, ints, ...odd);
run('rem', (a, b) => a % b, ints, ...odd, [-6, 3], [5, 0], [-5, 2]);
run('neg', a => -a, ints, [0], [-2147483648], ['4'], [node]);
run('inc', a => { a++; a++; return a; }, ints, [2147483647], ['4'], [1.5], [node], [9n]);
run('bits', (a, b) => ((a & b) | (a ^ b)) + (a << b) + (a >> b), ints, ...odd);
run('ushr', (a, b) => a >>> b, ints, [-1, 0], [1.9, '0'], [-8, 1]);
run('less', (a, b) => [a < b, a <= b, a > b, a >= b, a === b, a !== b, a == b, a != b], ints, ...odd);
run('truth', a => (a ? 1 : 0) + (!a ? 10 : 0), ints, [NaN], [-0], [''], ['x'], [null], [0n], [{}], [0.5]);
run('overflow', (a, b) => { let s = a; for (let i = 0; i < 5; i++) s = s * b + i; return s; }, ints, [2000000000, 3], [-1, 0], [3, 100000]);
run('sum', (n, step) => { let s = 0; for (let i = 0; i < n; i += step) s += i; return s; }, () => [20, 1], [20, 0.5], [100000, 1], [3, '1']);

class P { constructor(x, y) { this.x = x; this.y = y; } sum() { return this.x + this.y; } }
const p = new P(1, 2), q = new P(.5, .25);
const usual = i => [i & 1 ? p : q];
run('read', o => o.x * 2 + o.y, usual, [{ y: 1, x: 2 }], [{ x: 's', y: 't' }], [new P(-0, 0)], [new P({}, null)], [{ get x() { return 5; }, y: 1 }], [[1]], ['text'], [null], [7]);
run('method', o => o.sum(), usual, [{ sum: () => 'own' }], [{ x: 1, y: 2, sum: P.prototype.sum }], [{}], [null]);
run('write', (o, v) => { o.x = v; o.y = o.x; return o.y; }, i => [i & 1 ? p : q, i & 7], [{ y: 0, x: 0 }, 1], [{}, 'new'], [Object.freeze(new P(1, 2)), 3], [{ set x(v) { this.seen = v; }, y: 0 }, 4], [null, 1]);
class Q { get z() { return 'proto'; } }
Q.prototype.w = 3;
const r = new Q();
const protos = o => [o.w, o.z, o.missing];
run('proto', protos, () => [r]);
Q.prototype.w = 4; say('proto', protos(r));
Q.prototype.missing = 'found'; run('proto', protos, () => [r]);
delete Q.prototype.w; run('proto', protos, () => [r]);
Object.prototype.w = 'top'; run('proto', protos, () => [r]); delete Object.prototype.w;
r.w = 'own'; run('proto', protos, () => [r]);
Object.setPrototypeOf(r, { w: 'other' }); run('proto', protos, () => [r]);
// A prototype, and a structure, changed while the function runs, by what it calls.
class M { constructor() { this.v = 1; } }
M.prototype.k = 10;
const m = new M();
const between = (o, f) => { const a = o.v + o.k; f(o); return a + o.v + o.k; };
run('during', between, i => [m, () => {}], [m, o => { M.prototype.k++; }], [m, o => { o.v += 100; }], [new M(), o => { o.extra = 1; o.v = 5; }], [new M(), o => { delete o.v; }], [new M(), o => { Object.defineProperty(o, 'v', { get: () => 'got' }); }]);
const held = (a, b, f) => { const x = a * 2, y = b * 1.5, o = { x }; f(); return [x, y, o.x, a + b]; };
const churn = () => { let last; for (let i = 0; i < 50; i++) last = { i, s: 'x'.repeat(100), a: [i, i] }; return last; };
run('collect', held, i => [i, 1, churn]);
say('collect', (() => { let s = 0; for (let i = 0; i < 20000; i++) s += held(i, 2, churn)[2]; return s; })());
const thrower = i => { if (i === -1) throw new RangeError('thrown'); return i; };
const through = (a, b) => { const x = a + 1; return thrower(b) + x; };
run('throws', through, ints, [1, -1], [1.5, 2], ['s', -1]);
const catches = (a, b) => { let x = a + 1; try { x += thrower(b); } catch (e) { return e.message + x; } return x; };
run('catches', catches, ints, [1, -1], ['s', -1]);
function* gen(a) { yield a + 1; yield a * 2; }
run('generator', a => { let s = 0; for (const v of gen(a)) s += v; return s; }, ints, [1.5], ['2']);
const fib = n => n < 2 ? n : fib(n - 1) + fib(n - 2);
run('fib', fib, () => [10], [11.5], ['7'], [-0], [true]);
const down = (n, acc) => n === 0 ? acc : down(n - 1, acc + n);
run('down', down, () => [5, 0], [5, 'a'], [5, 2147483645], [100, .5]);
try { down(1e7, 0); } catch (e) { say('deep', e.constructor.name); }
const index = (a, i) => { const v = a[i]; a[i] = v; return [v, a.length]; };
run('element', index, i => [[1, 2, 3], i % 3], [[1.5, , 3], 1], [['a'], 5], [{ length: 2, 1: 'o' }, 1], [null, 0], ['str', 1]);
let count = 0;
const global = a => { count += a; return count; };
run('global', global, () => [1], [.5], ['!']);
const stack = a => a.b.c;
run('stack', stack, () => [{ b: { c: 1 } }]);
try { stack({}); } catch (e) { say('stack', e.stack.split('\n').slice(0, 2).join('|').replace(/\(.*[\\/]/, '(')); }

// A function done where it is called: what it does not hold for, it leaves to the call.
class V { constructor(x, y) { this.x = x; this.y = y; } get() { return this.x; } dot(o) { return this.x * o.x + this.y * o.y; } len2() { return this.dot(this); } half() { return this.get() / 2; } pick(b) { return b > 0 ? this.x : this.y; } }
const v = new V(3, 4), w = new V(1.5, .5);
const call = (o, p) => [o.get(), o.dot(p), o.len2(), o.half(), o.pick(p.x)];
run('inline', call, i => [i & 1 ? v : w, i & 2 ? v : w], [v, { x: 's', y: -0 }], [new V('a', 1), v], [new V(NaN, -0), w], [v, { get x() { return 2; }, y: 1 }], [{ get: () => 'own', dot: () => 1, len2: () => 2, half: () => 3, pick: () => 4 }, v], [v, null], [new V(undefined, {}), v], [new V(2n, 1n), v]);
// Replaced on the prototype while its caller runs.
const during = (o, f) => { const a = o.len2(); f(); return [a, o.len2(), o.half()]; };
const old = V.prototype.dot, plain = () => {};
run('replaced', during, () => [v, plain], [v, () => { V.prototype.dot = () => 'new'; }], [v, () => { V.prototype.dot = old; }], [v, () => { v.x = 100; }], [v, () => { V.prototype.get = function () { return this.y; }; }]);
// The stack and the line where what was put in throws are those of a call.
const deepest = o => o.dot(null);
const trace = (o) => { try { return deepest(o); } catch (e) { return e.stack.split('\n').slice(0, 4).join('|').replace(/\([^()|]*[\\/]/g, '('); } };
run('trace', trace, () => [v]);
// How deep it can go, with what is put in at the bottom.
const leaf = n => n + 1;
const sink = n => { try { return sink(n + 1) + leaf(0) - 1; } catch (e) { return n; } };
const reach = [sink(0), sink(0), sink(0)];
say('depth', reach[1] === reach[2] && reach[0] > 1000);
// A closure that is made anew each time is not the one that was seen.
const make = k => x => x + k;
const apply = (f, x) => f(x);
run('closures', apply, i => [make(1), i], [make(100), 1], [x => x * 2, 21], [String, 5], [null, 1]);
const small = x => x * 2, through2 = (x) => small(x) + 1;
const holder = { f: small };
const viaSlot = x => holder.f(x) + through2(x);
run('nested', viaSlot, i => [i], [1.5], ['4'], [{ valueOf: () => 9 }]);
holder.f = x => -x; run('nested', viaSlot, i => [i]);
// Each reads built-in variables of its own.
const isText = x => x.constructor === String;
const named = x => (x === undefined ? Number : isText(x)) ? Array.of(x, Object) : Math.PI;
run('builtins', x => { const a = named(x); return [typeof a, Array.isArray(a), JSON.stringify(a)]; }, i => [i & 1 ? 'a' : 5], [undefined], [{}]);
// What wide code's step left in a slot is not the index that the slot has later.
const words = ['zero', 'one', 'two', 'three'];
const quotient = (a, v) => { let k = v[0] / v[1]; const first = k; k = 1; return a[k] + first; };
run('quotient', quotient, () => [words, [6, 2]], [words, ['6', 2]], [words, [6, '2']], [words, [9, 3]], [words, ['9', '3']]);
