// Atomics: results, conversions, errors, on shared and unshared arrays.
const out = [];
const text = (v) => typeof v === 'bigint' ? v + 'n' : Object.is(v, -0) ? '-0' : Array.isArray(v) || ArrayBuffer.isView(v) ? '[' + Array.from(v, text).join() + ']' : v !== null && typeof v === 'object' ? JSON.stringify(v) : String(v);
const show = (n, f) => { try { out.push(n + ' ' + text(f())); } catch (e) { out.push([n, 'throws', e.name, e.message].join(' ')); } };
for (const T of [Int8Array, Uint8Array, Int16Array, Uint16Array, Int32Array, Uint32Array, BigInt64Array, BigUint64Array]) {
  const big = T.name.startsWith('Big'), n = (x) => big ? BigInt(x) : x;
  for (const shared of [false, true]) {
    const a = new T(shared ? new SharedArrayBuffer(32) : new ArrayBuffer(32));
    show(T.name + ' ' + shared, () => [Atomics.store(a, 0, n(100)), Atomics.add(a, 0, n(50)), Atomics.sub(a, 0, n(200)), Atomics.and(a, 0, n(0xf7)), Atomics.or(a, 0, n(0x1008)), Atomics.xor(a, 0, n(-1)), Atomics.exchange(a, 0, n(70000)), Atomics.compareExchange(a, 0, a[0], n(5)), Atomics.compareExchange(a, 0, n(6), n(7)), Atomics.load(a, 0), a]);
  }
}
const i = new Int32Array(new SharedArrayBuffer(16)), b = new BigInt64Array(new SharedArrayBuffer(16)), p = new Int32Array(4);
show('store returns', () => [Atomics.store(i, 0, 2 ** 33 + 3.7), i[0], Atomics.store(i, 0, -0), Atomics.store(i, 0, '12'), Atomics.store(i, 0, NaN), Atomics.store(i, 0, Infinity), i[0]]);
show('store order', () => { const log = []; Atomics.store(i, { valueOf() { log.push('index'); return 0; } }, { valueOf() { log.push('value'); return 1; } }); return log; });
show('compare wraps', () => { const u = new Uint8Array(4); u[0] = 255; return [Atomics.compareExchange(u, 0, -1, 9), u[0]]; });
for (const [n, a] of [['float', new Float64Array(2)], ['clamped', new Uint8ClampedArray(2)], ['array', [1]], ['none', undefined], ['view', new DataView(new ArrayBuffer(8))]]) for (const m of ['load', 'store', 'add', 'wait', 'notify', 'waitAsync']) show(m + ' ' + n, () => Atomics[m](a, 0, 0));
for (const x of [4, -1, 1.5, '1', NaN, undefined]) show('index ' + x, () => Atomics.load(i, x));
show('bigint in int', () => Atomics.add(i, 0, 1n));
show('int in bigint', () => Atomics.add(b, 0, 1));
show('detached', () => { const d = new Int32Array(4); structuredClone(d.buffer, { transfer: [d.buffer] }); return Atomics.load(d, 0); });
show('isLockFree', () => [1, 2, 3, 4, 8, 16].map(Atomics.isLockFree));
show('pause', () => [Atomics.pause(), Atomics.pause(5), Atomics.pause.length]);
for (const x of [1.5, '1', null, -1, NaN]) show('pause ' + x, () => Atomics.pause(x));
i[0] = 0;
show('notify', () => [Atomics.notify(i, 0), Atomics.notify(i, 0, 5), Atomics.notify(b, 0), Atomics.notify(p, 0)]);
show('notify count', () => Atomics.notify(i, 0, -1));
show('notify count symbol', () => Atomics.notify(i, 0, Symbol()));
show('notify uint', () => Atomics.notify(new Uint32Array(4), 0));
show('wait', () => [Atomics.wait(i, 0, 1), Atomics.wait(i, 0, 0, 5), Atomics.wait(i, 0, 0, 0), Atomics.wait(i, 0, 0, -5), Atomics.wait(b, 0, 0n, 1), Atomics.wait(b, 0, 1n)]);
show('wait unshared', () => Atomics.wait(p, 0, 0, 0));
show('wait uint', () => Atomics.wait(new Uint32Array(new SharedArrayBuffer(8)), 0, 0, 0));
show('waitAsync', () => [Atomics.waitAsync(i, 0, 1), Atomics.waitAsync(i, 0, 0, 0)]);
show('waitAsync unshared', () => Atomics.waitAsync(p, 0, 0, 0));
show('waitAsync waits', () => { const w = Atomics.waitAsync(i, 1, 0); return [Object.keys(w), w.async, w.value instanceof Promise, Atomics.notify(i, 1), Atomics.notify(i, 1)]; });
show('members', () => Reflect.ownKeys(Atomics).map((k) => { const d = Object.getOwnPropertyDescriptor(Atomics, k); return [String(k), typeof d.value === 'function' ? d.value.length : d.value, d.writable, d.enumerable, d.configurable]; }));
module.exports = out.join('\n');
