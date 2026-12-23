// Typed arrays from lengths, buffers and views, subclasses, and what refuses.
const show = (name, f) => { let r; try { r = f(); } catch (e) { r = e.name + ': ' + e.message; } console.log(name, typeof r === 'string' ? r : JSON.stringify(r)); };
const of = (a) => [a.constructor.name, Object.prototype.toString.call(a), a.length, a.byteOffset, a.byteLength, a.buffer.byteLength, Array.from(a, String).slice(0, 5)];
const kinds = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float16Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array];
const bytes = new ArrayBuffer(24);
new Uint8Array(bytes).set([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24]);
for (const K of kinds) {
  show(K.name + ' none', () => of(new K()));
  for (const n of [0, 3, -0, 2.5, '4', null, true, -1, NaN, 1n]) show(K.name + ' ' + (Object.is(n, -0) ? '-0' : String(n)), () => of(new K(n)));
  for (const args of [[], [8], [8, 1], [8, 0], [24], [32], [3], [8, 100], [-8], [undefined, 1], ['8', '1'], [8.5, 1], [0, -1], [null, null], [-0, 1]])
    show(K.name + ' buffer ' + args.map(String), () => of(new K(bytes, ...args)));
  show(K.name + ' call', () => K(1));
  show(K.name + ' call on', () => of(K.call({}, 1)));
  show(K.name + ' call on own', () => of(K.call(Object.create(K.prototype), 1)));
  show(K.name + ' apply', () => of(Reflect.apply(K, new K(1), [1])));
}
class Sub extends Uint8Array { extra = this.length; constructor(...a) { super(...a); this.after = 1; } }
class Plain extends Float32Array {}
show('sub', () => { const s = new Sub(bytes, 2, 3); return [of(s), s.extra, s.after, s instanceof Sub]; });
show('plain', () => of(new Plain(bytes, 4, 2)));
show('spread', () => of(new Uint8Array(...[bytes, 1, 2])));
show('Reflect.construct', () => { const r = Reflect.construct(Uint8Array, [bytes, 1, 2], Array); return [Array.isArray(r), r instanceof Array, Object.getPrototypeOf(r) === Array.prototype, r[0]]; });
show('proto getter', () => { let n = 0; const T = new Proxy(function() {}, { get(t, k, r) { if (k === 'prototype') n++; return Reflect.get(t, k, r); } }); Reflect.construct(Uint8Array, [1], T); return n; });
show('own keys', () => Reflect.ownKeys(new Uint8Array(bytes, 0, 2)).map(String));
const big = new ArrayBuffer(8, { maxByteLength: 16 });
show('resizable', () => { const all = new Uint8Array(big), fixed = new Uint8Array(big, 2, 4), odd = new Uint8Array(big, 4); big.resize(12); const r = [all.length, fixed.length, odd.length]; big.resize(3); r.push(all.length, fixed.length, fixed.byteOffset, odd.length); return r; });
const shared = new SharedArrayBuffer(8);
show('shared', () => { const s = new Uint8Array(shared, 4); return [s.length, s.buffer === shared]; });
const gone = new ArrayBuffer(8); structuredClone(gone, { transfer: [gone] });
show('detached', () => of(new Uint8Array(gone)));
show('detached offset', () => of(new Uint8Array(gone, 0, 0)));
show('order', () => { const seen = []; try { new Uint16Array(bytes, { valueOf() { seen.push('offset'); return 2; } }, { valueOf() { seen.push('length'); return 3; } }); } catch (e) { seen.push(e.message); } return seen; });
show('views', () => [of(new Uint8Array(new Float32Array([1.5, 300, -1]))), of(new Int16Array([1, '2', 3.7])), of(new Uint8Array(new Set([4, 5]))), of(new Uint8Array({ length: 2, 0: 9 }))]);
show('same buffer', () => { const a = new Uint8Array(4), b = new Uint16Array(a.buffer); a[2] = 1; return [b[1], a.buffer === b.buffer, a.buffer instanceof ArrayBuffer, a.buffer.resizable]; });
show('base', () => { const p = Object.getPrototypeOf(Uint8Array); try { new p(); } catch (e) { return e.message; } });
const b = Buffer.from('héllo wörld');
show('buffer', () => [b.length, b.toString(), b.toString('utf8', 1, 4), b.toString('latin1', 0, 3), b.toString('hex', -1, 2), b.toString('utf8', 5, 2), b.utf8Slice(2), b.utf8Write('zz', 1), b.toString()]);
show('buffer range', () => b.utf8Slice(-1));
show('buffer end', () => b.utf8Slice(0, 100));
show('buffer nan', () => [b.utf8Slice(NaN, 2.9), b.latin1Slice('1', '3')]);
show('slice of other', () => Buffer.prototype.utf8Slice.call({}, 0));
show('slice of view', () => Buffer.prototype.latin1Slice.call(new Uint16Array([0x4141, 0x4242]), 1, 3));
for (const enc of ['utf8', 'latin1', 'ascii', 'ucs2', 'hex', 'base64', 'base64url'])
  show('slices ' + enc, () => { const c = Buffer.from('AÿB€c d+/=', 'utf8'); const m = enc + 'Slice'; return [c.toString(enc), c[m](), c[m](1), c[m](2, 7), c[m](5, 2), c[m](0, 0), c[m](undefined, 3), Buffer.alloc(0)[m](4, 9), c[m](1.5, 6.9)]; });
for (const enc of ['utf8', 'latin1', 'ascii', 'ucs2', 'hex', 'base64', 'base64url'])
  show('writes ' + enc, () => { const c = Buffer.alloc(12, 1), m = enc + 'Write'; const r = [c[m]('6162é', 1), c[m]('6162', 2, 1), c[m]('63', 12), c[m]('64', 0, 0), c.write('6566', enc), c.write('67', 9, enc), c.write('6869', 8, 2, enc)]; return [r, c.toString('hex')]; });
for (const args of [['a', 13], ['a', -1], ['a', 0, 13], ['a', 0, -1], [1], ['ab', '1', '1'], ['ab', NaN]])
  show('write ' + args.map(String), () => { const c = Buffer.alloc(4); return [c.utf8Write(...args), c.toString('hex')]; });
show('latin1 write other', () => Buffer.prototype.latin1Write.call([], 'a'));
show('decoder', () => [new TextDecoder().decode(new Uint8Array([0xef, 0xbb, 0xbf, 65, 0xff])), new TextEncoder().encodeInto('héé', new Uint8Array(4))]);
