// Proxies called, constructed and made in every way.
const show = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, e.constructor.name, / bad | klass | extends$/.test(name) ? '' : e.message); }
};
function plain(a, b) { 'use strict'; return [this, a, b, arguments.length, new.target === undefined]; }
class Point { constructor(x) { this.x = x; this.target = new.target.name; } static make() { return this; } }
const targets = {
  plain, arrow: (a, b) => [a, b], method: { m(a) { return [this, a]; } }.m, Point, bound: plain.bind('me', 1),
  native: Math.max, nested: new Proxy(plain, {}), async: async () => 1, generator: function* (a) { yield a; },
};
const handlers = {
  none: {}, nothing: { apply: undefined, construct: null },
  apply: { apply(target, self, args) { return ['trap', this === handlers.apply, typeof target, self, args, Array.isArray(args)]; } },
  reflect: { apply: (t, s, a) => Reflect.apply(t, s, a), construct: (t, a, n) => Reflect.construct(t, a, n) },
  native: { apply: Reflect.apply, construct: Reflect.construct },
  construct: { construct(target, args, made) { return { args, same: made === target }; } },
  number: { construct: () => 1 }, bad: { apply: 1, construct: 1 },
  klass: { apply: class {} }, proxied: { apply: new Proxy((t, s, a) => ['proxied', a], {}) },
  getter: { get apply() { return () => 'got'; } },
};
for (const [tn, target] of Object.entries(targets)) {
  for (const [hn, handler] of Object.entries(handlers)) {
    const p = new Proxy(target, handler);
    const o = { p };
    const n = tn + ' ' + hn + ' ';
    for (let round = 0; round < 2; round++) {
      show(n + 'typeof', () => [typeof p, p.name, p.length, Object.prototype.toString.call(p)]);
      show(n + 'call', () => p());
      show(n + 'args', () => p(1, 2, 3));
      show(n + 'method', () => { const r = o.p(1); return Array.isArray(r) ? r.map((v) => (v === o ? 'o' : v)) : r; });
      show(n + '.call', () => p.call('self', 1));
      show(n + '.apply', () => p.apply('self', [1, 2]));
      show(n + 'spread', () => p(...[1, 2], 3));
      show(n + 'bind', () => p.bind('self', 7)(8));
      show(n + 'map', () => [1, 2].map(p).length);
      show(n + 'new', () => { const made = new p(5); return [made, made instanceof target]; });
      show(n + 'new spread', () => new p(...[5]));
      show(n + 'Reflect.construct', () => Reflect.construct(p, [6], class Other {}));
      show(n + 'extends', () => { class Kid extends p { y = 1; } const kid = new Kid(3); return [kid, kid instanceof Kid]; });
    }
  }
}
show('no new', () => Proxy({}, {}));
show('no handler', () => new Proxy({}));
show('no target', () => new Proxy(1, {}));
show('extra', () => typeof new Proxy({}, {}, 1));
show('construct', () => typeof Reflect.construct(Proxy, [{}, {}]));
show('construct other', () => Object.getPrototypeOf(Reflect.construct(Proxy, [{}, {}], Array)) === Object.prototype);
show('extends', () => { class X extends Proxy {} });
show('extends function', () => {
  function Base(t, h) { return new Proxy(t, h); }
  class X extends Base { z = 1; }
  const t = {};
  const x = new X(t, {});
  return [t, x instanceof X];
});
show('array', () => { const p = new Proxy([1, 2], {}); return [Array.isArray(p), p.map((x) => x * 2), JSON.stringify(p), [...p], p.concat(3)]; });
show('keys', () => { const p = new Proxy({ a: 1, b: 2 }, {}); return [Object.keys(p), { ...p }, Object.entries(p)]; });
show('revoked call', () => { const { proxy, revoke } = Proxy.revocable(plain, {}); proxy(); revoke(); console.log(typeof proxy); return proxy(); });
show('revoked new', () => { const { proxy, revoke } = Proxy.revocable(Point, {}); new proxy(1); revoke(); return new proxy(1); });
show('own properties', () => { const p = new Proxy(plain, {}); p.extra = 1; const r = [plain.extra, Object.keys(p)]; delete p.extra; return [r, 'extra' in plain]; });
show('args are its own', () => { let kept; const p = new Proxy(plain, { apply(t, s, a) { kept = a; a.push(9); return a.length; } }); return [p(1, 2), p(3), kept]; });
show('deep', () => { let n = 0; const p = new Proxy(() => {}, { apply(t, s, [d]) { n++; return d ? p(d - 1) : n; } }); return p(500); });
show('trace', () => {
  const p = new Proxy(plain, { apply() { return new Error('x').stack.split('\n').slice(1, 3).map((l) => l.replace(/\(.*[\\/]/, '(').replace(/at \/.*[\\/]/, 'at ')); } });
  return p();
});
