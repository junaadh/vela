// Edge cases for task 36: structuredClone, split/search with a RegExp, spread errors.
// Synchronous. Compare with clone_split_spread.node.txt (Node v26.12.1).
'use strict';
const lines = [];
const print = (...values) => lines.push(require('util').format(...values));
const out = (label, f) => {
  try { print(label, f()); }
  catch (e) { print(label, 'throws', e.name, e.message); }
};
const J = JSON.stringify;

// structuredClone: plain graphs
const shared = { n: 1 };
const g = { a: shared, b: shared, list: [shared, , 3, undefined, null], 'x y': 'z', t: true, big: 10n, nan: NaN, z: -0 };
g.self = g;
g.list.push(g.list);
const c = structuredClone(g);
out('keys', () => J(Object.keys(c)));
out('identity', () => J([c !== g, c.a === c.b, c.a !== shared, c.self === c, c.list[0] === c.a, c.list[5] === c.list]));
out('holes', () => J([1 in c.list, 3 in c.list, c.list.length]));
out('values', () => J([c.big === 10n, Number.isNaN(c.nan), Object.is(c.z, -0), c['x y']]));
out('proto', () => J([Object.getPrototypeOf(c) === Object.prototype, Array.isArray(c.list)]));
c.a.n = 2; c.added = 1;
out('writable', () => J([shared.n, c.a.n, c.added, 'added' in g]));
const key = { k: 1 };
const m = new Map([[key, key], ['s', new Set([key, 2, 'two'])], [1, new Date(5)]]);
m.delete('gone');
const holed = new Map([[1, 'a'], [2, 'b'], [3, 'c']]); holed.delete(2);
const cm = structuredClone({ m, again: m, key, holed });
out('map', () => J([cm.m instanceof Map, cm.m === cm.again, cm.m.get(cm.key) === cm.key, cm.m.has(key), cm.m.size]));
out('set', () => J([cm.m.get('s') instanceof Set, cm.m.get('s').has(cm.key), [...cm.m.get('s')].length]));
out('date', () => J([cm.m.get(1) instanceof Date, cm.m.get(1).getTime(), structuredClone(new Date(NaN)).getTime()]));
out('holed map', () => J([...cm.holed]));
const many = new Set(); for (let i = 0; i < 6000; i++) many.add(i);
out('large set', () => structuredClone(many).size);
const frozen = Object.freeze({ a: Object.freeze([1, 2]) });
const cf = structuredClone(frozen);
out('frozen', () => J([Object.isFrozen(cf), Object.isFrozen(cf.a), cf.a.push(3)]));
let deep = {}; for (let i = 0; i < 500; i++) deep = { d: deep };
out('deep', () => { let x = structuredClone(deep), n = 0; while (x.d) { x = x.d; n++; } return n; });
out('proto key', () => { const p = structuredClone(JSON.parse('{"__proto__":{"q":1},"a":2}')); return J([Object.keys(p), Object.getPrototypeOf(p) === Object.prototype]); });
out('int keys', () => J(Object.keys(structuredClone({ b: 1, 2: 'two', 1: 'one', a: 0 }))));

// things that leave the fast path
let log = [];
const getters = { get a() { log.push('a'); return 1; }, b: { get c() { log.push('c'); return 2; } } };
out('getters', () => J([structuredClone(getters), log]));
log = [];
out('getter then function', () => structuredClone({ get a() { log.push('a'); return 1; }, f() {} }));
out('getter log', () => J(log));
out('function', () => structuredClone({ a: 1, f: Math.max }));
out('symbol value', () => structuredClone([Symbol('s')]));
out('symbol key', () => J(Reflect.ownKeys(structuredClone({ [Symbol('s')]: 1, a: 2 }))));
out('non-enumerable', () => J(Reflect.ownKeys(structuredClone(Object.defineProperty({ a: 1 }, 'h', { value: 2 })))));
out('array props', () => { const a = [1, 2]; a.extra = { q: 1 }; return J(Object.entries(structuredClone(a))); });
out('class', () => { class P { constructor() { this.x = 1; } } const p = structuredClone([new P()])[0]; return J([p, p instanceof P]); });
out('null proto', () => { const n = Object.create(null); n.a = 1; return J([structuredClone(n), Object.getPrototypeOf(structuredClone(n)) === Object.prototype]); });
out('weakmap', () => structuredClone({ w: new WeakMap() }));
out('promise', () => structuredClone([Promise.resolve(1)]));
out('proxy', () => structuredClone({ p: new Proxy({}, {}) }));
out('proxy array', () => structuredClone([new Proxy([], {})]));
out('arguments', () => J(structuredClone((function () { return arguments; })(1, 2))));
out('boxed', () => J([typeof structuredClone({ n: new Number(3) }).n]));
out('boxed reproto', () => structuredClone([Object.setPrototypeOf(new Number(3), Object.prototype)])[0].valueOf());
out('date reproto', () => Object.prototype.toString.call(structuredClone([Object.setPrototypeOf(new Date(1), Object.prototype)])[0]));
out('typed', () => J(Array.from(structuredClone({ t: new Uint8Array([1, 2]) }).t)));
out('error', () => { const e = structuredClone({ e: new RangeError('r') }).e; return J([e.name, e.message, e instanceof RangeError]); });
out('regexp', () => String(structuredClone({ r: /a/gi }).r));
out('math', () => J(structuredClone({ m: Math }).m));
out('math alone', () => J(structuredClone(Math)));
out('date with prop', () => { const d = new Date(1); d.p = 1; return J([structuredClone(d).p, structuredClone(d).getTime()]); });
out('map subclass', () => { class M extends Map {} const r = structuredClone(new M([[1, 2]])); return J([r instanceof M, r instanceof Map, r.size]); });
out('options', () => J(structuredClone({ a: 1 }, {})));

