// Intl.Segmenter, Intl.ListFormat, sort with holes and undefined, string replace with a function.
const out = [];
const log = (...a) => out.push(a.map((x) => JSON.stringify(x, (k, v) => (v === undefined ? "<u>" : v))).join(" "));
const caught = (f) => { try { return f(); } catch (e) { return e.constructor.name; } };

const texts = ["", "a", "ab c", "a\r\nb\r", "e\u{301}x", "don't stop. 3.14, ok! yes?no", "  \t x_1  ", "中文abc", "👨‍👩‍👧 🇯🇵🇺 👍🏽!", "a\u{200d}", "Hi. There.  End"];
for (const g of ["grapheme", "word", "sentence"]) {
  const seg = new Intl.Segmenter("en-US", { granularity: g });
  for (const t of texts) {
    const s = seg.segment(t);
    log(g, t, [...s].map((d) => [d.segment, d.index, d.isWordLike]));
    log([0, 1, 3, -1, 100, 2.7, NaN, "4"].map((i) => { const d = s.containing(i); return d === undefined ? d : [d.segment, d.index, Object.keys(d)]; }));
  }
}
const s1 = new Intl.Segmenter().segment("xy");
const s2 = new Intl.Segmenter().segment("z");
const proto = Object.getPrototypeOf(s1);
log(Object.keys(s1), proto === Object.getPrototypeOf(s2), Object.getOwnPropertyNames(proto).sort(), proto.containing.name, proto[Symbol.iterator].name);
const it = s1[Symbol.iterator]();
const ip = Object.getPrototypeOf(it);
log(ip === Object.getPrototypeOf(s2[Symbol.iterator]()), Object.getPrototypeOf(ip) === Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]())), it[Symbol.iterator]() === it, String(it), ip.next.name);
log(it.next(), it.next(), it.next(), it.next(), s1.containing(0) === s1.containing(0));
log(caught(() => proto.containing.call({}, 0)), caught(() => ip.next.call(s1)), caught(() => proto[Symbol.iterator].call(1)));

for (const locale of ["en-US", "en-GB"]) {
  for (const type of ["conjunction", "disjunction", "unit"]) {
    for (const style of ["long", "short", "narrow"]) {
      const f = new Intl.ListFormat(locale, { type, style });
      log(locale, type, style, [[], ["a"], ["a", "b"], ["a", "b", "c"], ["a", "b", "c", "d"]].map((l) => f.format(l)));
      log(f.formatToParts(["a", "b", "c"]), f.formatToParts(["a", "b"]));
    }
  }
}
const lf = new Intl.ListFormat("en-US");
log(lf.format(), lf.format("abc"), lf.format(new Set(["x", "y"])));
for (const bad of [null, 5, true, {}, [1], ["a", , "b"], [Symbol("q")]]) log(caught(() => lf.format(bad)));
let returned = 0;
const src = { [Symbol.iterator]() { let i = 0; return { next: () => ({ done: i++ > 2, value: 7 }), return() { returned++; throw new RangeError("r"); } }; } };
log(caught(() => lf.format(src)), returned);
const next = Object.getPrototypeOf([][Symbol.iterator]()).next;
let steps = 0;
Object.getPrototypeOf([][Symbol.iterator]()).next = function () { steps++; return next.call(this); };
const patched = lf.format(["p", "q"]);
Object.getPrototypeOf([][Symbol.iterator]()).next = next;
log(patched);

const show = (a) => { const r = []; for (let i = 0; i < a.length; i++) r[r.length] = i in a ? (a[i] === undefined ? "u" : a[i]) : "hole"; return r.join(","); };
const num = (x, y) => x - y;
const mk = () => [3, , undefined, 1, , 2, undefined, 10];
log(show(mk().sort()), show(mk().sort(num)), show(mk().sort((a, b) => b - a)));
log(show([undefined, undefined].sort()), show([, ,].sort()), show([, 1].sort(num)), show([undefined, 1].sort(num)), show([2, , 1].toSorted()));
const pairs = [];
mk().sort((a, b) => (pairs.push([a, b]), a - b));
log(pairs);
let a = mk();
a.sort((x, y) => { a.length = 3; return x - y; });
log(show(a), a.length);
a = mk();
a.sort((x, y) => { if (a.length < 12) a.push(99); return x - y; });
log(show(a));
a = mk();
a.sort((x, y) => { a[1] = 50; a[0] = 60; return x - y; });
log(show(a));
for (const lock of [Object.freeze, Object.seal, Object.preventExtensions]) {
  const b = mk();
  log(caught(() => { b.sort((x, y) => { lock(b); return x - y; }); return "ok"; }), show(b));
}
a = mk();
log(caught(() => a.sort(() => { throw new RangeError("no"); })), show(a));
const fr = Object.freeze([2, undefined, 1]);
log(caught(() => fr.sort()), show(fr));
a = mk();
let sets = 0;
a.sort((x, y) => { Object.defineProperty(a, 0, { set() { sets++; }, get: () => "g", configurable: true }); return x - y; });
log(show(a), sets);
a = mk();
Array.prototype[1] = 0;
const inherited = show(a.sort(num));
delete Array.prototype[1];
log(inherited, Object.keys(a));
a = mk();
a.sort((x, y) => { Array.prototype[6] = "proto"; return x - y; });
delete Array.prototype[6];
log(show(a));
const custom = Object.setPrototypeOf(mk(), { __proto__: Array.prototype, 1: 5 });
log(show(custom.sort(num)));
log((function () { return show(Array.from(Array.prototype.sort.call(arguments))); })(3, undefined, 1));
log((function (p) { Array.prototype.sort.call(arguments); return [p, arguments[0]]; })(3, undefined, 1));
log(Array.prototype.sort.call({ 0: 2, 2: 1, 3: undefined, length: 4 }));

const calls = [];
const f = function (...args) { calls.push([args, this === undefined]); return args[1]; };
for (const [t, p] of [["abcabc", "b"], ["abc", "b"], ["abc", "z"], ["abc", ""], ["", ""], ["aaaa", "aa"], ["aaa", "aa"], ["x👍y👍", "👍"], ["abab", "abab"]]) {
  log(t, p, t.replace(p, f), t.replaceAll(p, f));
}
log(calls);
log("abc".replaceAll("b", () => ({ toString: () => "T" })), "abc".replaceAll("b", () => 5), "abc".replaceAll("b", () => null), "abc".replaceAll("b", () => {}));
log(caught(() => "abc".replaceAll("b", () => Symbol())), caught(() => "abab".replaceAll("b", () => { throw new RangeError("x"); })));
try { "abc".replaceAll("b", () => { throw new Error("trace"); }); } catch (e) { log(e.stack.includes("String.replaceAll"), e.stack.includes("String.replace ")); }
module.exports = out.join("\n");
