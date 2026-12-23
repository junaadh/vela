// The WebAssembly JavaScript API: values, imports, shared objects between instances, errors.
const out = [];
const text = (v) => typeof v === 'bigint' ? v + 'n' : typeof v === 'function' ? 'function ' + v.name + '/' + v.length : Object.is(v, -0) ? '-0' : Array.isArray(v) ? '[' + v.map(text).join() + ']' : typeof v === 'string' ? v : v !== null && typeof v === 'object' ? Object.prototype.toString.call(v) : String(v);
const show = (n, f) => { try { out.push(n + ' ' + text(f())); } catch (e) { out.push([n, 'throws', e?.name, e?.constructor?.name, e?.message ?? text(e)].join(' ')); } };
// A small assembler.
const u = (n) => { const r = []; do { let b = n & 127; n >>>= 7; if (n) b |= 128; r.push(b); } while (n); return r; };
const str = (s) => [...u(Buffer.byteLength(s)), ...Buffer.from(s)];
const sec = (id, items) => { const b = [...u(items.length), ...items.flat()]; return [id, ...u(b.length), ...b]; };
const mod = (...s) => new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0, ...s.flat()]);
const body = (...c) => { const b = [0, ...c, 11]; return [...u(b.length), ...b]; };
const make = (bytes, imports) => new WebAssembly.Instance(new WebAssembly.Module(bytes), imports).exports;
const I = 0x7f, L = 0x7e, F = 0x7d, D = 0x7c, FN = 0x70, X = 0x6f;
const id = (t) => mod(sec(1, [[0x60, 1, t, 1, t]]), sec(3, [[0]]), sec(7, [[...str('f'), 0, 0]]), sec(10, [body(0x20, 0)]));

// Values in and out.
const values = [undefined, null, true, 1, -1.9, 4294967295, 2 ** 53, NaN, Infinity, -0, 0.1, '12', 'x', 7n, 2n ** 63n, {}, { valueOf: () => 5 }, Symbol('s')];
for (const [n, t] of [['i32', I], ['i64', L], ['f32', F], ['f64', D], ['externref', X]]) {
  const { f } = make(id(t));
  values.forEach((v, i) => show(n + ' ' + i, () => { const r = f(v); return t === X ? r === v || Object.is(r, v) : r; }));
  show(n + ' none', () => f());
}
show('funcref', () => { const { f } = make(id(FN)); return [f(f) === f, f(null)]; });
show('funcref js', () => make(id(FN)).f(() => 1));
show('multi', () => make(mod(sec(1, [[0x60, 0, 3, I, L, D]]), sec(3, [[0]]), sec(7, [[...str('f'), 0, 0]]), sec(10, [body(0x41, 1, 0x42, 2, 0x44, 0, 0, 0, 0, 0, 0, 0, 0)]))).f());

// The exports object and its functions.
const ex = make(id(I));
show('exports', () => [Object.isFrozen(ex), Object.getPrototypeOf(ex) === null, Object.keys(ex).join(), ex.f, String(ex.f), 'prototype' in ex.f]);
show('new export', () => new ex.f());
show('export props', () => JSON.stringify(Object.getOwnPropertyDescriptors(ex.f)));
show('same export', () => { const m = new WebAssembly.Instance(new WebAssembly.Module(id(I))); return m.exports === m.exports && m.exports.f === m.exports.f; });

