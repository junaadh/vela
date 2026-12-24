// `call`, `apply` and `instanceof`, each run often enough to take every quick way.
const twice = (name, f) => {
  const seen = [];
  for (let i = 0; i < 3; i++) {
    let got;
    try { got = f(i); } catch (error) { got = error.name + ': ' + error.message; }
    seen.push(typeof got === 'string' ? got : JSON.stringify(got));
  }
  console.log(name, seen.every((s) => s === seen[0]) ? seen[0] : seen.join(' | '));
};
function sloppy(a, b) { return [typeof this, this === globalThis, a, b]; }
function strict(a, b) { 'use strict'; return [this === undefined ? 'undefined' : this, a, b]; }
function all() { return [arguments.length, ...arguments]; }
function rest(first, ...others) { return [first, others]; }
function defaults(a = 1, b = a + 1) { return [a, b]; }
const arrow = (a) => a;
class K { constructor() { this.k = 1; } static make() { return this === K; } }
for (const [name, f] of Object.entries({ sloppy, strict, all, rest, defaults, arrow, K })) {
  twice('call ' + name, () => f.call());
  twice('call ' + name + ' this', () => f.call(7));
  twice('call ' + name + ' null', () => f.call(null, 1));
  twice('call ' + name + ' many', () => f.call('s', 1, 2, 3, 4));
  twice('apply ' + name, () => f.apply());
  twice('apply ' + name + ' null', () => f.apply(5, null));
  twice('apply ' + name + ' empty', () => f.apply(5, []));
  twice('apply ' + name + ' list', () => f.apply({ t: 1 }, [1, 2, 3]));
  twice('apply ' + name + ' holes', () => f.apply({ t: 1 }, [, 2]));
  twice('apply ' + name + ' like', () => f.apply({ t: 1 }, { length: 2, 0: 'x', 1: 'y' }));
  twice('apply ' + name + ' number', () => f.apply({ t: 1 }, 3));
  twice('apply ' + name + ' arguments', () => (function () { return f.apply(this, arguments); }).call({ u: 1 }, 8, 9));
}
twice('not a function', () => Function.prototype.call.call(1));
for (const value of [undefined, null, 's', 1n, {}, [1, 2], Symbol('q')]) {
  twice('call on', () => Function.prototype.call.call(value));
  twice('apply on', () => Function.prototype.apply.call(value, null, 1));
  twice('Reflect.apply of', () => Reflect.apply(value, null, []));
}
twice('call of call', () => strict.call.call(strict, 1, 2, 3));
twice('bound', () => strict.bind('b', 1).call('c', 2));
twice('builtin', () => Array.prototype.slice.call('abc', 1));
twice('own call', () => { const f = () => 1; f.call = () => 'mine'; return f.call(); });
function* gen(a) { yield this.v + a; }
twice('generator', () => [...gen.call({ v: 1 }, 2)]);
const later = async function (a) { return this.v + a; };
later.call({ v: 1 }, 2).then((v) => console.log('async', v));
let kept = [1, 2];
twice('list is changed', () => (function (a) { kept.push(a); return [a, kept.length > 2]; }).apply(null, kept));
function deep(n) { return n === 0 ? 0 : 1 + deep.call(null, n - 1); }
twice('deep', () => deep(2000));
twice('overflow', () => { const f = () => f.call(null); try { f(); } catch (e) { return e.name; } });
twice('realm', () => require('vm').runInNewContext('(function () { return this === globalThis; })').call());
function thrower() { throw new Error('here'); }
function viaCall() { thrower.call(null); }
function viaApply() { thrower.apply(null, []); }
const where = (e) => e.stack.split('\n').slice(1, 4).map((l) => l.trim().replace(/\(.*[\\/]/, '(').replace(/^at \/.*\//, 'at ')).join(', ');
twice('trace', () => { try { viaCall(); } catch (e) { return where(e); } });
twice('trace', () => { try { viaApply(); } catch (e) { return where(e); } });

function F() {}
class A {}
class B extends A {}
const f = new F(), b = new B();
twice('instanceof', () => [f instanceof F, f instanceof A, b instanceof A, b instanceof B, b instanceof F, b instanceof Object]);
twice('of others', () => [[] instanceof Array, [] instanceof Object, F instanceof Function, 1 instanceof Number, null instanceof Object, Object.create(null) instanceof Object]);
twice('error', () => new TypeError('x') instanceof Error);
twice('bound class', () => [b instanceof A.bind(null), f instanceof A.bind(null)]);
twice('proxied class', () => b instanceof new Proxy(A, {}));
twice('proxied class with a trap', () => b instanceof new Proxy(A, { get: (t, k) => k === Symbol.hasInstance ? () => 1 : t[k] }));
twice('proxied object', () => [new Proxy(b, {}) instanceof A, new Proxy(b, { getPrototypeOf: () => F.prototype }) instanceof F]);
twice('through a proxy', () => Object.create(new Proxy(b, {})) instanceof A);
twice('arrow', () => f instanceof arrow);
twice('object', () => f instanceof {});
twice('undefined', () => f instanceof undefined);
twice('hasInstance on an object', () => 5 instanceof { [Symbol.hasInstance]: (v) => v === 5 });
class Even { static [Symbol.hasInstance](n) { return n % 2 === 0; } }
class Evener extends Even {}
twice('static hasInstance', (i) => [i instanceof Even, i instanceof Evener, {} instanceof Even]);
const is = (o, C) => o instanceof C;
is(f, F); is(f, F);
F.prototype = {};
twice('new prototype', () => [is(f, F), is(new F(), F)]);
F.prototype = 3;
twice('no prototype', () => is(f, F));
Object.setPrototypeOf(b, null);
twice('object moved', () => is(b, A));
is(new A(), A);
Object.defineProperty(A, Symbol.hasInstance, { value: () => 'yes', configurable: true });
twice('defined later', () => [is(1, A), is(1, B)]);
delete A[Symbol.hasInstance];
twice('and removed', () => [is(1, A), is(new B(), A)]);
Object.defineProperty(A, Symbol.hasInstance, { get() { return undefined; }, configurable: true });
twice('a getter', () => [is(new A(), A), is({}, A)]);
