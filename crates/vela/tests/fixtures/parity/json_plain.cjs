// JSON.stringify of plain data, and of what is not quite plain.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.map(String).join(' ')) };
const out = [];
const log = (...a) => out.push(a.join(' '));
const show = (r) => (r === undefined ? 'undefined' : typeof r + ' ' + r);
const run = (name, f) => {
  try {
    log(name, show(f()));
  } catch (e) {
    log(name, 'threw', e.constructor.name, e.message.split('\n').join(' / '));
  }
};
const s = (name, v) => run(name, () => JSON.stringify(v));
const ch = (...codes) => String.fromCharCode(...codes);

// Primitives.
for (const [n, v] of [['undef', undefined], ['null', null], ['true', true], ['false', false], ['int', 42], ['neg', -7],
  ['negzero', -0], ['frac', 0.1 + 0.2], ['big-exp', 1e21], ['small-exp', 1e-7], ['nan', NaN], ['inf', Infinity], ['ninf', -Infinity],
  ['str', 'abc'], ['empty', ''], ['esc', '"\\' + ch(8, 9, 10, 12, 13, 0, 31, 127, 11)], ['lone-hi', ch(0xd800)], ['lone-lo', 'a' + ch(0xdc00) + 'b'],
  ['pair', ch(0xd83d, 0xde00)], ['swapped', ch(0xde00, 0xd83d)], ['wide', ch(0x4e16, 0x754c) + ' "x"'], ['long', 'x'.repeat(40) + '"'], ['rope', 'a'.repeat(20) + 'b'.repeat(20)],
  ['sym', Symbol('q')], ['bigint', 1n], ['fn', () => 1], ['class', class {}]]) s(n, v);
run('no-args', () => JSON.stringify());

// Plain objects and arrays, and reuse of what one call leaves for the next.
const plain = { a: 1, b: 2, c: 3 };
for (let i = 0; i < 3; i++) s('plain' + i, plain);
s('nested', { a: [1, { b: 'c', d: [] }, {}], e: { f: { g: null } } });
s('int-keys', { b: 1, 10: 2, 2: 3, a: 4, 0: 5, '-1': 6, '01': 7, 4294967295: 8, 4294967294: 9 });
s('odd-keys', { 'a"b': 1, ['c' + ch(10)]: 2, [ch(0xd800)]: 3, [ch(0x4e16)]: 4, '': 5, __x: 6 });
s('wide-then', { k: ch(0x4e16) });
s('narrow-after', { k: 'v' });
s('left-out', { u: undefined, f() {}, s: Symbol(), k: 1, [Symbol('key')]: 2 });
s('all-left-out', { u: undefined, f() {} });
s('array-null', [undefined, () => 1, Symbol(), NaN, -0, Infinity, null]);
s('holes', [1, , 3]);
s('hole-array', new Array(3));
s('null-proto', Object.assign(Object.create(null), { a: 1 }));
s('frozen', Object.freeze({ a: Object.seal([1]) }));
s('non-enumerable', Object.defineProperty({ a: 1 }, 'h', { value: 2 }));
const deleted = { a: 1, b: 2, c: 3 };
delete deleted.b;
s('deleted', deleted);
s('same-shape', [{ x: 1, y: 2 }, { x: 3, y: 4 }, { y: 5, x: 6 }]);
const many = {};
for (let i = 0; i < 200; i++) many['k' + i] = i;
s('many-keys', many);
s('after-many', plain);
const big = [];
for (let i = 0; i < 20000; i++) big.push({ id: i, name: 'item' + i });
run('large', () => { const t = JSON.stringify(big); return t.length + ' ' + t.slice(-30); });
s('after-large', plain);
run('large-declines-late', () => { let n = 0; const t = JSON.stringify([...big, { toJSON() { n++; return 'z'; } }]); return t.length + ' ' + n; });

