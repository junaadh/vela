"use strict";
const lines = [];
const show = (v) => {
  if (Array.isArray(v)) return "[" + Array.from(v, show).join() + "]" + (v.index === undefined ? "" : "@" + v.index + JSON.stringify(v.groups));
  if (v instanceof RegExp) return v + " " + v.lastIndex + " " + Reflect.ownKeys(v).map(String) + JSON.stringify(Object.getOwnPropertyDescriptor(v, "lastIndex"));
  if (v instanceof Date) return "Date " + v.getTime() + " " + Reflect.ownKeys(v).length;
  return typeof v === "string" ? JSON.stringify(v) : Object.is(v, -0) ? "-0" : String(v);
};
const t = (name, f) => {
  let shown;
  try { shown = show(f()); } catch (error) { shown = "throws " + (error instanceof Error ? error.name : show(error)); }
  lines.push(name + " => " + shown);
};
const wide = String.fromCharCode(0x787, 0x7a8), smile = String.fromCodePoint(0x1f600);
const texts = ["", "a", "a-b-c", "/applications/:id/edit/:name", "aaa", "caf" + String.fromCharCode(233) + "-" + wide + "-x", smile + "-" + smile, "a long line of text, with more words in it than fit a short string - and a dash"];
const patterns = [/-/, /-/g, /(\w)(-)?/, /(\w)(-)?/g, /:(\w+)/g, /^\/*/, /$/, /(?:)/g, /(?:)/gu, /a/gi, /^a/gm, /(?<n>\w)/, /(?<n>\w)/g, /-/y, /-/gy, /(\w)/d, /./gu, /[^]/g, /(x)|(a)/g];
const strings = ["-", "", "a", ":id", "zz", ", "];
const withs = ["", "+", "$", "$$", "[$&]", "<$`|$'>", "$1", "$2$1", "$0", "$00", "$01", "$10", "$3", "$<n>", "$<", "a$", "$x$1y$", wide + "$&"];
for (const text of texts) {
  for (const re of patterns) {
    const name = show(text.slice(0, 12)) + re;
    re.lastIndex = 1;
    t(name + " match", () => [text.match(re), re.lastIndex]);
    re.lastIndex = 1;
    t(name + " replace", () => [withs.map((w) => text.replace(re, w)), re.lastIndex]);
    re.lastIndex = 1;
    t(name + " function", () => { const seen = []; const r = text.replace(re, (...a) => { seen.push(a.length, a.slice(0, -1).map(String)); return "<" + a[0] + ">"; }); return [r, seen, re.lastIndex]; });
    t(name + " all", () => [text.replaceAll(re, "[$&$1]"), text.replaceAll(re, (m) => m + m)]);
    t(name + " split", () => [text.split(re), text.split(re, 2)]);
  }
  for (const s of strings) {
    t(show(text.slice(0, 12)) + show(s), () => [withs.map((w) => text.replace(s, w)), withs.map((w) => text.replaceAll(s, w)), text.replace(s, (...a) => a.slice(0, 2).join(":")), text.replaceAll(s, (...a) => a.slice(0, 2).join(":")), text.match(s)]);
    t(show(text.slice(0, 12)) + " split " + show(s), () => [undefined, 0, 1, 2, 2.9, -1, NaN, Infinity, 4294967297, "2", null, { valueOf: () => 1 }].map((limit) => text.split(s, limit)));
  }
  t("split others", () => [text.split(), text.split(undefined, 0), text.split(null), text.split(1), text.split({ toString: () => "-" }), text.split({ [Symbol.split]: (s, l) => [s.length, l] }, 3)]);
}
// What a replacing function gives, and does.
for (const given of [undefined, null, true, 0, -0, 1.5, "", "$&", wide, 10n, [1, 2], {}, { toString: () => "made", valueOf: () => "no" }, { toString: undefined, valueOf: () => 7 }, Symbol("s"), { toString() { throw new RangeError(); } }, new Date(0).getTime()]) {
  t("gives " + typeof given, () => ["a-b-c".replace(/-/g, () => given), "a-b".replace("-", () => given), "a-b-c".replaceAll("-", () => given)]);
}
t("order", () => { const order = []; "a-b-c".replace(/-/g, (m, at) => { order.push("call" + at); return { toString() { order.push("text" + at); return "x"; } }; }); return order.join(); });
t("throws", () => "a-b".replace(/-/g, () => { throw new RangeError(); }));
t("throws a value", () => "a-b".replace("-", () => { throw "thrown"; }));
t("works after", () => "a-b".replace(/-/g, () => "+"));
t("nested", () => "a-b-c".replace(/-/g, () => "x.y.z".replace(/\./g, (m, at) => "q".replace("q", () => at))));
t("same pattern inside", () => { const re = /-/g; return ["a-b-c".replace(re, (m) => "1-2".replace(re, "+") + re.lastIndex), re.lastIndex]; });
t("lastIndex inside", () => { const re = /-/g; let n = 0; const r = "a-b-c-d".replace(re, () => { re.lastIndex = 100; return n++; }); return [r, re.lastIndex]; });
t("this", () => { let self = 1; "a".replace(/a/, function () { self = this; }); return self; });
t("bound, rest, defaults", () => ["ab".replace(/(a)(z)?/, function (...a) { return this.x + a.length; }.bind({ x: "x" })), "ab".replace(/(a)(z)?/, (m, p, q = "none") => q), "ab".replace(/b/, String), "a1".replace(/\d/, Number), "ab".replace(/a/, (class { static f() { return "static"; } }).f)]);
t("a proxy", () => "a".replace(/a/, new Proxy(() => "proxied", {})));
t("generator, async", () => ["a".replace(/a/, function* () {}), "a".replace(/a/, async () => {})]);
t("not functions", () => ["a-b".replace(/-/), "a-b".replace("-"), "a-b".replace(/-/, null), "a-b".replace(/-/, 5), "a-b".replace(/-/, { toString: () => "[$&]" }), "aundefined".replace(undefined, "u"), "anull".replace(null, "n"), "a1".replace(1, "n"), "ab".replace()]);
t("garbage", () => { let text = ""; for (let i = 0; i < 400; i++) text += "item" + i + ";"; const r = text.replace(/item(\d+)/g, (m, n) => { let kept; for (let k = 0; k < 300; k++) kept = { text: m.repeat(3) + k }; return kept.text.length + n; }); return [r.length, r.slice(0, 40), r.slice(-20)]; });
t("deep", () => { const down = (n) => n === 0 ? "end" : "a".replace(/a/, () => down(n - 1)); return down(60); });
t("too deep", () => { const down = () => "a".replace("a", down); return down(); });
t("replaceAll without g", () => "a-b".replaceAll(/-/, "+"));
t("replaceAll without g, function", () => "a-b".replaceAll(/-/, () => "+"));
t("on others", () => [String.prototype.replace.call(1213, 1, "x"), String.prototype.replaceAll.call(1213, 1, () => "x"), String.prototype.split.call(1213, 2), String.prototype.match.call(1213, /2/), String.prototype.split.call([1, 2], ",")]);
for (const method of ["match", "replace", "replaceAll", "split"]) for (const value of [undefined, null, Symbol()]) t(method + " on " + typeof value, () => String.prototype[method].call(value, "a", "b"));
t("match others", () => ["a1".match(), "a1".match(null), "null".match(null), "a1".match(1), "a.b".match("."), "ab".match({ toString: () => "b" }), "ab".match({ [Symbol.match]: () => "own" })]);
t("match bad", () => "a".match("("));
t("match keeps properties", () => { const m = "xab".match(/a(b)/); return [Object.keys(m).join(), m.input, m.length]; });
// Patterns and strings a program changed.
t("frozen g", () => "a".match(Object.freeze(/a/g)));
t("frozen g, replace", () => "a".replace(Object.freeze(/a/g), () => "b"));
t("own exec", () => { const re = /a/; re.exec = () => null; return ["a".match(re), "a".replace(re, () => "b")]; });
class Sub extends RegExp { exec(s) { const m = super.exec(s); if (m) m[0] = m[0].toUpperCase(); return m; } }
t("subclass", () => ["xay".match(new Sub("a")), "xay".replace(new Sub("a"), (m) => m + "!"), new Sub("a", "g") instanceof Sub, show(new Sub("a", "g")), "xay".split(new Sub("a"))]);
for (const symbol of ["match", "replace", "split"]) {
  const own = Object.getOwnPropertyDescriptor(RegExp.prototype, Symbol[symbol]);
  t("patched RegExp " + symbol, () => { RegExp.prototype[Symbol[symbol]] = () => "patched"; try { return ["a"[symbol](/a/, "b"), "a"[symbol](/a/, () => "b")]; } finally { Object.defineProperty(RegExp.prototype, Symbol[symbol], own); } });
  t("restored " + symbol, () => "a"[symbol](/a/, "b"));
}
// Construction.
for (const args of [[], [undefined], ["a"], ["a", undefined], ["a", ""], ["a", "g"], ["a", "gimsuyd"], ["a", "gg"], ["a", "x"], ["a", "uv"], ["("], ["[", "u"], ["/"], ["\n"], [null], ["a", null], [1], [/b/g], [/b/g, "i"], [/b/g, undefined], [{ toString: () => "c" }], ["", "g"], ["a".repeat(50), "i"], [wide], [Symbol()]]) {
  t("new RegExp " + args.map((a) => typeof a === "symbol" ? "symbol" : show(a)), () => new RegExp(...args));
  t("RegExp " + args.length, () => RegExp(...args));
  if (args.length === 1) t("new RegExp 1", () => { const re = new RegExp(args[0]); re.extra = 1; return [show(re), re.source, re.flags, re.constructor === RegExp, Object.getPrototypeOf(re) === RegExp.prototype]; });
  if (args.length === 2) t("new RegExp 2", () => { const re = new RegExp(args[0], args[1]); return [show(re), re.source, re.flags, re.test("a")]; });
}
t("RegExp(re)", () => { const re = /a/; return [RegExp(re) === re, new RegExp(re) === re, RegExp(re, "g") === re]; });
t("literals differ", () => { const make = () => /a/g; const a = make(), b = make(); a.lastIndex = 5; a.x = 1; return [a === b, b.lastIndex, b.x, make()]; });
t("many patterns", () => { let n = 0; for (let i = 0; i < 300; i++) if (new RegExp("^" + i + "$").test(String(i)) && !new RegExp("^" + i + "$", "i").test(i + "0")) n++; return n; });
t("Reflect.construct", () => { class Other {} const re = Reflect.construct(RegExp, ["a", "g"], Other), d = Reflect.construct(Date, [5], Other); return [re instanceof Other, re instanceof RegExp, RegExp.prototype.exec.call(re, "a"), d instanceof Other, Date.prototype.getTime.call(d)]; });
for (const value of [0, -0, 5, 1.9, -1.9, NaN, Infinity, 8.64e15, 8.64e15 + 1, -8.64e15, undefined, null, true, "", "2020-01-02T03:04:05Z", "2020-01-02", "nope", {}, [], [2020], { valueOf: () => 9 }, { toString: () => "1970-01-01T00:00:01Z" }, new Date(77), new Date(NaN), 10n, Symbol()]) {
  t("new Date " + typeof value, () => { const d = new Date(value); return [d, d.getTime(), d.valueOf(), +d, Object.getPrototypeOf(d) === Date.prototype, d.constructor === Date]; });
  t("toISOString " + typeof value, () => new Date(value).toISOString());
}
t("new Date fields", () => [new Date(2020, 1).getMonth(), new Date(2020, 1, 30, 4, 5, 6, 7).getDate(), new Date(99, 0).getFullYear()]);
t("new Date now", () => { const a = Date.now(), b = new Date().getTime(), c = new Date(undefined).getTime(); return [b - a < 1000 && b >= a, Number.isInteger(b), c, typeof Date(), typeof Date(5)]; });
t("setTime", () => { const d = new Date(5); d.setTime(9.7); d.extra = 1; return [d.getTime(), d.valueOf(), d.toISOString(), new Date(d).getTime(), Object.keys(d).join()]; });
class Day extends Date { constructor(...a) { super(...a); this.kind = "day"; } getTime() { return super.getTime() + 1; } }
t("subclass of Date", () => { const d = new Day(5); return [d.getTime(), d.valueOf(), d.kind, d instanceof Day, new Date(d).getTime(), d.toISOString(), JSON.stringify(d)]; });
t("Date methods on others", () => Date.prototype.getTime.call({}));
t("Date methods on none", () => { const f = Date.prototype.getTime; return f(); });
t("frozen date", () => { const d = Object.freeze(new Date(5)); d.setTime(6); return [d.getTime(), d.toISOString()]; });
t("changed prototype", () => { const d = Object.setPrototypeOf(new Date(5), { getTime: Date.prototype.getTime }); return [d.getTime(), new Date(d).getTime()]; });
t("call", () => [Date.prototype.getTime.call(new Date(3)), Date.now.call(null) > 0, String.prototype.match.call("a1", /\d/), String.prototype.replace.call("a1", /\d/, () => "!")]);
t("restored strings", () => ["a,b".split(","), "a,b".replace(",", "+")]);
module.exports = lines.join("\n");
