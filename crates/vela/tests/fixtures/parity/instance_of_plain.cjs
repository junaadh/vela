// `instanceof`: ordinary classes, and everything that changes the answer after the first one.
const out = [];
const t = (label, run) => {
  try {
    out.push(label + ' ' + JSON.stringify(run()));
  } catch (error) {
    out.push(label + ' ' + error.constructor.name + ' ' + error.message);
  }
};
// Each check many times, so that what the first one caches is what the others use.
const is = (value, type) => {
  let found = value instanceof type;
  for (let i = 0; i < 50; i++) if (value instanceof type !== found) return 'changed';
  return found;
};
class A {}
class B extends A {}
class C extends B {}
function F() {}
const values = [new A(), new B(), new C(), new F(), {}, Object.create(null), [], A, () => 1, 1, 'x', null, undefined, Symbol('s'), 1n];
const types = [A, B, C, F, Object, Function, Array];
t('table', () => values.map((v) => types.map((type) => +is(v, type)).join('')));
const a = new A();
const b = new B();
t('prototype replaced', () => {
  const before = is(a, F);
  F.prototype = A.prototype;
  const after = is(a, F);
  F.prototype = { x: 1 };
  return [before, after, is(a, F), is(Object.create(F.prototype), F)];
});
t('chain changed', () => {
  const o = new B();
  const before = is(o, A);
  Object.setPrototypeOf(B.prototype, Object.prototype);
  const cut = is(o, A);
  Object.setPrototypeOf(B.prototype, A.prototype);
  return [before, cut, is(o, A)];
});
t('own hasInstance', () => {
  class D {}
  const before = [is(a, D), is(new D(), D)];
  Object.defineProperty(D, Symbol.hasInstance, { value: (v) => v === a, configurable: true });
  const own = [is(a, D), is(new D(), D)];
  delete D[Symbol.hasInstance];
  return [before, own, is(a, D), is(new D(), D)];
});
t('inherited hasInstance', () => {
  class P {}
  class Q extends P {}
  const before = is(a, Q);
  Object.defineProperty(P, Symbol.hasInstance, { get: () => () => true, configurable: true });
  const inherited = [is(a, Q), is(1, Q)];
  delete P[Symbol.hasInstance];
  return [before, inherited, is(a, Q)];
});
t('undefined hasInstance', () => {
  class U {}
  Object.defineProperty(U, Symbol.hasInstance, { value: undefined });
  return [is(new U(), U), is(a, U)];
});
t('bound', () => {
  const Bound = A.bind(null);
  const Twice = Bound.bind(null);
  Object.defineProperty(Bound, 'prototype', { value: {}, configurable: true });
  return [is(a, Bound), is(b, Twice), is({}, Bound)];
});
t('proxies', () => {
  const log = [];
  const value = new Proxy(new A(), { getPrototypeOf: (target) => (log.push('getPrototypeOf'), Object.getPrototypeOf(target)) });
  const inChain = Object.create(value);
  const type = new Proxy(A, { get: (target, key) => (log.push(String(key)), Reflect.get(target, key)) });
  return [value instanceof A, inChain instanceof A, a instanceof type, log];
});
t('not callable', () => a instanceof {});
t('not an object', () => a instanceof 1);
t('arrow', () => a instanceof (() => 1));
t('method', () => a instanceof ({ m() {} }).m);
t('primitive and arrow', () => 1 instanceof (() => 1));
t('primitive through the method', () => {
  const has = Function.prototype[Symbol.hasInstance];
  let reads = 0;
  function G() {}
  const counted = new Proxy(G, { get: (target, key) => (reads++, Reflect.get(target, key)) });
  return [has.call(() => 1, 1), 1 instanceof counted, has.call(counted, 'x'), reads];
});
t('bad prototype', () => {
  function G() {}
  const before = is({}, G);
  G.prototype = 1;
  const primitive = is(1, G);
  return [before, primitive, is({}, G)];
});
t('getter prototype', () => {
  let reads = 0;
  function H() {}
  const type = new Proxy(H, {});
  Object.defineProperty(H, 'prototype', { writable: true, value: A.prototype });
  return [is(a, H), is(a, type), reads];
});

module.exports = out.join('\n');
