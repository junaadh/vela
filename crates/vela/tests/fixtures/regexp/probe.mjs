// RegExp, its prototype's methods and the string methods that take a pattern, against
// Node 26: regexp.txt is `node` running this file with `console.log` of the last line.
// Errors show only their class: the messages are Vela's own.
const show = (r) => "{" + Object.keys(r).filter((k) => r[k] !== undefined).map((k) => '"' + k + '":' + (typeof r[k] === "string" ? '"' + r[k] + '"' : String(r[k]))).join(",") + "}";

const log = [];
const BS = String.fromCharCode(92);
function t(label, f) {
  try { log.push(label + " " + show(f())); } catch (e) { log.push(label + " ! " + e.name); }
}
function keys(o) { return Object.keys(o).join(","); }
async function main() {
  const m = /(\d+)-(?<word>[a-z]+)/.exec("x 12-ab y");
  t("exec", () => [m[0], m[1], m[2], m.index, m.input, m.groups.word, m.length, keys(m)]);
  t("exec-null", () => /z/.exec("abc"));
  t("groups-proto", () => Object.getPrototypeOf(m.groups) === null);
  t("no-groups", () => /a/.exec("a").groups);
  t("unmatched-cap", () => /(a)|(b)/.exec("b"));
  const d = /(?<x>a)(b)?/d.exec("za");
  t("indices", () => [d.indices[0], d.indices[1], d.indices[2], d.indices.groups.x, keys(d)]);
  const r = /a/gimsuy;
  t("flags", () => [r.flags, r.global, r.ignoreCase, r.multiline, r.dotAll, r.unicode, r.sticky, r.hasIndices, r.unicodeSets]);
  t("flags-v", () => new RegExp("a", "v").flags);
  t("flags-order", () => new RegExp("a", "yusmigd").flags);
  t("bad-flags", () => new RegExp("a", "gg"));
  t("bad-flags2", () => new RegExp("a", "uv"));
  t("bad-flags3", () => new RegExp("a", "x"));
  t("source", () => [/a\/b/.source, new RegExp("a/b").source, new RegExp("").source, new RegExp("\n").source, new RegExp("[/]").source, String(new RegExp("a/b", "g"))]);
  t("proto-source", () => [RegExp.prototype.source, RegExp.prototype.global, RegExp.prototype.flags, String(RegExp.prototype)]);
  t("lastIndex-desc", () => { const o = Object.getOwnPropertyDescriptor(/a/, "lastIndex"); return [o.value, o.writable, o.enumerable, o.configurable, keys(/a/)]; });
  t("toString-tag", () => [Object.prototype.toString.call(/a/), typeof /a/, /a/ instanceof RegExp, RegExp.name, RegExp.length]);
  t("err-group", () => new RegExp("("));
  t("err-close", () => new RegExp(")"));
  t("err-class", () => new RegExp("["));
  t("err-repeat", () => new RegExp("*"));
  t("err-esc", () => new RegExp(BS));
  t("err-range", () => new RegExp("[z-a]"));
  t("err-quant", () => new RegExp("a{2,1}"));
  t("err-name", () => new RegExp("(?<a>x)(?<a>y)"));
  t("err-uesc", () => new RegExp(BS + "u{110000}", "u"));
  t("err-ref", () => new RegExp(BS + "k<nope>(?<a>x)", "u"));
  t("exec-recv", () => RegExp.prototype.exec.call({}, "a"));
  t("global-recv", () => Object.getOwnPropertyDescriptor(RegExp.prototype, "global").get.call({}));
  t("global-prim", () => Object.getOwnPropertyDescriptor(RegExp.prototype, "global").get.call(1));
  t("flags-prim", () => Object.getOwnPropertyDescriptor(RegExp.prototype, "flags").get.call(1));
  t("test-recv", () => RegExp.prototype.test.call(1, "a"));
  t("global-exec", () => { const g = /a/g; const out = []; let x; while ((x = g.exec("aXa"))) out.push(x.index + ":" + g.lastIndex); out.push(g.lastIndex); return out; });
  t("sticky", () => { const y = /a/y; return [y.test("ba"), y.lastIndex, (y.lastIndex = 1, y.test("ba")), y.lastIndex]; });
  t("test-g", () => { const g = /a/g; return [g.test("aa"), g.test("aa"), g.test("aa")]; });
  t("lastIndex-str", () => { const g = /a/g; g.lastIndex = "1"; return [g.exec("aa").index, g.lastIndex]; });
  t("unicode-idx", () => { const g = /./gu; const s = "\u{1F600}x"; return [g.exec(s)[0].length, g.lastIndex]; });
  t("ctor-regexp", () => { const a = /x/g; const b = RegExp(a); const c = new RegExp(a); const e = new RegExp(a, "i"); return [a === b, a === c, c.flags, e.flags, e.source]; });
  t("ctor-undef", () => [String(new RegExp()), String(new RegExp(undefined, "g")), String(RegExp("a", undefined))]);
  t("ctor-obj", () => String(new RegExp({ toString() { return "q+"; } })));
  t("match", () => "a1b22c333".match(/\d+/g));
  t("match-1", () => { const x = "a1b2".match(/\d/); return [x[0], x.index]; });
  t("match-none", () => "abc".match(/\d/g));
  t("match-str", () => "a.b".match(".")[0]);
  t("match-empty", () => "abc".match(/x*/g));
  t("matchAll", () => [..."a1b2".matchAll(/[a-z](\d)/g)].map((x) => x[0] + x[1] + x.index));
  t("matchAll-ng", () => "a".matchAll(/a/));
  t("matchAll-tag", () => Object.prototype.toString.call("a".matchAll(/a/g)));
  t("replace", () => "a-b-c".replace(/-/g, "+"));
  t("replace-1", () => "a-b-c".replace(/-/, "+"));
  t("replace-fn", () => "a1b2".replace(/(\d)/g, (m, p1, off, s) => "[" + m + p1 + off + s.length + "]"));
  t("replace-named-fn", () => "a1".replace(/(?<n>\d)/, (...args) => show(args)));
  t("replace-dollar", () => "abc".replace(/(b)/, "[$1|$&|$`|$'|$$|$2|$0|$01|$10]"));
  t("replace-named", () => "2024-05".replace(/(?<y>\d+)-(?<m>\d+)/, "$<m>/$<y>/$<z>|$<"));
  t("replace-str", () => "aXbXc".replace("X", "[$&$`]"));
  t("replace-str-fn", () => "aXb".replace("X", (m, o, s) => m + o + s));
  t("replaceAll-str", () => "aXbXc".replaceAll("X", "-$&-"));
  t("replaceAll-empty", () => "abc".replaceAll("", "_"));
  t("replaceAll-ng", () => "a".replaceAll(/a/, "b"));
  t("replaceAll-g", () => "aaa".replaceAll(/a/g, "b"));
  t("replace-empty", () => "abc".replace(/x*/g, "-"));
  t("replace-unicode", () => "\u{1F600}".replace(/(?:)/gu, "-"));
  t("search", () => ["abc".search(/c/), "abc".search(/x/), "abc".search("b")]);
  t("search-lastIndex", () => { const g = /b/g; g.lastIndex = 2; return ["abc".search(g), g.lastIndex]; });
  t("split", () => "a1b2c".split(/\d/));
  t("split-cap", () => "a1b2c".split(/(\d)/));
  t("split-limit", () => "a1b2c".split(/\d/, 2));
  t("split-empty", () => ["".split(/x/), "".split(/(?:)/), "abc".split(/(?:)/), "abc".split("")]);
  t("split-str", () => "a,b,,c".split(","));
  t("split-undef-cap", () => "ab".split(/(x)?b/));
  t("ignore-case", () => [/ABC/i.test("abc"), /[a-z]/i.test("Q"), new RegExp(BS + "u212a", "i").test("k"), new RegExp(BS + "u212a", "iu").test("k")]);
  t("multiline", () => "a\nb".match(/^b$/m)[0]);
  t("dotall", () => [/a.b/.test("a\nb"), /a.b/s.test("a\nb")]);
  t("lookbehind", () => "$10 E20".match(/(?<=\$)\d+/)[0]);
  t("backref", () => /(a)\1/.test("aa"));
  t("prop-escape", () => /\p{Lu}/u.test("A"));
  class R extends RegExp { exec(s) { log.push("custom exec " + s); return super.exec(s); } }
  t("subclass", () => { const x = new R("b", "g"); return [x instanceof R, x instanceof RegExp, "abcb".replace(x, "X"), x.test("b")]; });
  t("species", () => RegExp[Symbol.species] === RegExp);
  t("fake-regexp", () => "a+b".replace({ [Symbol.replace](s, r) { return "custom " + s + r; } }, "!"));
  t("isregexp", () => "a".startsWith(/a/));
  t("literal-each", () => { const f = () => /a/g; return [f() === f(), f().lastIndex]; });
  t("toString-recv", () => RegExp.prototype.toString.call({ source: "x", flags: "y" }));
  t("replace-miss", () => {
    const calls = [];
    const rx = /z/g;
    rx.lastIndex = 3;
    rx.exec = function (s) { calls.push(s, this.lastIndex); return null; };
    const text = "abc".replace(rx, { toString() { calls.push("replacement"); return "x"; } });
    return { text, calls: calls.join(",") };
  });
  t("exec-miss", () => {
    const rx = /x/y;
    rx.lastIndex = { valueOf() { return 7; } };
    const past = rx.exec("abc");
    const reset = rx.lastIndex;
    rx.lastIndex = 1;
    const gap = rx.exec("abx");
    return { past, reset, gap, end: rx.lastIndex, zero: 1 / Number(-0) };
  });
  t("string-recv", () => String.prototype.replace.call(null, "a", "b"));
}
main().then(() => {}, (e) => log.push("FAIL " + e + " " + (e && e.stack)));
await 0;
log.join("\n");
