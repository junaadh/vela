// Proxies read, written and asked in every way the VM may answer itself. Only what a program
// sees: values, receivers, what traps are given, and which rule an odd answer breaks.
const show = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, 'threw', e.constructor.name); }
};
const sym = Symbol('sym');
class Base { get who() { return this; } set who(v) { this.set = v; } plain() { return 1; } }
class Kid extends Base { constructor() { super(); this.a = 1; this[sym] = 2; } }
const targets = {
  object: () => ({ a: 1, b: { c: 2 }, 0: 'zero', [sym]: 's', get g() { return this; } }),
  array: () => Object.assign(['x', 'y', , 'z'], { a: 'extra' }),
  function: () => Object.assign(function named(q) { return [this, q]; }, { a: 'extra' }),
  instance: () => new Kid(),
  typed: () => new Uint8Array([7, 8]),
  bare: () => Object.assign(Object.create(null), { a: 1 }),
  proxy: () => new Proxy({ a: 'inner', get g() { return this; } }, {}),
  date: () => new Date(0),
  frozen: () => Object.freeze({ a: 1, get g() { return this; } }),
};
const handlers = {
  none: () => ({}),
  nothing: () => ({ get: undefined, set: null, has: undefined }),
  other: () => ({ deleteProperty() { return true; } }),
  reflect: () => ({
    get: (t, k, r) => Reflect.get(t, k, r),
    set: (t, k, v, r) => Reflect.set(t, k, v, r),
    has: (t, k) => Reflect.has(t, k),
  }),
  direct: () => ({ get(t, k) { return t[k]; }, set(t, k, v) { t[k] = v; return true; }, has(t, k) { return k in t; } }),
  inherited: () => Object.create({ get(t, k) { return 'got ' + String(k); } }),
  getter: () => ({ get get() { return (t, k) => 'from getter ' + String(k); } }),
  bound: () => ({ get: function (t, k) { return [this.tag, k]; }.bind({ tag: 'b' }) }),
  native: () => ({ get: Reflect.get, set: Reflect.set, has: Reflect.has }),
  bad: () => ({ get: 1, set: 1, has: 1 }),
  defines: () => ({ defineProperty(t, k, d) { return Reflect.defineProperty(t, k, { ...d, value: 'defined ' + d.value }); } }),
};
const what = (v, p) => v === p ? 'the proxy' : typeof v === 'function' ? 'function ' + v.name : v;
for (const [tn, target] of Object.entries(targets)) {
  for (const [hn, handler] of Object.entries(handlers)) {
    const p = new Proxy(target(), handler());
    const q = Object.create(p);
    const n = tn + ' ' + hn + ' ';
    for (let round = 0; round < 2; round++) {
      show(n + 'a', () => p.a);
      show(n + 'missing', () => p.missing);
      show(n + 'g', () => what(p.g, p));
      show(n + 'who', () => what(p.who, p));
      show(n + 'length', () => p.length);
      show(n + 'method', () => what(p.toString, p));
      show(n + 'keys', () => ['a', 0, 1, 2, -1, 'length', sym, '0', 1.5].map((k) => what(p[k], p)));
      show(n + 'object key', () => p[{ toString: () => 'a' }]);
      show(n + 'inherited', () => [q.a, q[0], q.g === q, q.missing]);
      show(n + 'in', () => ['a' in p, 'missing' in p, 0 in p, 2 in p, 'toString' in p, sym in p, 'a' in q]);
      show(n + 'Reflect', () => [Reflect.get(p, 'a'), Reflect.has(p, 'a'), what(Reflect.get(p, 'g', 5), p)]);
    }
    show(n + 'write', () => { 'use strict'; p.a = 'w'; p.fresh = 1; p[0] = 9; return [p.a, p.fresh, p[0]]; });
    show(n + 'setter', () => { p.who = 3; return p.set; });
    show(n + 'Reflect.set', () => [Reflect.set(p, 'b', 4), Reflect.set(p, 'fresh', 5, p), Reflect.set({}, 'b', 4, p), p.b]);
    show(n + 'inherited write', () => { q.mine = 1; return [Object.keys(q), Object.keys(p)]; });
  }
}

