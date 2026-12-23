// matchAll and named groups, plain and with everything a program can change.
const line = (...a) => console.log(...a.map((x) => typeof x === 'string' ? x : JSON.stringify(x)));
const o = (name, f) => { try { line(name, f()); } catch (e) { line(name, e.name + ': ' + e.message); } };
const show = (m) => [...m].concat([m.index, m.input, m.groups === undefined ? 'none' : [Object.getPrototypeOf(m.groups), Object.keys(m.groups), { ...m.groups }]]);
for (const [s, r] of [['a1b2c3', /\d/g], ['a1b2', /x/g], ['', /(?:)/g], ['abc', /(?:)/g], ['a😀b', /(?:)/g], ['a😀b', /(?:)/gu], ['2024-05 2025-06', /(?<y>\d+)-(?<m>\d+)/g], ['ab', /(?<a>a)|(?<b>b)/g], ['aaa', /a/gy], ['aXbx', /x/gi], ['ab ab', /(a)(b)/dg], ['é中é', /é/g], ['a1', /(?<__proto__>\d)/g], ['xy', /(?<b>x)(?<a>y)/g]])
  o(String(r), () => [...s.matchAll(r)].map(show));
o('for of break', () => { let n = 0; for (const m of 'aaaa'.matchAll(/a/g)) if (++n === 2) break; return n; });
o('lastIndex kept', () => { const r = /a/g; r.lastIndex = 2; const out = [...'aaaa'.matchAll(r)].map((m) => m.index); return [out, r.lastIndex]; });
for (const l of [-1, 1.7, NaN, Infinity, 99, '1', null]) o('lastIndex ' + l, () => { const r = /a/g; r.lastIndex = l; return [...'aaaa'.matchAll(r)].map((m) => m.index); });
o('changed while running', () => { const r = /a/g, it = 'aaaa'.matchAll(r); it.next(); r.lastIndex = 3; return it.next().value.index; });
o('no g', () => 'a'.matchAll(/a/)); o('symbol, no g', () => [...(/a/)[Symbol.matchAll]('aaa')].map(show)); o('text', () => [...'a.a'.matchAll('.')].length); o('undefined', () => [...'ab'.matchAll()].length); o('null', () => String.prototype.matchAll.call(null, /a/g)); o('number', () => [...String.prototype.matchAll.call(121, /1/g)].length);
const it = 'ab'.matchAll(/./g);
o('done', () => { const all = [it.next(), it.next(), it.next(), it.next()]; return [all.map((x) => x.done), Object.keys(all[2]), 'value' in all[2]]; });
o('tag', () => [Object.prototype.toString.call(it), it[Symbol.iterator]() === it, Object.getOwnPropertyNames(it), Object.getOwnPropertyNames(Object.getPrototypeOf(it)), Object.getPrototypeOf(it).next.length]);
o('receiver', () => Object.getPrototypeOf(it).next.call({})); o('inherits', () => Object.create(it).next());
class S extends RegExp { exec(t) { const m = super.exec(t); if (m) m[0] = m[0].toUpperCase(); return m; } } o('subclass', () => [...'abab'.matchAll(new S('b', 'g'))].map((m) => m[0]));
o('own exec', () => { const r = /a/g; r.exec = () => null; return [...'aa'.matchAll(r)].length; });
o('own flags', () => { const r = /a/g; Object.defineProperty(r, 'flags', { value: 'gi' }); return [...'aA'.matchAll(r)].length; });
o('own constructor', () => { const r = /a/g; const log = []; r.constructor = { [Symbol.species]: function (p, f) { log.push(f); return new RegExp('b', f); } }; return [[...'ab'.matchAll(r)].map((m) => m[0]), log]; });
o('legacy', () => { [...'x1y22'.matchAll(/[a-z](\d+)/g)]; return [RegExp.$1, RegExp.lastMatch, RegExp.leftContext]; });
o('legacy lazy', () => { const i = 'x1y22'.matchAll(/[a-z](\d+)/g); i.next(); return RegExp.$1; });
o('next patched', () => { const p = Object.getPrototypeOf(it), was = p.next; let n = 0; p.next = function () { n++; return was.call(this); }; [...'aa'.matchAll(/a/g)]; p.next = was; return n; });
o('exec patched midway', () => { const i = 'aaa'.matchAll(/a/g); i.next(); const was = RegExp.prototype.exec; let n = 0; RegExp.prototype.exec = function (s) { n++; return was.call(this, s); }; const left = [...i].length; RegExp.prototype.exec = was; return [left, n]; });
o('setter', () => { Object.defineProperty(Object.prototype, 'y', { set() { throw new Error('set'); }, configurable: true }); const r = /(?<y>.)/.exec('q').groups.y; delete Object.prototype.y; return r; });
o('exec', () => show(/(?<y>\d+)-(?<m>\d+)?/.exec('2024-'))); o('match', () => show('k=v'.match(/(?<k>\w)=(?<v>\w)/))); o('dup', () => 'xb'.match(/(?<n>a)|(?<n>b)/).groups); o('dup first', () => 'xa'.match(/(?<n>a)|(?<n>b)/).groups);
o('unicode name', () => /(?<é𝒜>.)/u.exec('z').groups); o('groups writable', () => Object.getOwnPropertyDescriptors(/(?<a>.)/.exec('z').groups));
o('replace', () => ['2024-05'.replace(/(?<y>\d+)-(?<m>\d+)/, '$<m>/$<y>$<z>'), '1-2 3-4'.replace(/(?<a>\d)-(?<b>\d)/g, (...a) => JSON.stringify(a.at(-1)))]);
o('split', () => 'a1b2'.split(/(?<d>\d)/));
// Replacement texts with named groups.
for (const [t, r, w] of [['2024-05', /(?<y>\d+)-(?<m>\d+)/, '[$<m>|$<y>|$<q>|$1|$&|$$<m>|$<m|$<>|$<m>>]'], ['ab ab', /(?<n>a)|(?<n>b)/g, '<$<n>>'], ['x', /(?<a>x)(?<b>y)?/, '$<b>$<a>'], ['a(b', /\((?<p>b)/, '$<p>'], ['x1', /[(?<z>]|(\d)/g, '$<z>$1'], ['k', /(?:(?<=x)|(?<!x))(k)(?<w>)/, '$<w>-$2-$1'], ['zé', /(?<é>é)/, '$<é>$<é>'], ['n', /n/, '$<n>'], ['((a', /\(\((?<v>a)/, '$<v>'], ['ab', /(?<\u{61}b>a)(b)/, '$<ab>$2'], ['aé', /(?<v>[[a-z]&&[a]])/v, '$<v>$<v>']])
  o(String(r), () => [t.replace(r, w), r.global ? t.replaceAll(r, w) : '', t.replace(r, (...a) => typeof a.at(-1) === 'object' ? JSON.stringify(a.at(-1)) : 'no groups')]);
{ const r = /(?<a>.)(?<b>.)?/g; o('same groups again', () => { const x = r.exec('pqr'), y = r.exec('pqr'); x.groups.c = 1; delete x.groups.a; r.lastIndex = 0; const z = r.exec('uv'); return [x.groups, y.groups, z.groups, Object.keys(y.groups)]; }); }
