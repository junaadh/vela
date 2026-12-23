// Edges for task 43: RegExp literal lookup, named groups, replace text, plain integers in Temporal, for-of of non-arrays.
const out = [];
const t = (f) => { try { out.push(String(f())); } catch (e) { out.push(e.constructor.name + (e.code ? ' ' + e.code : '')); } };
const lit = () => /Z/g;
t(() => { const a = lit(), b = lit(); a.lastIndex = 3; return [a === b, b.lastIndex, b.source, b.flags]; });
t(() => [/a/g.flags, /a/i.flags, /a/.flags, 'aAa'.replace(/a/g, '-'), 'aAa'.replace(/a/i, '-')]);
t(() => 'ab-ab'.replace(/(?<first>a)(?<second>b)/g, (...x) => JSON.stringify(x[x.length - 1])));
t(() => 'ab'.replace(/(?<=a)b/g, (...x) => x.length));
t(() => 'ab'.replace(/(?<!x)b/g, (...x) => x.length));
t(() => 'ab'.replace(/(?<n>b)/, '[$<n>]'));
t(() => /(?<n>b)/.exec('ab').groups.n);
t(() => 'ab'.match(/(?<n>b)/).groups.n);
t(() => 'héllo wörld'.replace(/o|ö/g, (c) => c.toUpperCase()));
t(() => 'aé€a'.replace(/a/g, 'é'));
t(() => 'aabbcc'.search(/c/));
for (const name of ['hasIndices', 'ignoreCase', 'multiline', 'dotAll', 'unicodeSets', 'sticky', 'global', 'unicode']) {
  const was = Object.getOwnPropertyDescriptor(RegExp.prototype, name);
  let n = 0;
  Object.defineProperty(RegExp.prototype, name, { configurable: true, get() { n++; return was.get.call(this); } });
  t(() => name + ' ' + 'aa'.replace(/a/g, 'b') + ' ' + (n > 0));
  Object.defineProperty(RegExp.prototype, name, was);
}
t(() => new Temporal.PlainDate(2024, 1, 2).toString());
t(() => new Temporal.PlainDate(-0, 1, 2).toString());
t(() => new Temporal.PlainDate(2024.9, 1, 2).toString());
t(() => new Temporal.PlainDate(2024, 13, 2).toString());
t(() => new Temporal.PlainDate(2 ** 32 + 2024, 1, 2).toString());
t(() => new Temporal.PlainDate(2024, 1, 2, 'gregory').toString());
t(() => Temporal.PlainDate.from({ year: 2024, month: 1, day: 2 }).toString());
t(() => Temporal.PlainDate.from({ year: 2024, month: 0, day: 2 }).toString());
t(() => Temporal.PlainDate.from({ year: 2024, month: 1, day: -1 }).toString());
t(() => Temporal.PlainDate.from({ year: 2024.5, month: 1.5, day: 2.5 }).toString());
t(() => Temporal.PlainDate.from({ year: '2024', month: '1', day: '2' }).toString());
t(() => Temporal.PlainDate.from({ year: 2024, month: 1, day: Infinity }).toString());
function* g() { yield 1; yield 2; }
t(() => { let s = 0; for (const v of g()) s += v; const [a, b] = g(); return [s, a, b, ...g()]; });
t(() => { const p = new Proxy([1, 2], {}); let s = 0; for (const v of p) s += v; return [s, ...p]; });
t(() => { const [a] = 'xy'; return [a, ...new Set([1]), ...new Uint8Array([3])]; });
t(() => { for (const v of 5) {} });
t(() => { const [a] = null; });
console.log(out.join('\n'));
