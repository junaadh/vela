// Operators on arrays: each converts through its own `valueOf`, `toString` or
// `Symbol.toPrimitive`, in order, as any object does.
const printed = [];
const print = (...parts) => printed.push(parts.map(String).join(" "));
const t = (n, f) => { let r; try { r = f(); } catch (e) { r = '! ' + e.name; } print(n, String(r)); };
t('plain', () => [5] - 1); t('own valueOf', () => { const a = [5]; a.valueOf = () => 9; return a - 1; }); t('own toString', () => { const a = [5]; a.toString = () => '7'; return [a - 1, a + 1, a * 2, a < 8, a == 7, `${a}`, +a, -a, a & 3].join(); }); t('toPrimitive', () => { const a = [5]; a[Symbol.toPrimitive] = (h) => h === 'number' ? 3 : 'p' + h; return [a - 1, a + 1, +a, `${a}`, a < 4, a == 'pdefault'].join(); });
t('patched toString', () => { const j = Array.prototype.toString; Array.prototype.toString = () => '4'; try { return ([5] - 1) + '|' + ([5] + 1) + '|' + (+[5]); } finally { Array.prototype.toString = j; } });
class S extends Array { valueOf() { return 42; } } t('subclass', () => { const s = S.of(1, 2); return [s - 1, s + 1, s > 41, -s].join(); }); t('bigint', () => [5n] * 2n); t('sym', () => [Symbol()] + '');

const mk = () => { const a = [5]; a.toString = () => '1'; return a; }; const o = { toString: () => 'o', valueOf: () => 3 };
t('uses', () => [Number(mk()), String(mk()), parseInt(mk()), isNaN(mk()), 'x'.concat(mk()), Math.abs(mk()), mk() ** 2, 7 % mk(), mk() | 0, ~mk(), mk() << 2, mk() >>> 0, mk() >= 1, 1 <= mk(), mk() != 1, mk() == '1', mk() == mk(), `${[1]}`].join(' '));
t('bigint ==', () => [[5n] == 5n, 5n == [5], ({ valueOf: () => 5n }) == 5n, 5n == { valueOf: () => 5n }, 5n == { valueOf: () => 5 }, [] == 0n, [6] == 5n].join()); t('null ==', () => [[] == null, [null] == '', [undefined] == 0, [] == false, [] == '', [0] == false, [1] == true, [[]] == 0].join());
t('order', () => { const l = []; const m = (n) => { const a = [n]; Object.defineProperty(a, 'valueOf', { get() { l.push('get valueOf ' + n); return () => (l.push('valueOf ' + n), a); } }); Object.defineProperty(a, 'toString', { get() { l.push('get toString ' + n); return () => (l.push('toString ' + n), n); } }); return a; }; m(1) + m(2); m(3) < m(4); m(5) > m(6); `${m(7)}`; let x = m(8); x++; l.push(x); if (m(9) < 10) l.push('lt'); for (let i = m(0); i < 2; i++) l.push(i); return l.join(); });
t('throws', () => { const a = [1]; a.valueOf = a.toString = () => ({}); return a + 1; }); t('null proto', () => Object.setPrototypeOf([1, 2], null) + ''); t('concat assign', () => { let s = 'x'; s += [1, [2, 3]]; return s; }); t('frames', () => { const a = [1]; a.valueOf = () => { throw new RangeError('in valueOf'); }; return a * 2; });

module.exports = printed.join("\n");
