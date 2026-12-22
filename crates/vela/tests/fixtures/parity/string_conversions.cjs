const lines = [];
const print = (...a) => { lines.push(a.map(String).join(" ")); };
// String(obj) and template parts call toString directly; method from a getter. Synchronous.
const out = [];
const log = (...a) => out.push(a.join(' '));
const run = (name, f) => {
  try {
    const r = f();
    log(name, typeof r, String(typeof r === 'symbol' ? r.description : r));
  } catch (e) {
    log(name, 'threw', e.constructor.name);
  }
};
const where = (e) => e.stack.split('\n').filter((l) => l.includes('string_conversions') && !l.includes('at String ('))
  .slice(0, 4).map((l) => l.match(/:(\d+):(\d+)\)?$/).slice(1).join(':')).join(' ');
const ts = (r, tag = 't') => ({ toString() { log(' toString', tag, arguments.length, this.tag === tag); return r; }, tag });

const results = [
  ['str', 'abc'], ['empty', ''], ['num', 12.5], ['negzero', -0], ['nan', NaN], ['big', 123456789012345678901234567890n],
  ['small-big', 7n], ['bool', false], ['undef', undefined], ['null', null], ['sym', Symbol('q')],
  ['obj', {}], ['arr', ['x']], ['fn', () => 1],
];
for (const [name, r] of results) {
  run('String ' + name, () => String(ts(r)));
  run('template ' + name, () => `${ts(r)}`);
  run('parts ' + name, () => `<${ts(r, 'a')}|${ts(r, 'b')}>`);
}

const both = (a, b) => ({
  toString() { log(' toString'); return a; },
  valueOf() { log(' valueOf'); return b; },
});
for (const [name, make] of [
  ['both-prim', () => both('s', 'v')],
  ['rest', () => both({}, 'v')],
  ['rest-num', () => both({}, 4)],
  ['rest-big', () => both({}, 4n)],
  ['rest-sym', () => both({}, Symbol('z'))],
  ['both-objects', () => both({}, {})],
  ['rest-original-valueOf', () => ({ toString: () => ({}) })],
  ['only-valueOf', () => ({ valueOf: () => 'no' })],
  ['plain', () => ({})],
  ['null-proto', () => Object.create(null)],
  ['null-proto-ts', () => Object.assign(Object.create(null), { toString: () => 'np' })],
  ['ts-not-function', () => ({ toString: 1, valueOf: () => 'vv' })],
  ['inherited', () => Object.create({ toString() { return this.n; } }, { n: { value: 'inh' } })],
  ['boxed', () => new String('boxed')],
  ['boxed-num', () => new Number(3)],
  ['date-is-exotic', () => ({ [Symbol.toPrimitive](h) { log(' hint', h); return 'p'; }, toString: () => 'no' })],
  ['getter', () => ({ get toString() { log(' get'); return () => { log(' call'); return 'g'; }; } })],
  ['proxy', () => new Proxy({ toString: () => 'px' }, { get(t, k) { log(' trap', String(k)); return t[k]; } })],
  ['proxy-method', () => ({ toString: new Proxy(() => 'pm', { apply() { log(' apply'); return 'applied'; } }) })],
  ['class-ts', () => ({ toString: class { constructor() { log(' ran'); } } })],
  ['class-ts-then-vo', () => ({ toString: class {}, valueOf: () => 1 })],
  ['bound', () => ({ toString: function () { return this.k; }.bind({ k: 'bk' }) })],
  ['builtin', () => ({ toString: String })],
  ['generator', () => ({ toString: function* () {}, valueOf: () => 'gen' })],
  ['async', () => ({ toString: async () => 'x', valueOf: () => 'as' })],
  ['other-program', () => ({ toString: new Function('return "evald"') })],
  ['other-program-rest', () => ({ toString: new Function('return {}'), valueOf: new Function('return 5') })],
]) {
  run('String ' + name, () => String(make()));
  run('template ' + name, () => `[${make()}]`);
}