// The rules: a trap may not deny what cannot change.
const fixed = Object.defineProperties({}, {
  ro: { value: 1 }, nan: { value: NaN }, zero: { value: -0 }, text: { value: 'a' + 'b' }, rw: { value: 1, writable: true },
  noGet: { set() {} }, get: { get() { return 1; } }, open: { value: 1, configurable: true },
});
const answers = { ro: [1, 2, '1'], nan: [NaN, 0], zero: [-0, 0], text: ['ab', 'abc'], rw: [2], noGet: [undefined, 1], get: [5], open: [5] };
for (const [key, list] of Object.entries(answers)) {
  for (const answer of list) {
    const p = new Proxy(fixed, { get: () => answer, set: () => true, has: () => false });
    show('rule ' + key + ' ' + String(answer), () => p[key]);
    show('rule index ' + key, () => p[[key][0]]);
    show('rule set ' + key, () => Reflect.set(p, key, answer));
    show('rule has ' + key, () => key in p);
  }
}
const list = Object.freeze(['x']);
show('frozen array', () => new Proxy(list, { get: () => 'x' })[0]);
show('frozen array lies', () => new Proxy(list, { get: () => 'y' })[0]);
show('frozen length lies', () => new Proxy(list, { get: () => 5 }).length);
show('open length lies', () => new Proxy([], { get: () => 5 }).length);
show('array accessor', () => new Proxy(Object.defineProperty([], 0, { set() {} }), { get: () => 5 })[0]);
show('named accessor', () => new Proxy(Object.defineProperty([], 'n', { set() {} }), { get: () => 5 }).n);
show('function prototype', () => new Proxy(class {}, { get: () => 5 }).prototype);
show('sealed has', () => 'a' in new Proxy(Object.preventExtensions({ a: 1 }), { has: () => false }));
show('fixed while read', () => {
  const t = { a: 1 };
  return new Proxy(t, { get(t, k) { Object.freeze(t); return 2; } }).a;
});
show('proxy target rule', () => new Proxy(new Proxy(fixed, {}), { get: () => 2 }).ro);

// Revoked, also while a trap runs.
const { proxy, revoke } = Proxy.revocable({ a: 1 }, {});
show('before', () => [proxy.a, 'a' in proxy]);
revoke();
show('revoked get', () => proxy.a);
show('revoked index', () => proxy['a']);
show('revoked has', () => 'a' in proxy);
show('revoked set', () => { proxy.a = 1; });
const late = Proxy.revocable({ a: 1 }, { get() { late.revoke(); return 'last'; } });
show('revoked in trap', () => late.proxy.a);
show('then', () => late.proxy.a);

// A trap that reads its own proxy, throws, or yields to another.
const deep = new Proxy({}, { get: (t, k, r) => (k === 'n0' ? 'end' : r['n' + (k.slice(1) - 1)]) });
show('recursive', () => deep.n50);
show('throwing', () => new Proxy({}, { get() { throw new RangeError('x'); } }).a);
show('generator', () => { const p = new Proxy({}, { get: (t, k) => k }); return [...(function* () { yield p.a; yield p[1]; })()]; });
show('update', () => { const p = new Proxy({ n: 1 }, { get: (t, k) => t[k] * 2 }); p.n += 1; p.n++; return p.n; });
show('call', () => new Proxy({ f() { return this; } }, {}).f() instanceof Object);

// Records of gone proxies are used again: those still held keep their own.
const held = [];
for (let i = 0; i < 400000; i++) {
  const p = new Proxy({ i }, { get: (t, k) => t[k] + 0.5 });
  if (i % 80000 === 0) held.push(p, new Proxy({ i }, {}));
}
show('held', () => held.map((p) => p.i));

// What the errors say.
const says = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, e.constructor.name + ': ' + e.message); }
};
const lies = new Proxy(fixed, { get: () => 2, set: () => true, has: () => false });
says('get ro', () => lies.ro);
says('get noGet', () => lies.noGet);
says('set ro', () => { lies.ro = 3; });
says('set get', () => { lies.get = 3; });
says('set index', () => { lies['ro'] = 3; });
says('has ro', () => 'ro' in lies);
says('has open', () => 'open' in lies);
says('has sealed', () => 'a' in new Proxy(Object.preventExtensions({ a: 1 }), { has: () => 0 }));
says('Reflect.get', () => Reflect.get(lies, 'ro'));
says('Reflect.set', () => Reflect.set(lies, 'ro', 3));
says('Reflect.set get', () => Reflect.set(lies, 'get', 3));
says('Reflect.has', () => Reflect.has(lies, 'ro'));
const no = new Proxy({}, { set: () => 0 });
says('sloppy', () => { no.a = 1; no[0] = 1; return 'goes on'; });
says('strict', () => { 'use strict'; no.a = 1; });
says('strict index', () => { 'use strict'; no[1] = 1; });
says('Reflect.set false', () => Reflect.set(no, 'a', 1));