// Imports.
const callImport = (t, r) => mod(sec(1, [[0x60, 1, t, 1, r]]), sec(2, [[...str('m'), ...str('f'), 0, 0]]), sec(3, [[0]]), sec(7, [[...str('f'), 0, 1]]), sec(10, [body(0x20, 0, 0x10, 0)]));
show('import args', () => { let seen; const r = make(callImport(L, I), { m: { f(...a) { seen = [this === undefined || this === globalThis, ...a]; return '42.9'; } } }).f(9007199254740993n); return [...seen, r]; });
show('import i64 result', () => make(callImport(I, L), { m: { f: () => 2n ** 64n + 3n } }).f(1));
show('import i64 number', () => make(callImport(I, L), { m: { f: () => 3 } }).f(1));
show('import throws', () => make(callImport(I, I), { m: { f() { throw new RangeError('mine'); } } }).f(1));
show('import throws value', () => make(callImport(I, I), { m: { f() { throw 5; } } }).f(1));
show('reexport', () => { const g = make(id(I)).f; const m = mod(sec(1, [[0x60, 1, I, 1, I]]), sec(2, [[...str('m'), ...str('f'), 0, 0]]), sec(7, [[...str('g'), 0, 0]])); return [make(m, { m: { f: g } }).g === g, make(m, { m: { f: (x) => x + 1 } }).g(1)]; });
show('import wrong signature', () => make(callImport(L, L), { m: { f: ex.f } }));
const need = callImport(I, I);
for (const [n, v] of [['none', undefined], ['null', null], ['number', 1], ['no module', {}], ['module 1', { m: 1 }], ['no field', { m: {} }], ['object', { m: { f: {} } }]]) show('imports ' + n, () => make(need, v));
show('import getters', () => { const log = []; const p = (o, n) => new Proxy(o, { get(t, k) { log.push(n + '.' + String(k)); return t[k]; } }); make(need, p({ m: p({ f: () => 1 }, 'm') }, 'o')); return log.join(); });

// Memory.
const memImport = mod(sec(1, [[0x60, 2, I, I, 0], [0x60, 1, I, 1, I], [0x60, 1, I, 1, I]]), sec(2, [[...str('m'), ...str('mem'), 2, 0, 1]]), sec(3, [[0], [1], [2]]), sec(7, [[...str('put'), 0, 0], [...str('get'), 0, 1], [...str('grow'), 0, 2], [...str('mem'), 2, 0]]), sec(10, [body(0x20, 0, 0x20, 1, 0x36, 2, 0), body(0x20, 0, 0x28, 2, 0), body(0x20, 0, 0x40, 0)]));
show('memory shared by two', () => { const mem = new WebAssembly.Memory({ initial: 1, maximum: 5 }); const a = make(memImport, { m: { mem } }), b = make(memImport, { m: { mem } }); a.put(4, 77); const v = new Int32Array(mem.buffer); v[2] = 9; return [b.get(4), v[1], a.get(8), a.mem === mem, b.mem === mem]; });
show('memory grown by wasm', () => { const mem = new WebAssembly.Memory({ initial: 1, maximum: 5 }); const a = make(memImport, { m: { mem } }); a.put(0, 5); const old = mem.buffer; const r = a.grow(2); const now = mem.buffer; return [r, old.byteLength, old.detached, now.byteLength, new Int32Array(now)[0], now === mem.buffer, a.grow(100), mem.buffer === now]; });
show('memory grown by JavaScript', () => { const mem = new WebAssembly.Memory({ initial: 1, maximum: 5 }); const a = make(memImport, { m: { mem } }); const r = mem.grow(1); a.put(70000, 3); return [r, new Int32Array(mem.buffer)[17500]]; });
show('memory grows in an import', () => { const m = mod(sec(1, [[0x60, 0, 0], [0x60, 0, 1, I]]), sec(2, [[...str('m'), ...str('f'), 0, 0], [...str('m'), ...str('mem'), 2, 0, 1]]), sec(3, [[1]]), sec(7, [[...str('f'), 0, 1]]), sec(10, [body(0x10, 0, 0x41, ...[0x80, 0x80, 0x04], 0x28, 2, 0)])); const mem = new WebAssembly.Memory({ initial: 1 }); return make(m, { m: { mem, f() { mem.grow(1); new Int32Array(mem.buffer)[16384] = 8; } } }).f(); });
show('memory out of bounds', () => make(memImport, { m: { mem: new WebAssembly.Memory({ initial: 1 }) } }).get(65536));
show('memory grow too far', () => new WebAssembly.Memory({ initial: 1, maximum: 2 }).grow(2));
for (const [n, d] of [['none', undefined], ['empty', {}], ['number', 1], ['negative', { initial: -1 }], ['big', { initial: 65537 }], ['max below', { initial: 2, maximum: 1 }], ['string', { initial: 'x' }], ['fraction', { initial: 1.5 }], ['minimum', { minimum: 1 }], ['shared no max', { initial: 1, shared: true }]]) show('memory ' + n, () => new WebAssembly.Memory(d).buffer.byteLength);
show('memory shared', () => { const m = new WebAssembly.Memory({ initial: 1, maximum: 3, shared: true }); const old = m.buffer; const r = m.grow(1); return [old, Object.isFrozen(old), r, old.byteLength, m.buffer.byteLength, old === m.buffer]; });
show('memory kinds', () => { const m = new WebAssembly.Memory({ initial: 1, maximum: 3 }); const a = m.toFixedLengthBuffer() === m.buffer; const r = m.toResizableBuffer(); return [a, r.resizable, r.maxByteLength, m.buffer === r]; });
show('memory call', () => WebAssembly.Memory({ initial: 1 }));
show('memory import too small', () => make(mod(sec(2, [[...str('m'), ...str('mem'), 2, 0, 2]])), { m: { mem: new WebAssembly.Memory({ initial: 1 }) } }));
show('memory import no max', () => make(mod(sec(2, [[...str('m'), ...str('mem'), 2, 1, 1, 2]])), { m: { mem: new WebAssembly.Memory({ initial: 1 }) } }));
show('memory import max', () => make(mod(sec(2, [[...str('m'), ...str('mem'), 2, 1, 1, 2]])), { m: { mem: new WebAssembly.Memory({ initial: 1, maximum: 3 }) } }));
show('memory import before others', () => make(mod(sec(2, [[...str('m'), ...str('g'), 3, I, 1], [...str('m'), ...str('mem'), 2, 0, 1]])), { m: { g: 1, mem: {} } }));
show('memory import other', () => make(mod(sec(2, [[...str('m'), ...str('mem'), 2, 0, 1]])), { m: { mem: {} } }));

