// `Array.prototype.toString` calls whatever `join` its receiver has.
const lines = [];
const print = (...a) => { lines.push(a.map(String).join(" ")); };
const t = (n, f) => { let r; try { r = f(); } catch (e) { r = '! ' + e.name; } print(n, r); }; const T = Array.prototype.toString;
t('own', () => { const a = [1]; a.join = () => 'J'; return a + '|' + String(a) + '|' + `${a}` + '|' + [a, 2]; });
t('no join', () => { const a = [1]; a.join = 5; return T.call(a); });
t('like', () => T.call({ join: () => 'L' }));
t('plain', () => T.call({}));
t('null', () => T.call(null));
t('args', () => { let n; const a = [1]; a.join = function (...r) { n = r.length; return ''; }; String(a); return n; });
t('str', () => T.call('ab'));
t('result', () => { const a = []; a.join = () => 7; return typeof T.call(a); });
t('typed', () => new Uint8Array([1, 2]) + '');
t('sub', () => { class S extends Array { join(x) { return 'S' + x + super.join('-'); } } return S.of(1, 2) + '!'; });
t('getter', () => { const l = []; const a = [1, 2]; Object.defineProperty(a, 'join', { get() { l.push('g'); return () => 'x'; } }); return a + l.join(); });
module.exports = lines.join("\n");
