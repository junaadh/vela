// Getters that give methods, and comparisons of objects, which meet others of their kind
// while they run.
const lines = [];
const print = (...a) => { lines.push(a.map(String).join(" ")); };
const l = []; const b = { get n() { l.push('n'); return () => 'N'; } }; const o = { get m() { l.push('m'); const r = b.n(); return () => 'M' + r; } }; print(o.m(), l.join());
let d = 0; const r = { get f() { l.push('f' + d); if (d++ < 2) { const x = go(); return () => 'F' + x; } return () => 'end'; } }; function go() { return r.f(); } l.length = 0; print(go(), l.join());
const t = { get g() { if (d++ < 5) throw 1; return () => 'ok'; } }; function call() { try { return t.g(); } catch (e) { return 'c' + e; } } print(call(), call(), call(), call());
const cmp = { valueOf() { l.push('v'); if ({ valueOf() { l.push('w'); return 1; } } < 2) return 3; return 9; } }; l.length = 0; if (cmp < 4) l.push('yes'); print(l.join());
let q = 0; const rec = { valueOf() { l.push('r' + q); if (q++ < 2) return test() ? 1 : 5; return 2; } }; function test() { if (rec < 3) return true; return false; } l.length = 0; print(test(), l.join());
module.exports = lines.map((line) => line.trimEnd()).join("\n");