// Globals.
const G = WebAssembly.Global;
show('global values', () => [new G({ value: 'i32' }).value, new G({ value: 'i64' }).value, new G({ value: 'f64' }, 1.5).value, new G({ value: 'f32' }, 0.1).value, new G({ value: 'externref' }).value, new G({ value: 'externref' }, 'x').value, new G({ value: 'anyfunc' }).value, new G({ value: 'i64' }, 5n).valueOf()]);
show('global set', () => { const g = new G({ value: 'i32', mutable: true }, 1); g.value = 7.9; return g.value; });
show('global immutable', () => { new G({ value: 'i32' }, 1).value = 2; });
show('global i64 number', () => new G({ value: 'i64' }, 1));
show('global type', () => new G({ value: 'i31' }));
show('global none', () => new G());
show('global import', () => { const m = mod(sec(1, [[0x60, 0, 1, I], [0x60, 1, I, 0]]), sec(2, [[...str('m'), ...str('g'), 3, I, 1]]), sec(3, [[0], [1]]), sec(7, [[...str('get'), 0, 0], [...str('set'), 0, 1], [...str('g'), 3, 0]]), sec(10, [body(0x23, 0), body(0x20, 0, 0x24, 0)])); const g = new G({ value: 'i32', mutable: true }, 5); const e = make(m, { m: { g } }); const a = e.get(); g.value = 9; const b = e.get(); e.set(11); return [a, b, g.value, e.g === g]; });
const gi = (t, mut = 0) => mod(sec(2, [[...str('m'), ...str('g'), 3, t, mut]]), sec(7, [[...str('g'), 3, 0]]));
show('global import number', () => make(gi(I), { m: { g: 3.7 } }).g.value);
show('global import bigint', () => make(gi(L), { m: { g: 3n } }).g.value);
show('global import i64 number', () => make(gi(L), { m: { g: 3 } }));
show('global import i32 bigint', () => make(gi(I), { m: { g: 3n } }));
show('global import mutable number', () => make(gi(I, 1), { m: { g: 3 } }));
show('global import mutability', () => make(gi(I, 1), { m: { g: new G({ value: 'i32' }) } }));
show('global import type', () => make(gi(I), { m: { g: new G({ value: 'f32' }) } }));
show('global import string', () => make(gi(I), { m: { g: 'x' } }));

