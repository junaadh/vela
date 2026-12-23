// A queue's array starts later with each `shift`: its elements against a plain copy.
(function () {
  let seed = 7;
  const next = (n) => { seed = (seed * 1103515245 + 12345) % 2147483648; return Math.floor(seed / 65536) % n; };
  for (const size of [3, 17, 40, 200, 1500, 5000]) {
    const queue = Array.from({ length: size }, (_, i) => i);
    let first = 0, last = size, sum = 0, bad = 0;
    const keep = [];
    for (let step = 0; step < size * 6; step++) {
      const what = next(16);
      if (what < 8) { const got = queue.shift(); if (first < last ? got !== first++ : got !== undefined) bad++; }
      else if (what < 15) queue.push(last++);
      else if (queue.length > 0) { sum += queue[queue.length - 1] + queue.length; if (queue[0] !== first) bad++; }
      if (step % 97 === 0) keep.push([step, step, step]);
    }
    if (!queue.every((x, i) => x === first + i)) bad++;
    queue.unshift('a', 'b'); queue.splice(1, 1); queue.length += 2;
    console.log('queue', size, bad, sum, queue.length, queue[0], queue.slice(1).findIndex((x) => x === undefined), keep.every((k) => k[0] === k[2]));
    const before = queue.length;
    while (queue.length > 3) queue.shift();
    const holes = [, 1, , 2, , ...Array(size % 50)];
    delete holes[7];
    const took = [holes.shift(), holes.shift(), holes.unshift('u', 'v'), holes.splice(1, 2, 'w')];
    console.log(before, JSON.stringify(took), holes.length, Object.keys(holes).join());
    queue.push(1, 2, 3, 4, 5, 6, 7, 8, 9);
    console.log(JSON.stringify(queue));
  }
})();
// typedset
(function () {
const out = [];
const t = (name, f) => { try { const r = f(); out.push(name + ' ' + (typeof r === 'string' ? r : JSON.stringify(r, (k, v) => typeof v === 'bigint' ? v + 'n' : typeof v === 'symbol' ? String(v) : v === undefined ? 'undef' : Object.is(v, -0) ? '-0' : typeof v === 'number' && !isFinite(v) ? String(v) : v))); } catch (e) { out.push(name + ' ' + e.constructor.name + (e.code ? ' ' + e.code : '') + ': ' + e.message); } };
const stack = (name, f) => { try { f(); out.push(name + ' no throw'); } catch (e) { out.push(name + ' ' + e.stack.split('\n').slice(0, 3).map((l) => l.trim().replace(/\(?[^ (]*[\\/](paths45[^)]*)\)?/, '($1)')).join(' | ')); } };
const src = () => new Float64Array([1.5, -1, 256, NaN, -0]);
for (const K of [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint32Array, Float32Array, Float64Array, Float16Array]) {
  t(K.name + ' typed', () => { const a = new K(8); const r = a.set(src(), 2); return [r, Array.from(a)]; });
  t(K.name + ' array', () => { const a = new K(8); a.set([1.5, -1, 256, NaN, -0, '7', true, null, undefined].slice(0, 8)); return Array.from(a); });
}
t('bigint', () => { const a = new BigInt64Array(3); a.set([1n, true, '5']); return Array.from(a); });
t('bigint mix', () => new BigInt64Array(3).set([1n, 2]));
t('bigint mix partial', () => { const a = new BigInt64Array(3); try { a.set([1n, 2]); } catch {} return Array.from(a); });
t('number mix partial', () => { const a = new Uint8Array(4); try { a.set([1, 2, 3n]); } catch {} return Array.from(a); });
t('typed mix', () => new Uint8Array(3).set(new BigInt64Array(1)));
t('symbol partial', () => { const a = new Uint8Array(4); try { a.set([1, Symbol()]); } catch {} return Array.from(a); });
t('overlap', () => { const a = new Uint8Array([1, 2, 3, 4, 5]); a.set(a.subarray(0, 3), 1); return Array.from(a); });
t('overlap kinds', () => { const b = new ArrayBuffer(16); const a = new Uint8Array(b); a.set([1, 2, 3, 4]); new Uint16Array(b).set(a.subarray(0, 4)); return Array.from(a); });
for (const off of [-1, -0.5, 1.7, '2', NaN, Infinity, 100, undefined]) t('offset ' + String(off), () => { const a = new Uint8Array(4); a.set([9, 8], off); return Array.from(a); });
t('too long', () => new Uint8Array(2).set([1, 2, 3]));
t('typed too long', () => new Uint8Array(2).set(new Uint8Array(3)));
t('order', () => { const log = []; const a = new Uint8Array(4); a.set({ get length() { log.push('length'); return 1; }, get 0() { log.push('0'); return 5; } }, { valueOf() { log.push('offset'); return 1; } }); return [log, Array.from(a)]; });
t('detached', () => { const a = new Uint8Array(4); a.buffer.transfer(); a.set([1]); });
t('detach in offset', () => { const a = new Uint8Array(4); a.set([1], { valueOf() { a.buffer.transfer(); return 0; } }); });
t('source detached', () => { const s = new Uint8Array(4); s.buffer.transfer(); new Uint8Array(4).set(s); });
t('holes', () => { const a = new Float64Array(3); a.set([1, , 3]); return Array.from(a); });
t('proto hole', () => { Array.prototype[1] = 7; const a = new Float64Array(3); a.set([1, , 3]); delete Array.prototype[1]; return Array.from(a); });
t('resized', () => { const b = new ArrayBuffer(4, { maxByteLength: 8 }); const a = new Uint8Array(b); b.resize(8); a.set([1, 2, 3, 4, 5, 6]); return Array.from(a); });
t('string source', () => { const a = new Uint8Array(3); a.set('123'); return Array.from(a); });
t('number source', () => { const a = new Uint8Array(3); a.set(5); return Array.from(a); });
t('nullish', () => new Uint8Array(3).set(null));
t('receiver', () => Uint8Array.prototype.set.call([], [1]));
console.log(out.join('\n'));

})();
// includes
(function () {
const out = [];
const t = (name, f) => { try { const r = f(); out.push(name + ' ' + (typeof r === 'string' ? r : JSON.stringify(r, (k, v) => typeof v === 'bigint' ? v + 'n' : typeof v === 'symbol' ? String(v) : v === undefined ? 'undef' : Object.is(v, -0) ? '-0' : typeof v === 'number' && !isFinite(v) ? String(v) : v))); } catch (e) { out.push(name + ' ' + e.constructor.name + (e.code ? ' ' + e.code : '') + ': ' + e.message); } };
const stack = (name, f) => { try { f(); out.push(name + ' no throw'); } catch (e) { out.push(name + ' ' + e.stack.split('\n').slice(0, 3).map((l) => l.trim().replace(/\(?[^ (]*[\\/](paths45[^)]*)\)?/, '($1)')).join(' | ')); } };
const a = () => [1, -0, NaN, 'abcdefgh', null, undefined, 1n, 5];
for (const n of ['includes', 'lastIndexOf', 'indexOf']) {
  for (const v of [1, 0, -0, NaN, 'abcd' + 'efgh', null, undefined, 1n, 9]) t(n + ' ' + String(v), () => a()[n](v));
  for (const from of [undefined, 0, -0, 1, -1, -100, 100, 1.9, -1.9, NaN, Infinity, -Infinity, '2', null]) t(n + ' from ' + String(from), () => [a()[n](5, from), a()[n](1, from)]);
  t(n + ' holes', () => [[1, , 3][n](undefined), [,][n](undefined)]);
  t(n + ' proto hole', () => { Array.prototype[1] = 'p'; const r = [1, , 3][n]('p'); delete Array.prototype[1]; return r; });
  t(n + ' empty from', () => { let c = 0; const r = [][n](1, { valueOf() { c++; return 0; } }); return [r, c]; });
  t(n + ' shrink in from', () => { const x = [1, 2, 3]; return x[n](undefined, { valueOf() { x.length = 0; return n === 'lastIndexOf' ? 2 : 0; } }); });
  t(n + ' from bigint', () => a()[n](1, 1n));
  t(n + ' no args', () => [a()[n](), [undefined][n]()]);
  t(n + ' getter', () => { const x = [1, 2]; let c = 0; Object.defineProperty(x, 0, { get() { c++; return 7; } }); return [x[n](7), c]; });
  t(n + ' array-like', () => Array.prototype[n].call({ length: 2, 1: 5 }, 5));
}
class A extends Array {}
for (const n of ['includes', 'indexOf', 'lastIndexOf']) t(n + ' holey subclass', () => { const a = new A(); a.push(1); a[2] = 3; return [a[n](3), a[n](undefined), a[n](9)]; });
t('big bigint', () => { const x = [1n, 10n ** 30n]; return [x.indexOf(10n ** 30n), x.lastIndexOf(10n ** 30n), x.includes(10n ** 30n)]; });
t('float ints', () => { const x = [0.5 * 2, 2 ** 40]; return [x.indexOf(1), x.lastIndexOf(2 ** 40), x.includes(1)]; });
console.log(out.join('\n'));

})();
// gopd
(function () {
const out = [];
const t = (name, f) => { try { const r = f(); out.push(name + ' ' + (typeof r === 'string' ? r : JSON.stringify(r, (k, v) => typeof v === 'bigint' ? v + 'n' : typeof v === 'symbol' ? String(v) : v === undefined ? 'undef' : Object.is(v, -0) ? '-0' : typeof v === 'number' && !isFinite(v) ? String(v) : v))); } catch (e) { out.push(name + ' ' + e.constructor.name + (e.code ? ' ' + e.code : '') + ': ' + e.message); } };
const stack = (name, f) => { try { f(); out.push(name + ' no throw'); } catch (e) { out.push(name + ' ' + e.stack.split('\n').slice(0, 3).map((l) => l.trim().replace(/\(?[^ (]*[\\/](paths45[^)]*)\)?/, '($1)')).join(' | ')); } };
const show = (d) => d === undefined ? 'none' : [Object.getPrototypeOf(d) === Object.prototype, Object.keys(d), d.value, d.writable, d.enumerable, d.configurable, typeof d.get, typeof d.set];
const o = { a: 1, 2: 'two', [Symbol.for('s')]: 3 };
Object.defineProperty(o, 'ro', { value: 4 });
Object.defineProperty(o, 'acc', { get() { return 1; }, enumerable: true });
for (const k of ['a', 2, '2', Symbol.for('s'), 'ro', 'acc', 'no', 'toString', '__proto__']) t(String(k), () => show(Object.getOwnPropertyDescriptor(o, k)));
t('fresh', () => { const x = Object.getOwnPropertyDescriptor(o, 'a'), y = Object.getOwnPropertyDescriptor(o, 'a'); x.value = 9; return [x !== y, y.value, o.a]; });
t('array', () => [show(Object.getOwnPropertyDescriptor([1], 0)), show(Object.getOwnPropertyDescriptor([1], 'length')), show(Object.getOwnPropertyDescriptor([,], 0))]);
t('frozen', () => show(Object.getOwnPropertyDescriptor(Object.freeze({ a: 1 }), 'a')));
t('function', () => [show(Object.getOwnPropertyDescriptor(function f(a) {}, 'length')), show(Object.getOwnPropertyDescriptor(class {}, 'prototype'))]);
t('string', () => [show(Object.getOwnPropertyDescriptor('ab', 1)), show(Object.getOwnPropertyDescriptor(new String('ab'), 'length'))]);
t('global', () => [show(Object.getOwnPropertyDescriptor(globalThis, 'NaN')), show(Object.getOwnPropertyDescriptor(globalThis, 'Math'))]);
globalThis.zz = 5;
t('global set', () => show(Object.getOwnPropertyDescriptor(globalThis, 'zz')));
t('arguments', () => show(Object.getOwnPropertyDescriptor((function (a) { a = 2; return arguments; })(1), 0)));
t('typed', () => show(Object.getOwnPropertyDescriptor(new Uint8Array(1), 0)));
t('proxy', () => { const log = []; return [show(Object.getOwnPropertyDescriptor(new Proxy({ a: 1 }, { getOwnPropertyDescriptor(x, k) { log.push(k); return Reflect.getOwnPropertyDescriptor(x, k); } }), 'a')), log]; });
t('key object', () => { let c = 0; return [show(Object.getOwnPropertyDescriptor(o, { toString() { c++; return 'a'; } })), c]; });
t('null', () => Object.getOwnPropertyDescriptor(null, { toString() { throw new Error('key first'); } }));
t('setter on proto', () => { let c = 0; Object.defineProperty(Object.prototype, 'value', { configurable: true, set() { c++; } }); const r = show(Object.getOwnPropertyDescriptor(o, 'a')); delete Object.prototype.value; return [r, c]; });
console.log(out.join('\n'));

})();
// strindex
(function () {
const out = [];
const t = (name, f) => { try { const r = f(); out.push(name + ' ' + (typeof r === 'string' ? r : JSON.stringify(r, (k, v) => typeof v === 'bigint' ? v + 'n' : typeof v === 'symbol' ? String(v) : v === undefined ? 'undef' : Object.is(v, -0) ? '-0' : typeof v === 'number' && !isFinite(v) ? String(v) : v))); } catch (e) { out.push(name + ' ' + e.constructor.name + (e.code ? ' ' + e.code : '') + ': ' + e.message); } };
const stack = (name, f) => { try { f(); out.push(name + ' no throw'); } catch (e) { out.push(name + ' ' + e.stack.split('\n').slice(0, 3).map((l) => l.trim().replace(/\(?[^ (]*[\\/](paths45[^)]*)\)?/, '($1)')).join(' | ')); } };
const s = 'abcabc é中😀 abc';
for (const n of ['indexOf', 'lastIndexOf', 'includes']) {
  for (const q of ['', 'a', 'abc', 'c a', 'é', '中', '😀', '\u{de00}', 'zzz', s, s + 'x']) t(n + ' ' + JSON.stringify(q), () => s[n](q));
  for (const from of [undefined, 0, -0, 1, -1, 3, 100, -100, 2.9, NaN, Infinity, -Infinity, '3', null]) t(n + ' from ' + String(from), () => [s[n]('abc', from), s[n]('', from)]);
  t(n + ' undefined', () => ['xundefinedx'[n](), 'xundefinedx'[n](undefined)]);
  t(n + ' coerce', () => { const log = []; const r = String.prototype[n].call({ toString() { log.push('this'); return 'a1b'; } }, { toString() { log.push('q'); return 'b'; } }, { valueOf() { log.push('from'); return 0; } }); return [r, log]; });
  t(n + ' number', () => '12345'[n](34));
  t(n + ' regexp', () => 'a/a/g'[n](/a/));
  t(n + ' regexp match false', () => { const r = /a/; r[Symbol.match] = false; return 'x/a/x'[n](r); });
  t(n + ' symbol', () => s[n](Symbol()));
}
console.log(out.join('\n'));

})();
// weakref
(function () {
const out = [];
const t = (name, f) => { try { const r = f(); out.push(name + ' ' + (typeof r === 'string' ? r : JSON.stringify(r, (k, v) => typeof v === 'bigint' ? v + 'n' : typeof v === 'symbol' ? String(v) : v === undefined ? 'undef' : Object.is(v, -0) ? '-0' : typeof v === 'number' && !isFinite(v) ? String(v) : v))); } catch (e) { out.push(name + ' ' + e.constructor.name + (e.code ? ' ' + e.code : '') + ': ' + e.message); } };
const stack = (name, f) => { try { f(); out.push(name + ' no throw'); } catch (e) { out.push(name + ' ' + e.stack.split('\n').slice(0, 3).map((l) => l.trim().replace(/\(?[^ (]*[\\/](paths45[^)]*)\)?/, '($1)')).join(' | ')); } };
const o = { a: 1 };
t('basic', () => { const w = new WeakRef(o); return [w.deref() === o, Object.prototype.toString.call(w), Object.getPrototypeOf(w) === WeakRef.prototype, Object.keys(w), Reflect.ownKeys(w).length]; });
for (const v of [1, 'a', null, undefined, Symbol.for('r'), true, 1n]) t('bad ' + String(v), () => new WeakRef(v));
t('symbol', () => { const s = Symbol('k'); return new WeakRef(s).deref() === s; });
t('well known', () => typeof new WeakRef(Symbol.iterator).deref());
t('function and array', () => [typeof new WeakRef(() => 1).deref(), new WeakRef([1]).deref()]);
t('call', () => WeakRef(o));
t('subclass', () => { class W extends WeakRef { get x() { return 1; } } const w = new W(o); return [w.x, w.deref() === o, w instanceof W]; });
t('newTarget', () => { const log = []; const N = new Proxy(function () {}, { get(x, k) { log.push(String(k)); return k === 'prototype' ? null : x[k]; } }); const w = Reflect.construct(WeakRef, [o], N); return [log, Object.getPrototypeOf(w) === WeakRef.prototype]; });
t('receiver', () => WeakRef.prototype.deref.call({}));
t('receiver proxy', () => WeakRef.prototype.deref.call(new Proxy(new WeakRef(o), {})));
t('many', () => { let n = 0; for (let i = 0; i < 1000; i++) if (new WeakRef({ i }).deref().i === i) n++; return n; });
console.log(out.join('\n'));

})();
// symbol
(function () {
const out = [];
const t = (name, f) => { try { const r = f(); out.push(name + ' ' + (typeof r === 'string' ? r : JSON.stringify(r, (k, v) => typeof v === 'bigint' ? v + 'n' : typeof v === 'symbol' ? String(v) : v === undefined ? 'undef' : Object.is(v, -0) ? '-0' : typeof v === 'number' && !isFinite(v) ? String(v) : v))); } catch (e) { out.push(name + ' ' + e.constructor.name + (e.code ? ' ' + e.code : '') + ': ' + e.message); } };
const stack = (name, f) => { try { f(); out.push(name + ' no throw'); } catch (e) { out.push(name + ' ' + e.stack.split('\n').slice(0, 3).map((l) => l.trim().replace(/\(?[^ (]*[\\/](paths45[^)]*)\)?/, '($1)')).join(' | ')); } };
t('basic', () => { const a = Symbol(), b = Symbol('a'), c = Symbol('a'); return [a.description, b.description, b !== c, String(a), String(b), typeof a]; });
for (const v of [undefined, null, 0, -0, 1.5, true, '', 'é中', 'x'.repeat(100), 1n, [1, 2], {}]) t('desc ' + String(v).slice(0, 10), () => { const s = Symbol(v); return [String(s).slice(0, 20), typeof s.description]; });
t('order', () => { let c = 0; const s = Symbol({ toString() { c++; return 'k'; } }); return [s.description, c]; });
t('symbol arg', () => Symbol(Symbol()));
t('new', () => new Symbol());
t('registry', () => [Symbol.keyFor(Symbol('z')), Symbol.keyFor(Symbol.for('z'))]);
t('keys', () => { const s = Symbol('p'); const o = { [s]: 1 }; return [o[s], Object.getOwnPropertySymbols(o).map(String)]; });
t('many', () => new Set(Array.from({ length: 1000 }, () => Symbol())).size);
console.log(out.join('\n'));

})();
// unshift
(function () {
const out = [];
const t = (name, f) => { try { const r = f(); out.push(name + ' ' + (typeof r === 'string' ? r : JSON.stringify(r, (k, v) => typeof v === 'bigint' ? v + 'n' : typeof v === 'symbol' ? String(v) : v === undefined ? 'undef' : Object.is(v, -0) ? '-0' : typeof v === 'number' && !isFinite(v) ? String(v) : v))); } catch (e) { out.push(name + ' ' + e.constructor.name + (e.code ? ' ' + e.code : '') + ': ' + e.message); } };
const stack = (name, f) => { try { f(); out.push(name + ' no throw'); } catch (e) { out.push(name + ' ' + e.stack.split('\n').slice(0, 3).map((l) => l.trim().replace(/\(?[^ (]*[\\/](paths45[^)]*)\)?/, '($1)')).join(' | ')); } };
const show = (a) => [a.length, a, Object.keys(a)];
t('shift', () => { const a = [1, 2, 3]; return [a.shift(), show(a)]; });
t('shift empty', () => { const a = []; return [a.shift(), show(a)]; });
t('unshift', () => { const a = [3]; return [a.unshift(1, 2), show(a)]; });
t('unshift none', () => { const a = [3]; return [a.unshift(), show(a)]; });
t('shift holes', () => { const a = [1, , 3]; return [a.shift(), show(a), 0 in a]; });
t('unshift holes', () => { const a = [, 2]; a.unshift(0); return [show(a), 1 in a]; });
t('proto hole', () => { Array.prototype[1] = 'p'; const a = [1, , 3]; const r = a.shift(); const own = Object.keys(a); delete Array.prototype[1]; return [r, a, own]; });
t('frozen shift', () => Object.freeze([1]).shift());
t('frozen unshift', () => Object.freeze([1]).unshift(0));
t('frozen empty', () => Object.freeze([]).shift());
t('frozen empty unshift', () => Object.freeze([]).unshift());
t('sealed', () => { const a = Object.seal([1, 2]); try { a.shift(); } catch (e) { return [e.constructor.name, a]; } });
t('non extensible', () => Object.preventExtensions([1]).unshift(0));
t('ro length', () => { const a = [1, 2]; Object.defineProperty(a, 'length', { writable: false }); try { a.shift(); } catch (e) { return [e.constructor.name, a]; } });
t('getter', () => { const a = [1, 2]; const log = []; Object.defineProperty(a, 1, { get() { log.push('g'); return 5; }, configurable: true, enumerable: true }); try { a.shift(); } catch (e) { log.push(e.constructor.name); } return [log, a]; });
t('big queue', () => { const a = []; for (let i = 0; i < 5000; i++) a.push(i); let s = 0; while (a.length) { s += a.shift(); if (a.length % 7 === 0 && a.length) { a.unshift(1); a.shift(); } } return s; });
t('during iteration', () => { const a = [1, 2, 3, 4]; const seen = []; for (const v of a) { seen.push(v); if (seen.length < 3) a.shift(); } return [seen, a]; });
t('array-like', () => { const o = { length: 2, 0: 'a', 1: 'b' }; return [Array.prototype.shift.call(o), o]; });
console.log(out.join('\n'));

})();
// reflect
(function () {
const out = [];
const t = (name, f) => { try { const r = f(); out.push(name + ' ' + (typeof r === 'string' ? r : JSON.stringify(r, (k, v) => typeof v === 'bigint' ? v + 'n' : typeof v === 'symbol' ? String(v) : v === undefined ? 'undef' : Object.is(v, -0) ? '-0' : typeof v === 'number' && !isFinite(v) ? String(v) : v))); } catch (e) { out.push(name + ' ' + e.constructor.name + (e.code ? ' ' + e.code : '') + ': ' + e.message); } };
const stack = (name, f) => { try { f(); out.push(name + ' no throw'); } catch (e) { out.push(name + ' ' + e.stack.split('\n').slice(0, 3).map((l) => l.trim().replace(/\(?[^ (]*[\\/](paths45[^)]*)\)?/, '($1)')).join(' | ')); } };
class K { constructor(a, b) { this.a = a; this.b = b; this.nt = new.target.name; } }
t('construct', () => Reflect.construct(K, [1, 2]));
t('construct newTarget', () => { class L {} const r = Reflect.construct(K, [1], L); return [r, Object.getPrototypeOf(r) === L.prototype]; });
t('construct function', () => { function F(x) { this.x = x; } return [Reflect.construct(F, [1]), Reflect.construct(F, { length: 1, 0: 2 })]; });
t('construct builtins', () => [Reflect.construct(Array, [3]).length, Reflect.construct(Map, []).size, Reflect.construct(Date, [0]).getTime()]);
t('construct returns', () => Reflect.construct(function () { return { z: 1 }; }, []));
t('construct bound', () => Reflect.construct(K.bind(null, 7), [8]));
t('construct arrow', () => Reflect.construct(() => {}, []));
t('construct bad newTarget', () => Reflect.construct(K, [], () => {}));
t('construct bad args', () => Reflect.construct(K, 1));
t('construct undefined newTarget', () => Reflect.construct(K, [], undefined));
t('construct few', () => Reflect.construct(K));
t('construct holes', () => Reflect.construct(K, [, 2]));
t('get', () => { const o = { a: 1, get b() { return this.a; } }; return [Reflect.get(o, 'a'), Reflect.get(o, 'b'), Reflect.get(o, 'b', { a: 9 }), Reflect.get(o, 'no'), Reflect.get([4], 0), Reflect.get([4], 'length'), Reflect.get(Object.create(o), 'b')]; });
t('get bad', () => Reflect.get('a', 'length'));
t('get proxy', () => Reflect.get(new Proxy({}, { get: (x, k, r) => [k, typeof r] }), 'q', 5));
t('get key order', () => Reflect.get(1, { toString() { throw new Error('key'); } }));
t('has', () => [Reflect.has({ a: 1 }, 'a'), Reflect.has({}, 'toString'), Reflect.has([1], 0), Reflect.has([,], 0), Reflect.has(Object.create(null), 'x')]);
t('has bad', () => Reflect.has(1, 'a'));
t('has proxy', () => Reflect.has(new Proxy({}, { has: () => true }), 'q'));
t('ownKeys', () => { const s = Symbol('s'); const o = { b: 1, 10: 2, 2: 3, a: 4, [s]: 5 }; Object.defineProperty(o, 'h', { value: 1 }); return Reflect.ownKeys(o); });
t('ownKeys global', () => Reflect.ownKeys(globalThis).includes('NaN'));
t('ownKeys bad', () => Reflect.ownKeys(1));
t('ownKeys proxy', () => Reflect.ownKeys(new Proxy({}, { ownKeys: () => ['z'] })));
console.log(out.join('\n'));

})();
(function () {
  Object.prototype[1] = 'proto';
  const a = [0, , 2, , 4];
  console.log(a.shift(), a.unshift('n'), JSON.stringify(a), Object.keys(a).join());
  delete Object.prototype[1];
  class Sub extends Array {}
  Sub.prototype[2] = 'sub';
  const s = Sub.from([1, 2, 3, 4]);
  delete s[2];
  console.log(s.shift(), JSON.stringify(s), Object.keys(s).join());
  const getter = [1, 2, 3];
  Object.defineProperty(getter, 1, { get() { return 'g'; }, configurable: true });
  try { console.log(getter.shift(), JSON.stringify(getter)); } catch (e) { console.log(e.name + ': ' + e.message); }
})();
(function () {
  'use strict';
  const key = 'k' + 1;
  for (const o of [{ get k1() { return 1; } }, Object.create({ get k1() { return 1; } }), Object.defineProperty([], 'k1', { get() {} })]) {
    try { o[key] = 2; } catch (e) { console.log(e.name + ': ' + e.message); }
  }
})();
(function () {
const t = (n, f) => { try { console.log(n, f()); } catch (e) { console.log(n, e.name + ': ' + e.message); } }; class K {}
t('0', () => Reflect.construct()); t('5', () => Reflect.construct(5)); t('K', () => Reflect.construct(K)); t('K,u', () => Reflect.construct(K, undefined)); t('{}', () => Reflect.construct({})); t('5,[]', () => Reflect.construct(5, [])); t('K,1', () => Reflect.construct(K, 1)); t('K,[],5', () => Reflect.construct(K, [], 5)); t('5,1,5', () => Reflect.construct(5, 1, 6)); t('K,1,5', () => Reflect.construct(K, 1, 5));
})();
(function () {
  for (const at of [Symbol('s'), 1n, Object(1n), { valueOf() { return Symbol('v'); } }, { valueOf() { throw new RangeError('own'); } }]) {
    for (const f of [() => [1, 2].includes(1, at), () => [1, 2].indexOf(1, at), () => [1, 2].lastIndexOf(1, at), () => 'ab'.includes('a', at), () => 'ab'.indexOf('a', at), () => 'ab'.lastIndexOf('a', at), () => 'ab'.indexOf(at)]) {
      try { console.log(f()); } catch (e) { console.log(e.name + ': ' + e.message); }
    }
  }
})();
