const out = [];
const t = (name, f) => { try { const r = f(); out.push(name + ' ' + (typeof r === 'string' ? r : JSON.stringify(r, (k, v) => typeof v === 'bigint' ? v + 'n' : Object.is(v, -0) ? '-0' : typeof v === 'number' && !isFinite(v) ? String(v) : v))); } catch (e) { out.push(name + ' ' + e.constructor.name + (e.code ? ' ' + e.code : '') + ': ' + e.message); } };
const kinds = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float16Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array];
const src = [0, -0, 1.5, 2.5, -1, 255, 256, 65536, 2 ** 31, 2 ** 32 + 3, NaN, Infinity, -Infinity, 1e300];
for (const K of kinds) {
  t(K.name + ' numbers', () => Array.from(new K(src)));
  t(K.name + ' bigints', () => Array.from(new K([1n, -1n, 2n ** 64n + 5n])));
  t(K.name + ' mixed', () => Array.from(new K([true, null, undefined, '7', ' 0x10 ', ''])));
  t(K.name + ' holes', () => Array.from(new K([1, , 3])));
}
t('empty', () => [new Float64Array([]).length, new Float64Array([]).buffer.byteLength]);
t('valueOf order', () => { const a = [1, { valueOf() { a[2] = 9; a.push(4); return 2; } }, 3]; return [Array.from(new Float64Array(a)), a.length]; });
t('getter', () => { let c = 0; const a = [1, 2]; Object.defineProperty(a, 1, { get() { c++; return 5; } }); return [Array.from(new Float64Array(a)), c]; });
t('symbol', () => new Float64Array([1, Symbol()]));
t('proto hole', () => { Array.prototype[1] = 77; const r = Array.from(new Float64Array([1, , 3])); delete Array.prototype[1]; return r; });
t('own iterator', () => { const a = [1, 2]; a[Symbol.iterator] = function* () { yield 8; }; return Array.from(new Float64Array(a)); });
t('patched values', () => { const was = Array.prototype[Symbol.iterator]; Array.prototype[Symbol.iterator] = function* () { yield 6; }; const r = Array.from(new Float64Array([1, 2])); Array.prototype[Symbol.iterator] = was; return r; });
t('patched next', () => { const p = Object.getPrototypeOf([][Symbol.iterator]()); const was = p.next; let c = 0; p.next = function () { c++; return was.call(this); }; const r = Array.from(new Float64Array([1, 2])); p.next = was; return [r, c]; });
t('subclass array', () => { class A extends Array {} return Array.from(new Float64Array(A.of(1, 2))); });
t('subclass typed', () => { class F extends Float64Array { tag() { return 't'; } } const f = new F([1, 2]); return [f.tag(), f.length, Object.getPrototypeOf(f) === F.prototype]; });
t('proxy', () => { const log = []; const p = new Proxy([1, 2], { get(o, k, r) { log.push(String(k)); return Reflect.get(o, k, r); } }); return [Array.from(new Float64Array(p)), log]; });
t('newTarget proto', () => { const log = []; const N = new Proxy(function () {}, { get(o, k) { log.push(String(k)); return k === 'prototype' ? Float64Array.prototype : o[k]; } }); Reflect.construct(Float64Array, [[1]], N); return log; });
t('large', () => new Float64Array(Array.from({ length: 1000 }, (_, i) => i)).reduce((x, y) => x + y));
console.log(out.join('\n'));