// Tables.
const T = WebAssembly.Table;
const tab = mod(sec(1, [[0x60, 0, 1, I], [0x60, 1, I, 1, I]]), sec(2, [[...str('m'), ...str('t'), 1, FN, 0, 2]]), sec(3, [[0], [1]]), sec(7, [[...str('one'), 0, 0], [...str('at'), 0, 1], [...str('t'), 1, 0]]), sec(9, [[0, 0x41, 1, 11, 1, 0]]), sec(10, [body(0x41, 1), body(0x20, 0, 0x11, 0, 0)]));
show('table shared', () => { const t = new T({ element: 'anyfunc', initial: 3 }); const e = make(tab, { m: { t } }); const two = make(mod(sec(1, [[0x60, 0, 1, I]]), sec(3, [[0]]), sec(7, [[...str('f'), 0, 0]]), sec(10, [body(0x41, 2)]))).f; t.set(2, two); return [t.get(0), t.get(1) === e.one, e.at(1), e.at(2), t.get(2) === two, e.t === t]; });
show('table null call', () => make(tab, { m: { t: new T({ element: 'anyfunc', initial: 3 }) } }).at(0));
show('table bad index', () => make(tab, { m: { t: new T({ element: 'anyfunc', initial: 3 }) } }).at(3));
show('table signature', () => { const e = make(tab, { m: { t: new T({ element: 'anyfunc', initial: 3 }) } }); e.t.set(0, e.at); return e.at(0); });
show('table grow', () => { const t = new T({ element: 'anyfunc', initial: 1, maximum: 4 }, ex.f); const r = t.grow(2, ex.f); return [r, t.length, t.get(2) === ex.f]; });
show('table grow null', () => { const t = new T({ element: 'externref', initial: 1 }, 'a'); t.grow(1); return [t.get(0), t.get(1)]; });
show('table externref', () => { const t = new T({ element: 'externref', initial: 2 }); const o = {}; t.set(0, o); return [t.get(0) === o, t.get(1)]; });
show('table grow too far', () => new T({ element: 'anyfunc', initial: 1, maximum: 2 }).grow(5));
show('table get far', () => new T({ element: 'anyfunc', initial: 1 }).get(1));
show('table set far', () => new T({ element: 'anyfunc', initial: 1 }).set(1, null));
show('table set js', () => new T({ element: 'anyfunc', initial: 1 }).set(0, () => 1));
show('table set none', () => { const t = new T({ element: 'anyfunc', initial: 1 }, ex.f); t.set(0); return t.get(0); });
show('table type', () => new T({ element: 'i32', initial: 1 }));
show('table none', () => new T());
show('table no initial', () => new T({ element: 'anyfunc' }));

const tableImport = (...limits) => mod(sec(2, [[...str('m'), ...str('t'), 1, FN, ...limits]]));
show('table import too small', () => make(tableImport(0, 2), { m: { t: new T({ element: 'anyfunc', initial: 1 }) } }));
show('table import no max', () => make(tableImport(1, 1, 2), { m: { t: new T({ element: 'anyfunc', initial: 1 }) } }));
show('table import max', () => make(tableImport(1, 1, 2), { m: { t: new T({ element: 'anyfunc', initial: 1, maximum: 3 }) } }));
show('table import type', () => make(tableImport(0, 1), { m: { t: new T({ element: 'externref', initial: 1 }) } }));
show('table import other', () => make(tableImport(0, 1), { m: { t: [] } }));

// Traps, and what start does.
const trap = (...c) => make(mod(sec(1, [[0x60, 0, 1, I]]), sec(3, [[0]]), sec(7, [[...str('f'), 0, 0]]), sec(10, [body(...c)]))).f();
show('unreachable', () => trap(0x00));
show('divide by zero', () => trap(0x41, 1, 0x41, 0, 0x6d));
show('remainder by zero', () => trap(0x41, 1, 0x41, 0, 0x6f));
show('overflow', () => trap(0x41, 0x80, 0x80, 0x80, 0x80, 0x78, 0x41, 0x7f, 0x6d));
show('truncate', () => trap(0x44, 0, 0, 0, 0, 0, 0, 0xf8, 0x7f, 0xaa));
show('recursion', () => trap(0x10, 0));
show('start', () => { let n = 0; make(mod(sec(1, [[0x60, 0, 0]]), sec(2, [[...str('m'), ...str('f'), 0, 0]]), [8, 1, 0]), { m: { f() { n++; } } }); return n; });
show('start traps', () => make(mod(sec(1, [[0x60, 0, 0]]), sec(3, [[0]]), [8, 1, 0], sec(10, [body(0x00)]))));