// Handed over: getters, toJSON and proxies run exactly once each.
s('getter', { a: 1, get b() { log(' get b'); return 2; }, c: 3 });
s('late-getter', [plain, { x: { get y() { log(' get y'); return 'y'; } } }]);
s('toJSON', { toJSON(k) { log(' toJSON', JSON.stringify(k), arguments.length); return { v: 1 }; } });
s('toJSON-nested', { p: [{ toJSON(k) { log(' toJSON', k); return k; } }] });
s('toJSON-not-fn', { toJSON: 1, a: 2 });
s('proxy', new Proxy({ a: 1 }, { get(t, k) { log(' trap get', String(k)); return t[k]; } }));
s('proxy-inside', { p: new Proxy([1], {}) });
for (const [name, proto, v] of [
  ['Object', Object.prototype, { a: {} }], ['Array', Array.prototype, { a: [1] }],
  ['String', String.prototype, 'str'], ['Number', Number.prototype, [5]],
  ['Boolean', Boolean.prototype, true], ['BigInt', BigInt.prototype, { n: 5n }],
  ['Function', Function.prototype, [() => 1]], ['Symbol', Symbol.prototype, Symbol('t')],
]) {
  proto.toJSON = function () { log(' ' + name + '.toJSON', typeof this); return name + '!'; };
  s('proto-' + name, v);
  s('proto-' + name + '-plain', { k: 'v', n: 1 });
  delete proto.toJSON;
  s('restored-' + name, [1, 'a', {}]);
}
Object.defineProperty(Object.prototype, 'toJSON', { configurable: true, get() { log(' get proto toJSON'); return undefined; } });
s('proto-getter', { a: [{}] });
delete Object.prototype.toJSON;
Array.prototype[1] = 'inherited';
s('inherited-index', [0, , 2]);
delete Array.prototype[1];

// Other objects.
class P { constructor() { this.x = 1; } get y() { return 2; } }
class Q { x = 1; toJSON() { return 'Q'; } }
s('class', new P());
s('class-toJSON', [new Q()]);
s('map-set', { m: new Map([[1, 2]]), s: new Set([1]), w: new WeakMap() });
s('boxed', [new Number(3), new String('s'), new Boolean(false), Object(Symbol('b'))]);
run('boxed-bigint', () => JSON.stringify([Object(2n)]));
s('date', { d: new Date(0), bad: new Date(NaN) });
s('date-alone', new Date(86400000));
s('regexp-error', [/r/g, new Error('e')]);
s('typed', new Uint8Array([1, 2]));
s('args', (function () { return arguments; })(1, 2));
s('raw', JSON.rawJSON ? { r: JSON.rawJSON('1e1000') } : null);
const named = [1, 2];
named.extra = 3;
s('array-props', named);
class A extends Array {}
s('subclass-array', A.from([1, 2]));
s('custom-proto', Object.create({ inherited: 1 }));
run('patched-date', () => {
  const d = Date.prototype.toISOString;
  Date.prototype.toISOString = () => 'patched';
  const r = JSON.stringify([new Date(0)]);
  Date.prototype.toISOString = d;
  return r + JSON.stringify([new Date(0)]);
});

// Errors.
const cycle = { a: {} };
cycle.a.back = cycle;
s('cycle', cycle);
const arr = [1];
arr.push({ arr });
s('cycle-array', arr);
s('shared-not-cycle', [plain, plain, { plain }]);
s('bigint-inside', { a: [1, 2n] });
s('after-errors', plain);
const deep = (n) => { let v = 1; for (let i = 0; i < n; i++) v = [v]; return v; };
for (const n of [63, 64, 65, 500]) run('deep' + n, () => JSON.stringify(deep(n)).length);
s('after-deep', plain);

// Replacer and space, and other ways of calling.
run('replacer-undefined', () => JSON.stringify(plain, undefined, undefined));
run('replacer-null', () => JSON.stringify(plain, null, null));
run('replacer-0', () => JSON.stringify(plain, 0));
run('replacer-fn', () => JSON.stringify(plain, (k, v) => (k === 'b' ? undefined : v)));
run('replacer-list', () => JSON.stringify(plain, ['c', 'a']));
run('space-num', () => JSON.stringify(plain, null, 2));
run('space-str', () => JSON.stringify([1], undefined, '--'));
run('space-0', () => JSON.stringify(plain, null, 0));
run('value-call', () => { const f = JSON.stringify; return f(plain) + f('x') + f(1); });
run('call', () => JSON.stringify.call(null, plain));
run('apply', () => JSON.stringify.apply(123, [plain]));
run('bind', () => JSON.stringify.bind(null, plain)());
run('spread', () => JSON.stringify(...[plain]));
run('map', () => [1, 'a', plain, undefined].map(JSON.stringify).join('|'));
run('forEach', () => { const r = []; [plain].forEach((v) => r.push(JSON.stringify(v))); return r.join(); });
run('new', () => new JSON.stringify(plain));
run('name', () => JSON.stringify.name + ' ' + JSON.stringify.length + ' ' + Object.getOwnPropertyNames(JSON.stringify).join());
run('parse-roundtrip', () => JSON.stringify(JSON.parse('{"b":[1,{"c":"d"}],"1":2}')));
run('loop-gc', () => { let t; for (let i = 0; i < 20000; i++) t = JSON.stringify({ i, s: 'v' + i, ['k' + (i % 50)]: [i] }); return t; });
console.log(out.join('\n'));
}
module.exports = lines.join('\n').trimEnd();
