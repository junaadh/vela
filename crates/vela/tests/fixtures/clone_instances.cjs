'use strict';
const out = (label, f) => {
  try { console.log(label, f()); }
  catch (e) { console.log(label, 'throws', e.name, e.message); }
};
const J = JSON.stringify;
const own = (o) => J(Reflect.ownKeys(o).map(String));
const isPlain = (o) => Object.getPrototypeOf(o) === Object.prototype;

class P { constructor() { this.x = 1; this.y = [this]; } get z() { return 1; } m() {} }
class Q extends P { static s = 1; }
out('class', () => { const a = [new P(), new P(), new Q()]; const c = structuredClone(a); return J([c.map(isPlain), own(c[0]), c[0].y[0] === c[0], c[2].x, c[0] !== c[1]]); });
out('class private', () => { class H { #h = 1; v = 2; } return J(structuredClone([new H()])); });
out('null proto', () => { const n = Object.create(null); n.a = { b: 1 }; const c = structuredClone([n])[0]; return J([isPlain(c), c.a.b]); });
out('symbols', () => own(structuredClone({ [Symbol('s')]: 1, b: 2, [Symbol.iterator]: 3, a: 1 })));
out('hidden', () => own(structuredClone(Object.defineProperties({ b: 1 }, { h: { value: 2 }, g: { get() { throw new Error('g'); } }, a: { value: 3, enumerable: true } }))));
out('int order', () => { const o = { b: 1, 10: 'ten', 2: 'two', '-1': 0, '01': 1, a: 0, 4294967295: 'big' }; const c = structuredClone(o); return J([Object.keys(c), Object.values(c)]); });
out('writable', () => { const c = structuredClone(Object.freeze({ 1: 1, a: 2 })); c.a = 3; c.z = 1; return J([c, Object.getOwnPropertyDescriptor(c, '1')]); });
out('many', () => { const o = {}; for (let i = 0; i < 3000; i++) o['k' + i] = i; o[5] = 5; const c = structuredClone(o); return J([Object.keys(c).length, Object.keys(c)[0], c.k2999]); });
out('proto chain data', () => J(structuredClone(Object.create({ inherited: 1 }))));
let log = [];
out('getter', () => J([structuredClone({ p: new P(), get g() { log.push('g'); return 1; } }).g, log]));
out('function in class', () => structuredClone(new (class { f = () => 1; })()));
out('arguments', () => structuredClone([(function () { return arguments; })(1)]));
out('collator', () => structuredClone({ c: new Intl.Collator() }));
out('segmenter', () => structuredClone({ c: new Intl.Segmenter() }));
out('url', () => structuredClone({ u: new URL('http://a/') }));
out('search params', () => structuredClone([new URLSearchParams('a=1')]));
out('headers', () => structuredClone([new Headers()]));
out('array iterator', () => structuredClone([[1][Symbol.iterator]()]));
out('generator', () => structuredClone([(function* () {})()]));
out('abort controller', () => J(structuredClone([new AbortController()])));
out('dom exception', () => { const e = structuredClone([new DOMException('m', 'AbortError')])[0]; return J([e.name, e.message, e instanceof DOMException]); });
out('blob', () => { const b = structuredClone({ b: new Blob(['abc']) }).b; return J([b instanceof Blob, b.size]); });

// arrays with extra properties
out('array extra', () => { const a = [1, , 3]; a.z = { a }; a[-1] = 'neg'; a[Symbol('s')] = 1; Object.defineProperty(a, 'h', { value: 1 }); const c = structuredClone(a); return J([Object.keys(c), 1 in c, c.z.a === c, c.length, c[-1], own(c)]); });
out('exec result', () => { const m = /(?<g>b)/d.exec('abc'); const c = structuredClone(m); return J([c, Object.keys(c), c.index, c.input, c.groups, c.indices.groups, isPlain(c.groups)]); });
out('template', () => { const t = ((s) => s)`a\n`; const c = structuredClone(t); return J([c, own(c)]); });
out('array subclass', () => { class A extends Array {} const c = structuredClone({ a: A.of(1, 2) }).a; return J([c, c instanceof A]); });
out('array extra getter', () => { log = []; const a = [1]; Object.defineProperty(a, 'g', { enumerable: true, get() { log.push('g'); return 2; } }); return J([structuredClone(a).g, log]); });

// Date, Map, Set, RegExp subclasses and extras
out('date sub', () => { class D extends Date {} const d = new D(5); d.p = 1; const c = structuredClone([d])[0]; return J([c instanceof D, c.getTime(), own(c)]); });
out('map sub', () => { class M extends Map { extra = 1; } const c = structuredClone(new M([[1, { m: 2 }]])); return J([c instanceof M, [...c], own(c)]); });
out('set sub', () => { class S extends Set {} const c = structuredClone([new S([1, 2])])[0]; return J([c instanceof S, [...c]]); });
out('regexp', () => { const r = /a(b)/giy; r.lastIndex = 2; r.p = 1; const c = structuredClone({ r, again: r }); return J([String(c.r), c.r.lastIndex, c.r === c.again, c.r !== r, own(c.r), c.r.exec('AB')[1], c.r instanceof RegExp]); });
out('regexp sub', () => { class R extends RegExp {} const c = structuredClone([new R('x', 'g')])[0]; return J([c instanceof R, String(c)]); });
out('regexp proto patched', () => { const d = Object.getOwnPropertyDescriptor(RegExp.prototype, 'flags'); Object.defineProperty(RegExp.prototype, 'global', { configurable: true, get() { return false; } }); const c = structuredClone(/q/g); return J([c.lastIndex, String(c.source)]); });

// buffers and views
out('typed', () => { const u = new Uint8Array([1, 2, 3, 4]); const s = u.subarray(1, 3); const c = structuredClone({ u, s, b: u.buffer }); c.u[1] = 9; return J([Array.from(c.u), Array.from(c.s), u[1], c.u.buffer === c.b, c.s.buffer === c.b, c.s.byteOffset, c.b !== u.buffer, c.b.byteLength]); });
out('kinds', () => J([Int8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array, Float16Array].map((T) => { const t = new T(2); t[0] = T.name.startsWith('Big') ? 3n : 3; const c = structuredClone([t])[0]; return [c.constructor.name, String(c[0]), c.byteLength]; })));
out('buffer', () => { const b = Buffer.from('hello'); const c = structuredClone(b); return J([c.constructor.name, Array.from(c), c.byteOffset === b.byteOffset, c.buffer.byteLength === b.buffer.byteLength]); });
out('typed sub', () => { class T extends Uint8Array { extra = 1; } const c = structuredClone([new T(2)])[0]; return J([c.constructor.name, own(c)]); });
out('empty', () => J([structuredClone(new ArrayBuffer(0)).byteLength, structuredClone(new Uint16Array(0)).length]));
out('dataview', () => { const c = structuredClone([new DataView(new ArrayBuffer(4), 1, 2)])[0]; return J([c.constructor.name, c.byteOffset, c.byteLength]); });
out('resizable', () => { const b = new ArrayBuffer(2, { maxByteLength: 8 }); const c = structuredClone([b, new Uint8Array(b)]); c[0].resize(4); return J([c[0].resizable, c[1].length]); });
out('shared', () => { const s = new SharedArrayBuffer(2); const c = structuredClone([s])[0]; new Uint8Array(c)[0] = 7; return J([c.constructor.name, new Uint8Array(s)[0]]); });
out('detached', () => { const b = new ArrayBuffer(2); b.transfer(); return structuredClone([b]); });
out('detached view', () => { const v = new Uint8Array(2); v.buffer.transfer(); return structuredClone([v]); });

// errors stay in JavaScript
out('error', () => { const c = structuredClone([new TypeError('t', { cause: { a: [1] } })])[0]; return J([c.name, c.message, c.cause, c instanceof TypeError]); });
out('boxed', () => J([typeof structuredClone([new Number(1)])[0], typeof structuredClone([Object(1n)])[0]]));
