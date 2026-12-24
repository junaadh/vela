const f = (e) => e.stack.split('\n').filter((l) => !/loader|run_main/.test(l)).slice(1, 5).map((l) => l.trim().replace(/\(.*\//, '('));
function rep(k, v) { if (k === 'a') throw new Error('x'); return v; }
function S(...a) { try { return JSON.stringify(...a); } catch (e) { return f(e); } }
function T(v, r) { try { return JSON.stringify(v, r); } catch (e) { return f(e); } }
console.log(S({ a: 1 }, rep)); console.log(T({ a: 1 }, rep)); console.log(T({ b: [{ a: 1 }] }, rep)); console.log(T({ a: 1n }, (k, v) => v));
console.log(T({ get a() { throw new Error('g'); } }, (k, v) => v)); console.log(T({ a: { toJSON() { throw new Error('j'); } } }, (k, v) => v));
const c = {}; c.x = c; console.log(T(c, (k, v) => v));
for (const n of [1, 2, 3, 4, 5]) { let o = {}, r = o; for (let i = 1; i < n; i++) o = o['k' + i] = {}; o.back = r; try { JSON.stringify({ top: r }); } catch (e) { console.log(e.message); } }
const p = new Proxy(Object.freeze({ a: 1 }), {}); try { p.a = 2; p.b = 1; p[0] = 3; console.log('quiet', p.a); } catch (e) { console.log(e.message); }
const q = new Proxy({}, { set() { return false; } }); try { q.a = 1; q['b' + 1] = 2; console.log('quiet'); } catch (e) { console.log(e.message); }
try { delete p.a; console.log('quiet delete'); } catch (e) { console.log(e.message); }
(function () { 'use strict'; try { p.a = 2; } catch (e) { console.log(e.message); } try { q.a = 2; } catch (e) { console.log(e.message); } })();
for (const v of [1, 'a', null, undefined, true, Symbol('s'), 2n]) { function F() {} F.prototype = v; try { ({}) instanceof F; } catch (e) { console.log(e.message); } }
class D {} ; for (const v of [Symbol('q'), Symbol(), 5]) { try { class X extends v {} } catch (e) { console.log(e.message); } }
const inh = Object.create(new Proxy({}, { set() { return false; } })); inh.z = 1; console.log('inherited quiet', inh.z);
(function () { 'use strict'; try { inh.z = 1; } catch (e) { console.log(e.message); } class K { constructor() { p.a = 5; } } try { new K(); } catch (e) { console.log(e.message); } })();
console.log(JSON.stringify({ a: [1, { b: 2 }] }, function (k, v) { return k === 'b' ? [this.b, new Error().stack.split('\n').length > 3] : v; }));
const make = (d) => d === 0 ? { s: 'x'.repeat(50) + d, n: [1, 2, 3] } : { l: make(d - 1), r: [make(d - 1), 'k' + d], toJSON() { return { l: this.l, r: this.r.slice(), z: new Array(200).fill(d) }; } };
let h = 0; for (let i = 0; i < 40; i++) { const t = JSON.stringify(make(6), function (k, v) { const junk = []; for (let j = 0; j < 20; j++) junk.push({ j, t: 'junk' + j + k }); if (typeof v === 'string') return v + junk.length; if (Array.isArray(v)) return v.map((x) => x); return v && typeof v === 'object' ? { ...v } : v; }, i % 3); for (let j = 0; j < t.length; j += 97) h = (h * 31 + t.charCodeAt(j)) | 0; h = (h + t.length) | 0; }
console.log(h);
const w = { a: [1, 2, 3], b: { c: 1 } }; console.log(JSON.stringify(w, function (k, v) { if (k === 'a') { delete w.b.c; w.b.d = 'x'; v.length = 1; } if (k === '0' && Array.isArray(this)) this.push(9); return v; }));
let depth = 0; const nested = (k, v) => { if (k === 'n' && depth < 30) { depth++; return JSON.parse(JSON.stringify({ n: 1, m: 2 }, nested)); } return v; }; console.log(JSON.stringify({ n: 0 }, nested).length);
let deep = {}; for (let i = 0; i < 20000; i++) deep = { deep }; try { JSON.stringify(deep, (k, v) => v); console.log('ok'); } catch (e) { console.log(e.name); }
const groups = Object.groupBy(Array.from({ length: 3e4 }, (_, i) => i), (i) => { const j = { i, s: 'g' + i % 300 }; return j.s; }); console.log(Object.keys(groups).length, groups.g7.length);