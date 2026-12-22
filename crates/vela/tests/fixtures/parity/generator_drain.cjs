// Generators: creation, prototypes, spread, early ends, re-entry and changed methods.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.map(String).join(' ')) };
const show = (label, v) => console.log(label, JSON.stringify(v, (k, x) => x === undefined ? '<u>' : typeof x === 'bigint' ? x + 'n' : x));
const err = (label, f) => { try { show(label, f()); } catch (e) { console.log(label, 'threw', e.constructor.name, e.message); } };
const frames = (e) => e.stack.split('\n').slice(1, 4).map((l) => l.trim().replace(/\(?[^ ()]*generator-edges\.js:(\d+:\d+)\)?/, '@$1')).filter((l) => !l.includes('node:'));

function* three() { const a = yield 1; const b = yield 2; yield [a, b]; return 99; }
show('spread', [...three()]);
show('spread twice', [0, ...three(), ...three(), 9]);
show('call spread', ((...a) => a)(...three()));
show('new spread', new (class { constructor(...a) { this.a = a; } })(...three()));
show('set', [...new Set(three())]);
const g1 = three(); g1.next(); show('partly used', [...g1]); show('used up', [...g1]); show('after', g1.next());
const g2 = three(); g2.return(5); show('returned before start', [...g2]);

// creation and prototypes
function* p() {}
show('proto', [Object.getPrototypeOf(p()) === p.prototype, p() instanceof p, String(p())]);
const custom = { tag: 1, __proto__: Object.getPrototypeOf(p.prototype) };
p.prototype = custom; show('custom proto', Object.getPrototypeOf(p()) === custom);
const base = Object.getPrototypeOf(function* () {}).prototype;
for (const v of [null, 1, 'x', undefined]) { p.prototype = v; show('proto ' + v, Object.getPrototypeOf(p()) === base); }
p.prototype = function () {}; show('function proto', Object.getPrototypeOf(p()) === p.prototype);
p.prototype = []; show('array proto', Object.getPrototypeOf(p()) === p.prototype);
const o = { *m() { yield this === o; } }; show('method', [...o.m()]);
class K { static *s() { yield 's'; } *[Symbol.iterator]() { yield 'i'; yield this.constructor.name; } }
show('class', [[...K.s()], [...new K()]]);
function* params(a, b = a + 1) { yield a; yield b; yield arguments.length; }
show('params', [...params(4)]);
err('params throw', () => (function* (x = null.y) {})());

// next(), for-of and results
const r = three(); const first = r.next();
show('result', [first, Object.keys(first), Object.getOwnPropertyDescriptor(first, 'value'), Object.getPrototypeOf(first) === Object.prototype]);
show('sent', [r.next('A'), r.next('B'), r.next(), r.next()]);
for (const v of three()) { show('for', v); }

// setters on Object.prototype do not run for yielded results
let ran = 0;
Object.defineProperty(Object.prototype, 'value', { set() { ran++; }, configurable: true });
const s = (function* () { yield 7; })().next();
show('own value', [Object.getOwnPropertyDescriptor(s, 'value').value, s.done, ran]);
show('own value spread', [...(function* () { yield 7; yield 8; })()]);
delete Object.prototype.value;

// finally, throw, return
const log = [];
function* fin() { try { yield 1; try { yield 2; } finally { log.push('inner'); yield 3; } } finally { log.push('outer'); } yield 4; }
show('finally', [[...fin()], log.splice(0)]);
const [x] = fin(); show('pattern closes', [x, log.splice(0)]);
const [y, z] = fin(); show('pattern closes later', [y, z, log.splice(0)]);
const [h, ...t] = fin(); show('pattern rest', [h, t, log.splice(0)]);
for (const v of fin()) { if (v === 2) break; } show('break', log.splice(0));
function* boom() { try { yield 1; yield 2; throw new Error('boom'); } finally { log.push('boomed'); } }
err('throw mid spread', () => [...boom()]); show('log', log.splice(0));
const b = boom(); err('throw', () => [...b]); show('dead', [b.next(), [...b]]);
const tr = fin(); tr.next(); show('throw in', [(() => { try { tr.throw(new Error('t')); } catch (e) { return e.message; } })(), log.splice(0)]);

