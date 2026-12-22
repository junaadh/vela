// String, Number, Boolean and Object called without `new`, and as callbacks.
const lines = [];
const print = (...a) => { lines.push(a.map(String).join(" ")); };
const glue = Array.prototype.join;
const out = [];
const show = v => typeof v === 'string' ? JSON.stringify(v) : Object.is(v, -0) ? '-0' : typeof v === 'bigint' ? v + 'n' : typeof v === 'object' && v !== null ? Object.prototype.toString.call(v) + '' : String(v);
const log = (...a) => out.push(glue.call(a.map(show), ' | '));
const err = f => { try { log(f()); } catch (e) { log('threw ' + e.constructor.name); } };
const values = () => ['', ' 12 ', '\t\n', '0x1f', '0b11', '0o7', '1_000', 'Infinity', '-Infinity', '-0', '+5', '1e3', '12px', 'é', 'long enough to be a heap string', 0, -0, 1.5, NaN, 1e21, -1e-7, 2 ** 53, true, false, undefined, null, 0n, -5n, 123456789012345678901234567890n, [], [5], [1, 2], [[]], [null], ['0x10'], {}, { toString: () => '7' }, { valueOf: () => 8 }, () => 1];
for (const v of values()) { err(() => String(v)); err(() => Number(v)); err(() => Boolean(v)); err(() => typeof Object(v)); }
// No argument is not undefined; extra arguments do not count.
log(String(), String(undefined), Number(), Number(undefined), Boolean(), typeof Object(), Object() === Object(), String('a', 'b'), Number('1', 2), Boolean(0, 1));
// Symbols.
err(() => String(Symbol())); err(() => String(Symbol(''))); err(() => String(Symbol('d'))); err(() => String(Symbol.iterator));
err(() => Number(Symbol('n'))); err(() => Boolean(Symbol())); err(() => typeof Object(Symbol('o')));
const realSym = Symbol.prototype.toString; Symbol.prototype.toString = () => 'patched'; log(String(Symbol('p'))); Symbol.prototype.toString = realSym;
const o = {}, a = [], f = () => 1; log(Object(o) === o, Object(a) === a, Object(f) === f);
// new still constructs.
const s = new String('ab'), n = new Number('3'), b = new Boolean(0), w = new Object(5);
log(typeof s, s.length, s[1], s instanceof String, typeof n, n + 1, typeof b, !!b, w instanceof Number, new Object(o) === o);
log(Reflect.construct(String, [5]) instanceof String, Reflect.construct(Number, ['2']).valueOf(), typeof Reflect.construct(Boolean, [1]), typeof Reflect.construct(Object, [1]));
class S extends String {} class N extends Number {} class B extends Boolean {} class O extends Object {}
log(new S('xy') instanceof S, new S('xy').length, new N('4') instanceof N, new N('4') + 0, new B(1) instanceof B, new B(0).valueOf(), new O({ k: 1 }) instanceof O, new O({ k: 1 }).k);
class S2 extends String { constructor(x) { super(String(x) + Number('1')); this.extra = Boolean(x); } } log(new S2('q').valueOf(), new S2('q').extra);
const args = [42]; log(String(...args), Number(...['8']), typeof new String(...args), new S(...args) instanceof S);
const B2 = String.bind(null, 'bound'); log(B2(), typeof new B2());
// A receiver does not make a call construct.
const target = {};
log(String.call(target, 5), Number.call(target, '5'), Boolean.call(target, 0), typeof Object.call(target), Object.call(target, o) === o);
log(String.apply({}, [6]), Number.apply(1, ['6']), Reflect.apply(String, {}, [7]), Object.keys(target).length);
log(String.call({}, { toString: () => 'obj' }), Number.call({}, { valueOf: () => 9 }), Boolean.call({}, {}));
const holder = { s: String, n: Number }; log(holder.s(1), holder.n('2'));
// Callbacks.
const list = () => ['1', '2', '3', '', 'x', ' 4 '];
log(glue.call(list().map(String), ','), glue.call(list().map(Number), ','), glue.call(list().map(Boolean), ','), glue.call(list().filter(Boolean), ','), glue.call(list().map(parseInt), ','));
log(glue.call(values().map(Boolean), ','));
log(glue.call(values().filter(Boolean).map(x => typeof x), ','));
log(glue.call([1, 2n, null, undefined, [3, [4]], 'z', Symbol('m')].map(String), ';'));
log(glue.call([1, { toString: () => 'T' }, 3].map(String), ';'));
log(glue.call([1, { valueOf: () => 2 }, '3'].map(Number), ';'));
err(() => [1, Symbol('x')].map(Number)); err(() => [{ toString() { throw new RangeError(); } }].map(String));
log(glue.call([1, 2].map(String, {}), ','), typeof [1].map(String, {})[0], typeof [1].map(Number, {})[0], glue.call([{}, 5].map(String, {}), ','), glue.call([0, 1].filter(Boolean, {}), ','));
log([0, 0, 3].some(Boolean), [1, 0].every(Boolean), [0, '', 7].find(Boolean), [0, '', 7].findIndex(Boolean), [1, 2].forEach(String), [0, 'a'].find(String), [1, 0].every(Number), [0, 0].some(Number));
log([1, 2, 3].reduce(String), [1, 2, 3].reduce(Boolean, 0), [5, 6].reduce(Number, '1'));
const holes = [1, , 3].map(String); log(holes.length, 1 in holes, glue.call(holes, ','));
log([1, , 3].filter(Boolean).length, [, ,].some(Boolean), [, ,].every(Boolean), [, 2].find(Boolean), [, 2].findIndex(Number));
log(glue.call([1, 2].map(Object).map(x => typeof x), ','), [o].map(Object)[0] === o, glue.call(['-1', '2'].map(Math.abs), ','));
// Long loops that collect on the way.
const big = Array.from({ length: 200000 }, (_, i) => i);
const texts = big.map(String); log(texts.length, texts[199999], texts.map(Number).reduce((x, y) => x + y, 0), big.filter(Boolean).length);
// The array changes while a callback list runs.
const grow = [1, 2, 3]; log(glue.call(grow.map(String), ','), grow.length);
print(glue.call(out, '\n'));

module.exports = lines.join("\n").trimEnd();
