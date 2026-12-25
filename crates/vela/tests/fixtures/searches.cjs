// indexOf and includes of strings and arrays, short and long, from every position; and what a new Map
// or Set answers before anything is in it.
const { createHash } = require('crypto');
const texts = ['', 'a', 'aa', 'ab', 'aab', 'aaab', 'abcabcabd', 'the quick brown fox', 'h\u{e9}h\u{e9}', '\u{20ac}a\u{20ac}', 'a\u{0}b'];
for (const n of [62, 63, 64, 65, 66, 130]) texts.push('a'.repeat(n) + 'b', 'xy'.repeat(n / 2) + 'xz', '\u{e9}'.repeat(n) + 'e', '\u{20ac}'.repeat(n) + 'ab');
const needles = [...new Set(texts.flatMap((t) => [t, t.slice(-1), t.slice(-2), t.slice(-3), t.slice(0, 2), t.slice(1, 4), t + 'z']))];
for (const text of texts) {
  const out = [];
  for (const needle of needles) {
    out.push(text.indexOf(needle), text.includes(needle), text.lastIndexOf(needle));
    for (const from of [-1, 0, 1, 2, 5, 61, 64, 65, text.length, text.length + 1, NaN, Infinity, 1.9, '1', null]) out.push(text.indexOf(needle, from), text.includes(needle, from));
  }
  console.log(text.length, out.filter((x) => x === true).length, createHash('sha256').update(out.join()).digest('hex').slice(0, 12));
}
// A short text as a part of a longer one, joined, and as a constant.
const long = 'one two three four five six seven', parts = long.split(' ');
const words = ['one', 'two', 'thr' + 'ee', long.slice(14, 18), String.fromCharCode(102, 105, 118, 101), 'h\u{e9}', '\u{20ac}', 'a longer one than that', NaN, undefined, null, 0];
for (const word of [...parts, 'h\u{e9}h'.slice(0, 2), '\u{20ac}uro'.slice(0, 1), 'a longer one ' + 'than that', NaN, undefined, null, -0, 'none', '']) {
  console.log(String(word), words.indexOf(word), words.includes(word), words.lastIndexOf(word), words.indexOf(word, 2), words.includes(word, -3));
}
console.log([, 1].includes(undefined), [, 1].indexOf(undefined));

for (const C of [Map, Set]) {
  const add = (c, k, v) => (C === Map ? c.set(k, v) : c.add(k));
  let c = new C();
  console.log(C.name, c.size, c.has(undefined), c.has(1), c.delete(1), c.get?.(1), c.size);
  add(c, 1, 2);
  console.log(c.size, c.has(1), c.get?.(1), c.delete(1), c.size, c.has(1));
  c = new C();
  c.clear();
  c.forEach(() => console.log('never'));
  console.log([...c].length, c.size, [...add(c, undefined, 3)], c.has(undefined), new C(new C()).size);
  class Sub extends C { get size() { return 'own ' + super.size; } }
  const sub = new Sub();
  console.log(sub.size, sub.has(1), sub.delete(1), add(sub, 1, 1).size);
  const it = new C(), step = it.values();
  console.log(it.size, add(it, 'late', 1).size, step.next());
  for (const other of [{}, Object.create(new C()), new Proxy(new C(), {}), C === Map ? new Set() : new Map(), new WeakMap()]) {
    for (const name of ['has', 'delete', 'get', 'size']) {
      if (!(name in C.prototype)) continue;
      const get = Object.getOwnPropertyDescriptor(C.prototype, name);
      try { console.log((get.get ?? get.value).call(other, 1)); } catch (e) { console.log(e.name, e.message); }
    }
  }
}