run('symbol-direct', () => String(Symbol('direct')));
run('symbol-template', () => `${Symbol('t')}`);
run('new-String', () => { const b = new String(ts('n')); return [typeof b, b.length, b + ''].join(); });
run('extra-args', () => String(ts('one'), ts('two', 'u')));
run('no-args', () => String());
run('same-register', () => { let x = ts('same'); x = String(x); let y = ts('same2'); y = `${y}`; return x + y; });
run('nested', () => String(ts(String(ts(`${ts('deep', 'c')}`, 'b')), 'a')));
run('args-of-call', () => [String(ts('p', 'p')), `${ts('q', 'q')}`, Math.max(1, +String(ts('9', 'r')))].join());
run('order', () => {
  let n = 0;
  const o = { toString() { return ++n; } };
  const f = () => { log(' f', n); return 'f'; };
  return `${o} ${f()} ${o} ${n}`;
});
run('order-throw', () => `${ts('1', 'x')} ${Symbol('boom')} ${ts('2', 'y')}`);
run('mutates', () => {
  const b = { toString: () => 'old' };
  const a = { toString() { b.toString = () => 'new'; return 'a'; } };
  return `${a}${b}`;
});
run('indirect', () => {
  const f = String;
  const bound = String.bind(null);
  return [f(ts('v')), bound(ts('b')), String.call(null, ts('c')), String.apply(null, [ts('d')]),
    String(...[ts('e')]), [ts('m')].map(String)[0], Reflect.apply(String, null, [ts('r')])].join();
});
const deep = (n) => ({ toString: () => (n === 0 ? '.' : `${deep(n - 1)}` + (n % 10)) });
run('recursion', () => String(deep(60)));
run('overflow', () => { const o = { toString: () => `${o}` }; return String(o); });
run('after-overflow', () => String(ts('ok')));
run('in-generator', () => {
  function* g() {
    yield String(ts('g1'));
    yield `${ts('g2')}`;
    try { yield String({ toString() { throw new RangeError('x'); } }); } catch (e) { yield e.name; }
  }
  return [...g()].join();
});
run('loop', () => {
  let t = '';
  for (let i = 0; i < 5000; i++) {
    const o = { toString: () => (i % 7 === 0 ? {} : 'a' + i), valueOf: () => 'v' + i };
    const bad = { toString() { if (i % 500 === 0) throw new Error('b'); return ''; } };
    try { t = String(o) + `${bad}${o}`; } catch (e) { t = 'caught' + i; }
  }
  return t;
});

// Stack positions.
const trace = (name, f) => { try { f(); log(name, 'no throw'); } catch (e) { log(name, e.constructor.name, where(e)); } };
const bad = { toString() { throw new Error('in toString'); } };
let z = 0;
trace('String', () => {
  z = 1;
  return String(
    bad);
});
trace('template', () => {
  z = 2;
  return `abc ${
    bad}`;
});
trace('rest', () => {
  z = 3;
  return String({ toString: () => ({}), valueOf() { throw new Error('v'); } });
});
trace('typeerror', () => {
  z = 4;
  return String(
    { toString: () => ({}), valueOf: () => ({}) });
});
log('captured', (() => {
  let e;
  const o = { toString() { e = new Error(); return 's'; } };
  z = 6;
  const r = `<${o}>`;
  return where(e) + ' ' + r;
})());

// Methods a getter gives.
const g = {
  k: 'recv',
  get m() { log(' get m'); return function (a, b) { return this.k + a + b; }; },
  get nothing() { return 1; },
  get boom() { throw new Error('getter'); },
  get fail() { return () => { throw new Error('method'); }; },
};
run('getter-method', () => g.m(1, 2));
run('getter-not-function', () => g.nothing());
run('getter-inherited', () => Object.create(g).m(3, 4));
run('getter-loop', () => { let t; const h = { get f() { return () => 1; } }; t = 0; for (let i = 0; i < 20000; i++) t += h.f(); return t; });
run('getter-recursive', () => { let d = 0; const h = { get f() { if (d++ < 50) h.f(); return () => d; } }; return h.f(); });
run('getter-proxy', () => new Proxy({ m: () => 'via' }, { get(t, k) { log(' trap', String(k)); return t[k]; } }).m());
run('getter-other-program', () => { const h = {}; Object.defineProperty(h, 'f', { get: new Function('return () => 8') }); return h.f(); });
trace('getter-boom', () => {
  z = 7;
  g.boom();
});
trace('getter-method-throws', () => {
  z = 8;
  g
    .fail();
});
log('getter-captured', (() => {
  let e;
  const h = { get f() { e = new Error(); return () => 0; } };
  z = 9;
  h.f();
  return where(e);
})());
print(out.join('\n'));

module.exports = lines.join("\n").trimEnd();