// Modules.
const M = WebAssembly.Module;
const named = new M(mod([0, 5, ...str('ab'), 1, 2], sec(1, [[0x60, 0, 0]]), sec(2, [[...str('m'), ...str('f'), 0, 0], [...str('m'), ...str('mem'), 2, 0, 1], [...str('m'), ...str('g'), 3, I, 0], [...str('m'), ...str('t'), 1, FN, 0, 1]]), sec(7, [[...str('é'), 0, 0], [...str('mem'), 2, 0]]), [0, 4, ...str('ab'), 9]));
show('module imports', () => JSON.stringify(M.imports(named)));
show('module exports', () => JSON.stringify(M.exports(named)));
show('module sections', () => M.customSections(named, 'ab').map((b) => [...new Uint8Array(b)].join('.')));
show('module sections none', () => M.customSections(named, 'x').length);
show('module sections undefined', () => M.customSections(named));
show('module exports of other', () => M.exports({}));
show('module call', () => M(id(I)));
show('module none', () => new M());
show('module empty', () => new M(new Uint8Array()));
show('module magic', () => new M(new Uint8Array(8)));
show('module version', () => new M(new Uint8Array([0, 97, 115, 109, 2, 0, 0, 0])));
show('module string', () => new M('x'));
show('instance of other', () => new WebAssembly.Instance({}));
show('validate', () => [WebAssembly.validate(id(I)), WebAssembly.validate(new Uint8Array(3)), WebAssembly.validate(id(I).buffer)]);
show('validate view', () => WebAssembly.validate(new DataView(id(I).buffer)));
show('validate empty', () => WebAssembly.validate(new Uint8Array()));
show('validate part', () => WebAssembly.validate(new Uint8Array([1, ...id(I)]).subarray(1)));
show('validate none', () => WebAssembly.validate());

// Modules cut short.
for (const n of [1, 3, 4, 7, 8, 9, 10, 14, 25, 33]) show('module of ' + n, () => new M(id(I).slice(0, n)));

// The shape of the namespace.
// Those that Vela does not have yet are left out.
const missing = ['Suspending', 'promising', 'SuspendError'];
for (const k of Reflect.ownKeys(WebAssembly).filter((k) => !missing.includes(k))) show('member ' + String(k), () => { const d = Object.getOwnPropertyDescriptor(WebAssembly, k); return [d.value, d.writable, d.enumerable, d.configurable]; });
for (const k of ['Module', 'Instance', 'Memory', 'Table', 'Global', 'CompileError', 'LinkError', 'RuntimeError']) for (const p of Reflect.ownKeys(WebAssembly[k].prototype)) show(k + ' ' + String(p), () => { const d = Object.getOwnPropertyDescriptor(WebAssembly[k].prototype, p); return [d.value ?? d.get, d.set ?? '', d.writable ?? '', d.enumerable, d.configurable]; });
// Methods and accessors on other objects.
for (const k of ['Instance', 'Memory', 'Table', 'Global']) for (const p of Object.keys(WebAssembly[k].prototype)) { const d = Object.getOwnPropertyDescriptor(WebAssembly[k].prototype, p); for (const g of ['value', 'get', 'set']) if (d[g]) show([k, p, g, 'on other'].join(' '), () => d[g].call({}, 1)); }
show('errors', () => { const e = new WebAssembly.LinkError('a', { cause: 3 }); return [e instanceof Error, e.cause, Object.prototype.toString.call(e), Object.getPrototypeOf(WebAssembly.LinkError) === Error, String(e), WebAssembly.LinkError('b') instanceof WebAssembly.LinkError]; });
show('tags', () => [new M(id(I)), new WebAssembly.Memory({ initial: 0 }), new G({ value: 'i32' }), new T({ element: 'anyfunc', initial: 0 })].map((v) => Object.prototype.toString.call(v)));

module.exports = out.join('\n');
