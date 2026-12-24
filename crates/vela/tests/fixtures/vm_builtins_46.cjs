(() => {
const out = [];
const t = (name, f) => { try { const r = f(); out.push(name + ' ' + (typeof r === 'string' ? r : JSON.stringify(r, (k, v) => v === undefined ? 'undef' : typeof v === 'symbol' ? String(v) : v))); } catch (e) { out.push(name + ' ' + e.constructor.name + ': ' + e.message); } };
const a = () => [1, 2, 3, 4, 5, 6];
const terms = { toArray: (i) => i.toArray(), forEach: (i) => { const s = []; const r = i.forEach((v, n) => s.push([v, n])); return [s, r]; }, reduce: (i) => i.reduce((x, v, n) => x + ':' + v + '.' + n, 'r'), reduceNoInit: (i) => i.reduce((x, v, n) => x + ':' + v + '.' + n), some: (i) => i.some((v) => v > 3), every: (i) => i.every((v) => v < 3), find: (i) => i.find((v) => v > 2) };
for (const [name, f] of Object.entries(terms)) {
  t(name + ' chain', () => { const log = []; const r = f(a().values().filter((v, n) => (log.push('f' + v + '.' + n), v % 2 === 0)).map((v, n) => (log.push('m' + v + '.' + n), v * 10)).drop(1).take(2)); return [r, log]; });
  t(name + ' empty', () => f([].values().map((v) => v)));
  t(name + ' take0', () => { let c = 0; const r = f(a().values().map((v) => { c++; return v; }).take(0)); return [r, c]; });
  t(name + ' holes', () => f([1, , 3].values().map((v) => v)));
  t(name + ' after', () => { const h = a().values().map((v) => v); const src = a().values(); const g = src.map((v) => v); f(g); return [g.next(), src.next()]; });
  t(name + ' source after take', () => { const src = a().values(); f(src.take(2)); return src.next(); });
  t(name + ' grow', () => { const x = [1, 2]; const r = f(x.values().map((v) => { if (x.length < 5) x.push(v + 10); return v; })); return [r, x]; });
  t(name + ' shrink', () => { const x = a(); return f(x.values().map((v) => { x.length = 2; return v; })); });
  t(name + ' throw', () => { const src = a().values(); const g = src.map(() => { throw new RangeError('boom'); }); try { f(g); } catch (e) { return [e.message, g.next(), src.next()]; } return 'no throw'; });
  t(name + ' reenter', () => { const g = a().values().map((v) => g.next()); return f(g); });
  t(name + ' reenter source', () => { const src = a().values(); return f(src.map((v) => [v, src.next().value])); });
}
t('not fn', () => a().values().map(1));
t('terminal not fn', () => { const src = a().values(); const g = src.map((v) => v); try { g.forEach(1); } catch (e) { return [e.message, g.next(), src.next()]; } });
t('patched next', () => { const p = Object.getPrototypeOf([][Symbol.iterator]()); const was = p.next; let c = 0; p.next = function () { c++; return was.call(this); }; const r = a().values().map((v) => v).toArray(); p.next = was; return [r, c]; });
t('patched mid', () => { const p = Object.getPrototypeOf([][Symbol.iterator]()); const was = p.next; let c = 0; const r = a().values().map((v) => { p.next = function () { c++; return was.call(this); }; return v; }).toArray(); p.next = was; return [r, c]; });
t('own next', () => { const s = a().values(); let c = 0; const was = s.next; s.next = function () { c++; return was.call(this); }; return [s.map((v) => v).toArray(), c]; });
t('return added', () => { const p = Object.getPrototypeOf([][Symbol.iterator]()); let c = 0; p.return = () => { c++; return {}; }; const r = a().values().take(1).toArray(); delete p.return; return [r, c]; });
t('partly used', () => { const g = a().values().map((v) => v * 2); g.next(); return g.toArray(); });
t('used source', () => { const s = a().values(); s.next(); return s.filter(() => true).toArray(); });
t('this in callback', () => a().values().map(function () { return this === undefined || this === globalThis; }).toArray());
t('callback args', () => a().values().map((...x) => x.length).filter((...x) => x.length === 2).reduce((...x) => x.length));
try { a().values().map((v) => v).forEach(function cb() { throw new Error('in cb'); }); } catch (e) { out.push('stack ' + e.stack.split('\n').filter((l) => !l.includes('Iterator.next')).slice(0, 3).map((l) => l.trim().replace(/\(?[^ (]*[\\/](vm_builtins_46[^)]*)\)?/, '($1)')).join(' | ')); }
try { a().values().map(function mapper() { throw new Error('in map'); }).toArray(); } catch (e) { out.push('stack map ' + e.stack.split('\n').filter((l) => !l.includes('Iterator.next')).slice(0, 3).map((l) => l.trim().replace(/\(?[^ (]*[\\/](vm_builtins_46[^)]*)\)?/, '($1)')).join(' | ')); }
t('native mapper', () => a().values().map(Number).toArray());
t('native mapper throws', () => { const g = ['1', '{'].values().map(JSON.parse); try { g.toArray(); } catch (e) { return [e.constructor.name, g.next()]; } });
t('native terminal throws', () => { const g = ['{'].values().map((v) => v); try { g.forEach(JSON.parse); } catch (e) { return [e.constructor.name, g.next()]; } });
t('source return on native throw', () => { const src = ['{'].values(); let c = 0; src.return = () => { c++; return {}; }; try { src.map(JSON.parse).toArray(); } catch (e) { return [e.constructor.name, c]; } });
t('source return on throw', () => { const src = a().values(); let c = 0; src.return = () => { c++; return {}; }; try { src.map((v) => v).forEach(() => { throw new Error('x'); }); } catch (e) { return [e.message, c]; } });
t('source return on getter throw', () => { const x = [1, 2]; Object.defineProperty(x, 1, { get() { throw new Error('g'); } }); const src = x.values(); let c = 0; src.return = () => { c++; return {}; }; const g = src.map((v) => v); try { g.toArray(); } catch (e) { return [e.message, c, g.next()]; } });
t('reduce empty', () => [].values().reduce((x) => x));
t('reduce undefined init', () => [].values().reduce((x) => x, undefined));
console.log(out.join('\n'));
})();
(() => {
'use strict';
const out = [];
const t = (name, f) => { try { f(); out.push(name + ' ok'); } catch (e) { out.push(name + ' ' + e.constructor.name + ': ' + e.message); } };
class C {}
class TS { toString() { return 'x'; } }
const make = {
  plain: () => ({}), klass: () => new C(), ownClassToString: () => new TS(), array: () => [1], fn: () => function f() {}, arrow: () => () => 1, cls: () => class K {}, native: () => Math.max, bound: () => function g() {}.bind(null),
  error: () => new RangeError('m'), errorEmpty: () => new Error(), errorProto: () => Object.create(Error.prototype), errorNamed: () => { const e = new Error('m'); e.name = 'N'; return e; }, errorNameGetter: () => { const e = new Error('m'); Object.defineProperty(e, 'name', { get() { out.push('GETTER'); return 'G'; } }); return e; },
  ownToString: () => ({ toString() { return 's'; } }), tag: () => ({ [Symbol.toStringTag]: 'Foo' }), tagOwnToString: () => ({ [Symbol.toStringTag]: 'Foo', toString() {} }), nul: () => Object.create(null), nulTag: () => Object.assign(Object.create(null), { [Symbol.toStringTag]: 'Foo' }),
  map: () => new Map(), date: () => new Date(0), regexp: () => /a/g, strObj: () => new String('s'), numObj: () => new Number(1), boolObj: () => new Boolean(true), symObj: () => Object(Symbol('q')), bigObj: () => Object(1n), args: () => (function () { return arguments; })(), math: () => Math, json: () => JSON, global: () => globalThis, typed: () => new Uint8Array(1), promise: () => Promise.resolve(), weak: () => new WeakMap(), gen: () => (function* () {})(), genfn: () => function* gg() {}, asyncfn: () => async () => {},
  noCtor: () => { class D {} const d = new D(); delete D.prototype.constructor; return d; }, ctorGetter: () => Object.create({ get constructor() { out.push('GETTER'); return C; } }), ctorReplaced: () => { const o = new C(); o.constructor = function Z() {}; return o; }, ctorData: () => ({ constructor: 'no' }), anon: () => new (class {})(), inherit: () => Object.create(new C()), arrayNullProto: () => Object.setPrototypeOf([1], null), arraySub: () => new (class A2 extends Array {})(1), proxy: () => new Proxy({}, {}), proxyArr: () => new Proxy([], {}), proxyFn: () => new Proxy(function pf() {}, {}),
};
for (const [name, mk] of Object.entries(make)) {
  t(name + ' getterOnly', () => { const o = mk(); Object.defineProperty(o, 'zz', { get() { return 1; }, configurable: true }); o.zz = 2; });
  t(name + ' readOnly', () => { const o = mk(); Object.defineProperty(o, 'zz', { value: 1, configurable: true }); o.zz = 2; });
  t(name + ' undeletable', () => { const o = mk(); Object.defineProperty(o, 'zz', { value: 1 }); delete o.zz; });
  t(name + ' notExtensible', () => { const o = mk(); Object.preventExtensions(o); o.zz = 1; });
}
t('pop sealed', () => Object.seal([1]).pop());
t('pop frozen', () => Object.freeze([]).pop());
t('push frozen', () => Object.freeze([]).push(1));
t('shift sealed', () => Object.seal([1]).shift());
t('splice sealed', () => Object.seal([1]).splice(0, 1));
console.log(out.join('\n'));
})();
(() => {
'use strict';
const t = (name, mk) => { try { const o = mk(); o.zz = 2; console.log(name, 'ok'); } catch (e) { console.log(name, e.message); } };
const g = (o) => { Object.defineProperty(o, 'zz', { get() { return 1; }, configurable: true }); return o; };
class C {}
const er = (f) => () => { const e = new Error('m'); f(e); return g(e); };
t('name number', er((e) => { e.name = 5; }));
t('name undefined', er((e) => { e.name = undefined; }));
t('name empty', er((e) => { e.name = ''; }));
t('message number', er((e) => { e.message = 5; }));
t('message getter', er((e) => { Object.defineProperty(e, 'message', { get() { return 'G'; } }); }));
t('error own toString', er((e) => { e.toString = () => 'x'; }));
t('error null proto', er((e) => { Object.setPrototypeOf(e, null); }));
t('error object proto', er((e) => { Object.setPrototypeOf(e, Object.prototype); }));
t('plain with error toString', () => g({ toString: Error.prototype.toString, name: 'P', message: 'q' }));
t('proxy of instance', () => new Proxy(g(new C()), {}));
t('proxy of error', () => new Proxy(g(new Error('m')), {}));
t('proxy of proxy array', () => new Proxy(new Proxy(g([1]), {}), {}));
t('proxy traps', () => new Proxy(g({}), { get() { console.log('TRAP get'); return undefined; }, getPrototypeOf() { console.log('TRAP proto'); return null; } }));
t('revoked', () => { const r = Proxy.revocable(g({}), {}); const o = Object.create(null); Object.defineProperty(o, 'zz', { get() { return 1; } }); return o; });
t('own tag getter', () => g({ get [Symbol.toStringTag]() { console.log('GETTER'); return 'T'; }, toString: 1 }));
t('typed subclass', () => g(new (class U extends Uint8Array {})(1)));
t('dataview', () => g(new DataView(new ArrayBuffer(1))));
t('buffer', () => g(new ArrayBuffer(1)));
t('Object.prototype-like', () => g(Object.create(Date.prototype)));
t('ctor bound', () => g({ constructor: C.bind(null) }));
t('ctor proxy', () => g({ constructor: new Proxy(C, {}) }));
})();
(() => {
const util = require('util');
const out = [];
for (const [name, a] of [['mapped', (function (x) { return arguments; })(1, 2)], ['strict', (function (x) { 'use strict'; return arguments; })(1, 2)], ['empty', (function () { return arguments; })()]]) {
  const t = (k, f) => { try { out.push(name + ' ' + k + ' ' + JSON.stringify(f())); } catch (e) { out.push(name + ' ' + k + ' ' + e.constructor.name + ': ' + e.message); } };
  t('ownKeys', () => Reflect.ownKeys(a).map(String));
  t('names', () => [Object.getOwnPropertyNames(a), Object.getOwnPropertySymbols(a).map(String), Object.keys(a)]);
  t('toString', () => [Object.prototype.toString.call(a), String(a), a + '']);
  t('tag', () => [typeof a[Symbol.toStringTag], Symbol.toStringTag in a, Object.getOwnPropertyDescriptor(a, Symbol.toStringTag) === undefined]);
  t('types', () => [util.types.isArgumentsObject(a), util.types.isArgumentsObject(new Proxy(a, {})), util.types.isArgumentsObject(Object.create(a)), util.types.isArgumentsObject({ [Symbol.toStringTag]: 'Arguments' })]);
  t('proxy', () => [Object.prototype.toString.call(new Proxy(a, {})), Object.prototype.toString.call(Object.create(a))]);
  t('inspect', () => [util.inspect(a), util.inspect(a, { showHidden: true })]);
  t('clone', () => { const c = structuredClone(a); return [Object.prototype.toString.call(c), c]; });
  t('spread', () => [[...a], Array.from(a), Object.assign({}, a), { ...a }]);
  t('deepEqual', () => [util.isDeepStrictEqual(a, a), util.isDeepStrictEqual(a, { ...a })]);
  t('freeze', () => { const b = (function () { return arguments; })(1); Object.freeze(b); return [Object.isFrozen(b), Reflect.ownKeys(b).map(String)]; });
  t('user tag', () => { a[Symbol.toStringTag] = 'x'; const r = [Object.prototype.toString.call(a), String(a), util.types.isArgumentsObject(a)]; delete a[Symbol.toStringTag]; return [...r, Object.prototype.toString.call(a)]; });
}
console.log(out.join('\n'));
})();
(() => {
const out = [];
const t = (name, f) => { try { out.push(name + ' ' + JSON.stringify(f(), (k, v) => typeof v === 'bigint' ? v + 'n' : typeof v === 'symbol' ? String(v) : typeof v === 'function' ? 'fn ' + v.name : v === undefined ? 'undef' : v)); } catch (e) { out.push(name + ' ' + e.constructor.name + ': ' + e.message); } };
const s = Symbol('s');
class C { static x = 1; }
const objs = () => ({ plain: { b: 2, 1: 'one', a: 1, [s]: 3, 0: 'z' }, frozen: Object.freeze({ a: 1 }), sealed: Object.preventExtensions({ a: 1 }), child: Object.create({ a: 'up' }), nul: Object.create(null), accessor: { get a() { return 'got'; }, set a(v) {} }, array: [1, 2], arrayProtoChild: Object.create([7]), fn: function f() {}, fnProtoChild: Object.create(function named() {}), cls: C, str: new String('hi'), typed: new Uint8Array(2), proxy: new Proxy({ a: 1 }, {}), math: Math, arrayProto: Array.prototype, objectProto: Object.prototype, args: (function (x) { return arguments; })(1), global: globalThis, map: new Map() });
const keys = ['a', '0', 0, -0, 'length', 'name', '__proto__', s, null, undefined, 1n, true, 'zz'];
for (const n of Object.keys(objs())) {
  t(n + ' get', () => keys.map((k) => { const v = Reflect.get(objs()[n], k); return typeof v === 'object' && v ? 'obj' : v; }));
  t(n + ' has', () => keys.map((k) => Reflect.has(objs()[n], k)));
  if (n !== 'global') {
    t(n + ' set', () => ['a', '0', 'zz', s, 'length', '__proto__'].map((k) => { const o = objs()[n]; const r = Reflect.set(o, k, k === '__proto__' ? null : 9); const d = Object.getOwnPropertyDescriptor(o, k); return [r, d && ('value' in d ? d.value : 'acc'), d && d.writable]; }));
    t(n + ' ownKeys', () => { const keys = Reflect.ownKeys(objs()[n]).map(String); return n.endsWith('Proto') ? keys.sort() : keys; });
    t(n + ' proto', () => { const p = Reflect.getPrototypeOf(objs()[n]); return [p === null, p === Object.prototype, p === Function.prototype, p === Array.prototype, p && Reflect.ownKeys(p).length > 3]; });
  }
}
for (const bad of [1, 'x', null, undefined]) for (const m of ['get', 'set', 'has', 'ownKeys', 'getPrototypeOf']) t('bad ' + m + ' ' + bad, () => Reflect[m](bad, 'a'));
t('key object', () => { const log = []; return [Reflect.get({ k: 1 }, { toString() { log.push('s'); return 'k'; } }), log]; });
t('receiver', () => [Reflect.get({ get a() { return this.b; } }, 'a', { b: 5 }), Reflect.set({}, 'a', 1, Object.freeze({}))]);
t('bigint mul', () => [2n ** 40n * (2n ** 40n), -(1n << 46n) * (1n << 46n), 0n * -5n, (2n ** 63n - 1n) * (2n ** 63n - 1n), 123456789012n * -987654321098n]);
for (const C2 of [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array]) {
  const big = C2 === BigInt64Array || C2 === BigUint64Array;
  for (const v of big ? [1n, -1n, true, 1, '2', undefined] : [1, -1.5, 300, NaN, null, undefined, '7', true, 1n])
    t(C2.name + ' fill ' + String(v) + typeof v, () => [Array.from(new C2(4).fill(v)), Array.from(new C2(4).fill(v, 1, -1)), Array.from(new C2(4).fill(v, '2', null))]);
  t(C2.name + ' slice', () => { const a = new C2(big ? [1n, 2n, 3n, 4n] : [1, 2, 3, 4]); return [[], [1], [-2], [1, 3], [3, 1], ['1', null], [NaN, Infinity]].map((r) => { const b = a.slice(...r); return [b.constructor.name, Array.from(b), b.buffer !== a.buffer]; }); });
}
t('slice offset', () => { const b = new ArrayBuffer(8); new Uint8Array(b).set([0, 1, 2, 3, 4, 5, 6, 7]); return Array.from(new Uint16Array(b, 2, 2).slice()); });
t('slice species', () => { class S extends Uint8Array {} return [new S(3).slice().constructor.name]; });
t('slice own ctor', () => { const a = new Uint8Array(3); a.constructor = { [Symbol.species]: Int16Array }; return a.slice().constructor.name; });
t('slice detached in start', () => { const a = new Uint8Array(4); return a.slice({ valueOf() { a.buffer.transfer(); return 0; } }).length; });
t('slice species patched', () => { const d = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array), Symbol.species); Object.defineProperty(Uint8Array, Symbol.species, { value: Int32Array, configurable: true }); const r = new Uint8Array(2).slice().constructor.name; delete Uint8Array[Symbol.species]; return r; });
t('fill detached', () => { const a = new Uint8Array(4); a.buffer.transfer(); a.fill(1); });
t('slice detached', () => { const a = new Uint8Array(4); a.buffer.transfer(); a.slice(); });
console.log(out.join('\n'));
})();
