'use strict';
// What the frames of generators' `next`, `throw` and `return` are called, and where `yield*` is.
const at = (e) => e.stack.split('\n').slice(1, 5).filter((l) => !l.includes('node:')).map((l) => l.trim().replace(/\(.*[\\/]/, '(').replace(/\/.*\//, '')).join(' < ');
const show = (name, run) => { try { const v = run(); console.log(name, v instanceof Error ? at(v) : v); } catch (e) { console.log(name, 'threw', at(e)); } };
function* named() { yield new Error('x'); }
const expr = function* () { yield new Error('x'); };
const o = { *method() { yield new Error('x'); }, *['com' + 'puted']() { yield new Error('x'); }, *[Symbol.iterator]() { yield new Error('x'); } };
class C { *m() { yield new Error('x'); } static *s() { yield new Error('x'); } *#p() { yield new Error('x'); } p() { return this.#p(); } }
class D extends C {}
const GF = Object.getPrototypeOf(named).constructor;
const own = named(); own.next = own.next; 
const reproto = named(); Object.setPrototypeOf(reproto, Object.getPrototypeOf(Object.getPrototypeOf(named.prototype)));
function* protoed() { yield new Error('x'); } protoed.prototype = { constructor: class Thing {}, __proto__: Object.getPrototypeOf(named.prototype) };
function* nullproto() { yield new Error('x'); } nullproto.prototype = null;
function* renamed() { yield new Error('x'); } Object.defineProperty(renamed, 'name', { value: 'other' });
const tagged = named(); Object.defineProperty(tagged, Symbol.toStringTag, { value: 'Tagged' });
show('named', () => named().next().value);
show('expr', () => expr().next().value);
show('method', () => o.method().next().value);
show('computed', () => o.computed().next().value);
show('symbol', () => o[Symbol.iterator]().next().value);
show('class', () => new C().m().next().value);
show('static', () => C.s().next().value);
show('private', () => new C().p().next().value);
show('derived', () => new D().m().next().value);
show('GF', () => GF('yield new Error("x")')().next().value);
show('own next', () => own.next().value);
show('reproto', () => named.prototype.__proto__.next.call(reproto).value);
show('protoed', () => protoed().next().value);
show('nullproto', () => nullproto().next().value);
show('renamed', () => at(renamed().next().value).split(' < ')[1]);
show('tagged', () => tagged.next().value);
show('call', () => { const n = named.prototype.__proto__.next; return n.call(named()).value; });
show('alias', () => { const g = named(); g.advance = g.next; return g.advance().value; });
show('for-of', () => { for (const e of named()) return e; });
show('spread', () => [...named()][0]);
show('Array.from', () => Array.from(named())[0]);
show('Map', () => { function* bad() { yield 1; } return new Map(bad()); });
show('yield*', () => { function* outer() { yield* named(); } return outer().next().value; });
show('yield* deep', () => { function* a() { yield* named(); } function* b() { yield* a(); } return b().next().value; });
show('throw', () => { function* g() { try { yield 1; } catch { yield new Error('x'); } } const i = g(); i.next(); return i.throw(1).value; });
show('return', () => { function* g() { try { yield 1; } finally { yield new Error('x'); } } const i = g(); i.next(); return i.return(1).value; });
show('threw next', () => { function* g() { throw new Error('x'); } return g().next(); });
show('rethrow', () => { function* g() { yield 1; } const i = g(); return i.throw(new Error('x')); });
show('bad receiver', () => named.prototype.__proto__.next.call({}));
show('bad receiver throw', () => named.prototype.__proto__.throw.call(5));
show('running', () => { let i; function* g() { i.next(); } i = g(); return i.next(); });
show('helper', () => named().map((e) => e).next().value);
show('helper cb', () => [1].values().map(() => new Error('x')).next().value);
show('take', () => named().take(1).toArray()[0]);
show('bound', () => { const g = named(); return g.next.bind(g)().value; });
show('Reflect', () => Reflect.apply(named.prototype.__proto__.next, named(), []).value);
show('changed', () => { const make = (name) => { const f = function* () { yield new Error('x'); }; return Object.defineProperty(f, 'name', { value: name }); }; const [a, b] = [make('one'), make('two')]; return [a, b, a].map((f) => at(f().next().value).split(' < ')[1]).join(); });
show('named again throw', () => { const make = (name) => Object.defineProperty(function* () { try { yield; } finally { throw new Error('x'); } }, 'name', { value: name }); const run = (f) => { const i = f(); i.next(); try { i.throw(1); } catch (e) { return at(e).split(' < ')[1]; } }; return ['one', 'two'].map((name) => run(make(name))).join(); });
show('proxy proto', () => Object.create(named()).next());
async function* ag() { yield new Error('x'); }
(async () => {
  const e = (await ag().next()).value; console.log('async gen', at(e));
  for await (const e of ag()) console.log('for await', at(e));
  for await (const e of named()) console.log('for await sync', at(e));
  async function* later() { await null; yield new Error('x'); }
  console.log('async later', at((await later().next()).value));
  class A { async *m() { yield new Error('x'); } }
  console.log('async method', at((await new A().m().next()).value));
  try { await Object.getPrototypeOf(ag.prototype).next.call({}); } catch (e) { console.log('async bad', e.message, at(e)); }
})();
{
const lines = require('fs').readFileSync(__filename, 'utf8').split('\n');
const mark = (e) => { const m = e.stack.split('\n').find((l) => l.includes('generator_names.cjs')).match(/:(\d+):(\d+)\)?$/); const l = lines[m[1] - 1]; return l.slice(0, m[2] - 1) + '@@' + l.slice(m[2] - 1); };
const I = { [Symbol.iterator]() { return { next() { throw new Error('x'); } }; }, get g() { return I; }, m() { return I; } };
const it = (e) => mark({ stack: e.stack.split('\n').slice(2).join('\n') }).trim();
const u = (run) => { try { run(); console.log('none'); } catch (e) { console.log(it(e)); } };
const all = (g) => () => g().next();
u(all(function* () { yield* I; }));
u(all(function* () { const i = I; yield* i; }));
u(all(function* () { const i = I; id(1); yield* i; }));
u(all(function* () { yield* I.g; }));
u(all(function* () { yield* I.m(); }));
u(all(function* () { yield* id(I); }));
u(all(function* () { yield* (id(1), I); }));
u(all(function* () { const x = yield* I; }));
u(all(function* () { id(yield* I); }));
u(all(function* () { return yield* I; }));
u(all(function* () { yield* id(1) && I; }));
}