// split with a RegExp
const show = (s, r, l) => out('split ' + J(s) + ' ' + r + ' ' + l, () => J([s.split(r, l), RegExp.$1, RegExp.$2]));
for (const [s, r] of [['a,b,,c,', /,/], [',a', /,/], ['', /,/], ['', /x*/], ['', /(y)?/], ['abc', /x*/], ['abc', /b*/], ['aaa', /a*/], ['abbbc', /b*/],
  ['a1b2c', /(\d)/], ['a1b', /(\d)(x)?/], ['ab', /(?:)/], ['ab', /(?=b)/], ['abab', /$/], ['abab', /^/], ['a\nb\nc', /^/m], ['a\nb\nc', /$/m],
  ['\u{1F600}x', /(?:)/], ['\u{1F600}x', /(?:)/u], ['aXbxc', /x/i], ['aXbxc', /x/g], ['a.b.c', /\./], ['héllo wörld', /(ö)/], ['one two  three', /\s+/], ['abc', /(?<g>b)/], ['aaa', /a/y], ['abc', /b/d]]) {
  show(s, r);
}
for (const l of [0, 1, 2, 3, 4, -1, 1.5, NaN]) show('a1b2c3d', /(\d)/, l);
const kept = /,/g; kept.lastIndex = 2;
out('lastIndex split', () => J(['a,b,c'.split(kept), kept.lastIndex]));
out('string limit', () => J('a,b,c'.split(/,/, '2')));

// search
const s = /(c)/g; s.lastIndex = 3;
out('search', () => J(['abcabc'.search(/c/), 'abc'.search(/z/), 'abcabc'.search(s), s.lastIndex, RegExp.$1, 'abc'.search(/b/y), 'abc'.search(/a/y), 'abc'.search('b'), 'abc'.search()]));
out('search object lastIndex', () => { const r = /b/; let n = 0; r.lastIndex = { valueOf() { n++; return 0; } }; return J(['abc'.search(r), n, typeof r.lastIndex]); });
out('search frozen', () => 'abc'.search(Object.freeze(/b/)));

// patched
const own = /,/; own.exec = function (t) { log.push('own'); return RegExp.prototype.exec.call(this, t); };
log = [];
out('own exec search', () => J(['a,b'.search(own), log]));
const realExec = RegExp.prototype.exec;
RegExp.prototype.exec = function (t) { log.push(this.flags + this.lastIndex); return realExec.call(this, t); };
log = [];
out('patched exec split', () => J(['a,b'.split(/,/), log.length]));
log = [];
out('patched exec search', () => J(['a,b'.search(/,/), log]));
RegExp.prototype.exec = realExec;
const species = Object.getOwnPropertyDescriptor(RegExp, Symbol.species);
Object.defineProperty(RegExp, Symbol.species, { configurable: true, get() { log.push('species'); return function () { return /;/y; }; } });
log = [];
out('patched species', () => J(['a,b;c'.split(/,/), log]));
Object.defineProperty(RegExp, Symbol.species, species);
out('restored species', () => J('a,b;c'.split(/,/)));
const ctor = /,/; ctor.constructor = { [Symbol.species]: function () { return /b/y; } };
out('own constructor', () => J('abc'.split(ctor)));
const flags = Object.getOwnPropertyDescriptor(RegExp.prototype, 'flags');
Object.defineProperty(RegExp.prototype, 'flags', { configurable: true, get() { log.push('flags'); return 'i'; } });
log = [];
out('patched flags', () => J(['aXbxc'.split(/x/), log.length > 0]));
Object.defineProperty(RegExp.prototype, 'flags', flags);
const sym = RegExp.prototype[Symbol.search];
RegExp.prototype[Symbol.search] = () => 'mine';
out('patched Symbol.search', () => J('abc'.search(/b/)));
RegExp.prototype[Symbol.search] = sym;

// spread errors: the sole, last spread
function f(...a) { return a.length; }
class C { constructor(...a) { this.n = a.length; } }
let u, n = null; const o = { m: f, k: 5 };
out('e1', () => f(...5));
out('e2', () => f(1, ...{}));
out('e3', () => f(...u));
out('e4', () => f(1, ...n));
out('e5', () => new C(...5));
out('e6', () => new C(1, ...u));
out('e7', () => o.m(...o.k));
out('e8', () => o.m(...o.none));
out('e9', () => f(...true));
out('e10', () => f(...{ [Symbol.iterator]: 1 }));
out('e11', () => f(...{ [Symbol.iterator]() { return 1; } }));
out('e12', () => Math.max(...5));
out('e14', () => f(...null));
out('e15', () => f(...'ab'));
out('e16', () => f(...new Set([1, 2, 3])));
let reads = 0;
out('e17', () => f(...{ get [Symbol.iterator]() { reads++; return undefined; } }));
out('e18', () => reads);
out('e19', () => [...5]);

module.exports = lines.join('\n');
