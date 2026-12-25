const show = (v) => typeof v === 'bigint' ? v + 'n' : Object.is(v, -0) ? '-0' : String(v);
const values = [0, -0, 1, 47, 48, 48.5, 57, 57.5, 58, -1, NaN, Infinity, -Infinity, 2 ** 31, '50', '', 'a', null, undefined, true, 50n, 2n ** 70n, [50], [], {}, { valueOf() { log.push('v'); return 50; } }, { [Symbol.toPrimitive](h) { log.push(h); return '49'; } }, Symbol('s'), { valueOf() { throw new RangeError('no'); } }];
const log = [];
const tests = {
  both: (c) => c >= 48 && c <= 57, out: (c) => c < 48 || c > 57, flipped: (c) => 48 <= c && 57 >= c, strict: (c) => 48 < c && c < 57,
  not: (c) => !(c >= 48) || !(c <= 57), mixed: (c) => (c >= 48 && c <= 57) || c === 0 || c < -5, value: (c) => { const a = c >= 48, b = a && c; return [a, b === c, a || c === 1]; },
  chosen: (c) => c > 48 ? 'more' : c < 48 ? 'less' : c >= 48 ? 'same' : 'none', kept: (c) => { const r = c >= 48; if (r) return [r, 48]; return [48, r]; },
  loop: (c) => { let n = 0, i = typeof c === 'number' ? c : 50; do { n++; i--; } while (i >= 45 && n < 5); while (n > 2) n--; return n; },
  assigned: (c) => { let k = c; const r = (k >= 48) && ((k = 3), k < 5); return [r, k === 3]; }, large: (c) => c >= 40000 || c <= -40000, bang: (c) => !(c > 48) && !c,
  isIn: (c) => ('x' in { x: 1 }) && c <= 48, named: (c) => { const f = c === 48 && function () {}; return f && f.name; },
};
for (const name in tests) for (const value of values) { log.length = 0; let r; try { r = tests[name](value); } catch (e) { r = e.name + ' ' + e.message + ' ' + (e.stack.split('\n').slice(1, 3).map((l) => l.trim().replace(/\(.*[/]/, '(')).join('|')); } console.log(name, typeof value === 'object' || typeof value === 'symbol' ? typeof value : show(value), Array.isArray(r) ? r.map(show).join() : show(r), log.join()); }