// re-entry
let self;
function* me() { yield 1; yield [...self]; }
self = me(); err('self spread', () => [...self]); show('self after', self.next());
function* me2() { yield 1; try { self.next(); } catch (e) { yield e.message; } try { [...self]; } catch (e) { yield e.message; } yield 2; }
self = me2(); show('self next', [...self]);

// resuming other generators between yields
function* other() { try { for (;;) yield 'o'; } finally { log.push('closed'); } }
function* mixed() {
  const i = other(); yield i.next().value;
  i.return(1); const a = yield 'after return'; yield a;
  const j = other(); j.next(); try { j.throw(new Error('j')); } catch (e) { yield e.message; }
  yield [...three()]; yield 'end';
}
show('mixed', [[...mixed()], log.splice(0)]);

// yield*
function* deleg() { yield 'a'; const v = yield* three(); yield v; yield* [1, 2]; yield* 'hi'; yield 'z'; }
show('delegate', [...deleg()]);
let n = 0;
const custom2 = { [Symbol.iterator]() { let i = 0; return { next: () => ({ get done() { n++; return i > 1; }, get value() { n++; return 'c' + i++; } }) }; } };
show('custom delegate', [[...(function* () { yield 0; yield* custom2; yield 'tail'; })()], n]);
const bad = { [Symbol.iterator]() { return { next: () => ({ done: false, get value() { throw new Error('bad value'); } }), return: () => ({ done: true }) }; } };
function* badg() { yield 1; try { yield* bad; } catch (e) { yield e.message; } yield 2; }
const bg = badg(); err('bad delegate', () => [...bg]); err('bad after', () => [bg.next(), bg.next(), bg.next()]);
let calls = 0;
const lazy = { [Symbol.iterator]() { return { next: () => (calls++ ? { done: true } : { done: false, get value() { throw new Error('once'); } }) }; } };
function* lz() { yield* lazy; yield 'kept'; yield 'kept2'; }
const l = lz(); err('lazy spread', () => [...l]); err('lazy after', () => [l.next(), l.next(), l.next()]);

// patched next and iterator
const own = three(); own.next = () => ({ done: true }); show('own next', [...own]);
let k = 0;
const own2 = three(); own2[Symbol.iterator] = () => ({ next: () => ({ done: k++ > 1, value: k }) }); show('own iterator', [...own2]);
function* patcher() { yield 1; patched.next = () => ({ done: true }); yield 2; yield 3; }
const patched = patcher(); show('patched mid spread', [...patched]); show('patched now', patched.next());
const real = base.next;
function* patcher2() { yield 1; base.next = () => ({ done: true }); yield 2; yield 3; }
show('patched proto mid spread', [...patcher2()]); show('patched proto before', [...three()]);
base.next = function (...a) { log.push('n'); return real.apply(this, a); };
show('wrapped', [[...three()], log.splice(0).length]);
base.next = real;
const gp = three(); Object.defineProperty(gp, 'next', { get() { log.push('get'); return real; } });
show('getter next', [[...gp], log.splice(0)]);

// large, nested, and allocation heavy
function* count(m) { for (let i = 0; i < m; i++) yield { i, s: 'v' + i }; }
let total = 0; for (let i = 0; i < 2000; i++) total += [...count(20)].length;
const big = [...count(100000)]; show('large', [total, big.length, big[99999]]);
function* tree(d) { if (d) { yield [...tree(d - 1)].length; yield* tree(d - 1); } yield d; }
show('tree', [...tree(4)]);

// async generators and async functions are not drained
err('plain object', () => [...{}]);
err('proto only', () => [...Object.create(three.prototype)]);
(async () => { for await (const v of (async function* () { yield 1; yield Promise.resolve(2); })()) show('await', v); })();

// another realm
const vm = require('vm');
show('vm', vm.runInNewContext('function* g(){ yield 1; yield 2 } [...g()].join() + "," + Object.getPrototypeOf(g().next()).constructor.name'));
}
module.exports = lines.join('\n').trimEnd();
