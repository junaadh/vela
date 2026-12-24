// Sloppy functions called on strings get a String object; many of one length share a structure.
function self() { return this; }
const show = (o) => JSON.stringify([Object.getOwnPropertyNames(o), Object.keys(o), String(o), o.length, typeof o]);
for (const text of ['', 'a', 'abc', 'xyz', 'h\u{e9}', '\u{20ac}12', '\u{1f600}', 'q'.repeat(3)]) {
  for (let round = 0; round < 3; round++) console.log(show(self.call(text)));
}
const w = self.call('abc');
console.log(JSON.stringify(Object.getOwnPropertyDescriptors(w)));
w.extra = 1; w[3] = 'd'; w[1] = 'no'; delete w.length;
console.log(show(w), w[1], 1 in w, 9 in w, delete w[3], Object.keys(w));
try { Object.defineProperty(w, 0, { value: 'z' }); } catch (e) { console.log(e.name, e.message); }
console.log(show(self.call('abc')), self.call('abc') === self.call('abc'));
class S extends String { constructor(x) { super(x); this.own = x.length; } }
for (const x of ['one', 'two', 'three', 'three']) console.log(show(new S(x)), new S(x) instanceof S, new S(x).own);
console.log(Object.isFrozen(Object.freeze(self.call('abc'))), Object.isExtensible(Object.preventExtensions(new String('abc'))));
for (const k in self.call('hey')) console.log(k);
console.log([...self.call('hey')], Array.from(self.call('hey')), Object.entries(new String('hey')), Object.assign({}, 'hey'));
// Kept apart, through collections.
const kept = [];
for (let i = 0; i < 40000; i++) {
  const o = self.call('item ' + i + ' \u{20ac}'.repeat(i % 3));
  if (i % 4000 === 1) kept.push(o);
}
for (const o of kept) console.log(show(o));
