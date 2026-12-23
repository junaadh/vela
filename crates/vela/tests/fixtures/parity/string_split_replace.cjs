// split, and replace with a function.
// split and replace with a function: what the faster ways must keep.
const out = []; const log = (...a) => out.push(a.join(" "));
const t = (label, fn) => {
  try {
    log(label, JSON.stringify(fn()));
  } catch (e) {
    log(label, "threw", e.constructor.name, e.message);
  }
};
const fox = "the quick brown fox jumps over the lazy dog";
const long = "abcdefghij".repeat(30);
const cp = String.fromCodePoint;
const A = cp(0x100), FACE = cp(0x1f600), HIGH = String.fromCharCode(0xd800), LOW = String.fromCharCode(0xdc00);
const wide = A + "x" + FACE + " y " + A + " z";
const texts = { fox, empty: "", one: "a", seps: "  a  b  ", long, wide, lone: "a" + HIGH + "b" + LOW + "c" + String.fromCharCode(0xd83d) };
const seps = { space: " ", empty: "", two: "  ", a: "a", ox: "ox", longer: fox + "!", same: fox, wideA: A, high: HIGH, low: LOW, face: FACE, j: "j" };
for (const [tn, text] of Object.entries(texts)) {
  for (const [sn, sep] of Object.entries(seps)) {
    t("split " + tn + " " + sn, () => text.split(sep));
  }
}
for (const [label, limit] of [["undef", undefined], ["0", 0], ["1", 1], ["3", 3], ["-1", -1], ["2^32", 2 ** 32], ["2^32+2", 2 ** 32 + 2], ["2.9", 2.9], ["nan", NaN], ["inf", Infinity], ["string", "2"], ["null", null], ["true", true]]) {
  t("limit " + label, () => [fox.split(" ", limit), fox.split("", limit), fox.split("the", limit), fox.split(undefined, limit)]);
}
t("limit object", () => { const seen = []; const r = fox.split({ toString() { seen.push("sep"); return " "; } }, { valueOf() { seen.push("limit"); return 2; } }); return [r, seen]; });
t("sep number", () => ["a1b1c".split(1), "anullb".split(null), "xundefinedy".split(undefined)]);
t("split result fresh", () => { const a = fox.split(" "); a[0] = "changed"; a.push("x"); return [fox.split(" ")[0], fox.split(" ").length, a.length]; });
t("split built strings", () => { const s = ["a", "b"].join(",") + "," + long; return s.split(",").map((p) => p.length); });
t("Symbol.split on object", () => "abc".split({ [Symbol.split](s, l) { return [s, l === undefined]; } }));
t("Symbol.split on String.prototype", () => { String.prototype[Symbol.split] = () => ["patched"]; const r = ["a b".split(" "), "a b".split(new String(" "))]; delete String.prototype[Symbol.split]; return r; });
t("patched split", () => { const o = String.prototype.split; String.prototype.split = function () { return ["mine", ...o.apply(this, arguments)]; }; const r = fox.split(" ", 2); String.prototype.split = o; return r; });
t("regexp split", () => [fox.split(/o/), fox.split(/(o)/g, 4), "".split(/x/), "ab".split(/(?:)/u)]);
t("split null this", () => String.prototype.split.call(null, "a"));
t("split number this", () => String.prototype.split.call(12321, "2"));

// replace and replaceAll with a function.
// Stacks first: patching RegExp.prototype later changes the frames V8 shows.
const frames = (e) => e.stack.split("\n").slice(1, 3).map((l) => l.trim().replace(/\(?[^()\s]*string_split_replace\.cjs:\d+:\d+\)?/, "@"));
for (const [label, run] of [
  ["replace regexp", (f) => "abc".replace(/b/, f)],
  ["replace string", (f) => "abc".replace("b", f)],
  ["replaceAll string", (f) => "abc".replaceAll("b", f)],
  ["replaceAll regexp", (f) => "abc".replaceAll(/b/g, f)],
]) {
  t("stack " + label, () => { try { run(function cb() { throw new Error("x"); }); } catch (e) { return frames(e); } });
}
const show = (...a) => "<" + a.map((x) => (x === undefined ? "u" : x === fox ? "S" : typeof x === "object" ? JSON.stringify(x) : String(x))).join(",") + ">";
for (const [label, pattern] of [["o", /o/g], ["o1", /o/], ["groups", /(qu)(z)?/g], ["str", "o"], ["strmiss", "zz"], ["empty", ""], ["emptyre", /(?:)/g], ["y", /o/y], ["gy", /t/gy], ["u", /./gu], ["d", /(o)/dg], ["i", /THE/gi], ["named", /(?<adj>qu\w+) (?<color>\w+)/g], ["many", /(a)?(b)?(c)?(d)?(e)?(f)?(g)?(h)?(i)?(j)?(k)?(l)?(m)/g]]) {
  t("replace " + label, () => fox.replace(pattern, show));
  t("replaceAll " + label, () => fox.replaceAll(pattern, show));
}
t("wide", () => [wide.replace(/./gu, (c) => c), wide.replace(FACE, show), texts.lone.replace(/./g, (c) => c + "."), long.replaceAll("a", () => A).length]);
t("returns", () => {
  const values = [undefined, null, true, 0, -0, 1.5, 1e21, NaN, 12n, { toString: () => "obj" }, [1, 2], function f() {}];
  let i = 0;
  return "a".repeat(values.length).replace(/a/g, () => values[i++]);
});
t("return symbol", () => "abc".replace(/b/, () => Symbol("s")));
t("toString order", () => { const seen = []; const r = "abc".replace(/./g, (c) => { seen.push("call " + c); return { toString() { seen.push("toString " + c); return c.toUpperCase(); } }; }); return [r, seen]; });
t("toString throws", () => { let n = 0; try { "abc".replace(/./g, () => { n++; return { toString() { throw new Error("ts"); } }; }); } catch (e) { return [e.message, n]; } });
t("throws", () => { let n = 0; const re = /./g; try { "abc".replace(re, () => { if (++n === 2) throw new Error("cb"); return "x"; }); } catch (e) { return [e.message, n, re.lastIndex]; } });
t("after throw", () => "abc".replace(/b/, () => "B"));
t("lastIndex", () => { const re = /o/g; re.lastIndex = 30; const seen = []; const r = fox.replace(re, (m, p) => { seen.push(re.lastIndex, p); re.lastIndex = 7; return "0"; }); return [r, seen, re.lastIndex]; });
t("lastIndex non-global", () => { const re = /o/; re.lastIndex = 30; return [fox.replace(re, () => "0"), re.lastIndex]; });
t("nested", () => "a-b-c".replace(/[abc]/g, (x) => "xy".replace(/./g, (y) => x + y + "q".replace("q", () => x))));
t("same regexp nested", () => { const re = /[ab]/g; let depth = 0; return "ab".replace(re, (m) => { if (depth++ < 1) return "ab".replace(re, () => "z"); return m; }); });
t("deep recursion", () => { const f = () => "a".replace("a", f); try { f(); } catch (e) { return [e.constructor.name, e.message]; } });
t("recursion ok", () => { let n = 0; const f = () => (++n < 500 ? "a".replace("a", f) : "end"); return [f(), n]; });
t("allocating", () => { let s = "0123456789".repeat(200); return s.replace(/./g, (c) => { const junk = [{ c }, c.repeat(50)]; return junk[0].c + junk[1].length; }).length; });
t("long groups", () => long.replace(/(abcdefgh)(ij)/g, (m, a, b) => b + a).slice(0, 30));
t("this", () => ["a".replace("a", function () { return String(this); }), "a".replace("a", function () { "use strict"; return String(this); })].map((s) => s.slice(0, 15)));
t("arguments", () => "ab".replace(/b/, function () { return String(arguments.length); }));
t("callable kinds", () => ["ab".replace("b", String), "ab".replace("b", Math.max), "ab".replace("b", ((p, x) => p + x).bind(null, "P")), "ab".replace("b", async () => 1), "ab".replace("b", function* () {})]);
t("class callback", () => "ab".replace("b", class {}));
t("proxy callback", () => "ab".replace("b", new Proxy((m) => m + m, {})));
t("eval callback", () => "abab".replace(/b/g, eval("(m) => m.toUpperCase()")) + "abab".replaceAll("a", new Function("m", "return m + m")));
t("non-global replaceAll", () => "a".replaceAll(/a/, () => "x"));
t("legacy", () => { const seen = []; "ab".replace(/(a|b)/g, () => { seen.push(RegExp.$1); return ""; }); return seen; });
t("patched exec", () => { const re = /o/g; re.exec = () => null; return fox.replace(re, () => "0"); });
t("patched Symbol.replace", () => { const o = RegExp.prototype[Symbol.replace]; RegExp.prototype[Symbol.replace] = () => "patched"; const r = fox.replace(/o/g, () => "0"); RegExp.prototype[Symbol.replace] = o; return r; });
t("patched replace", () => { const o = String.prototype.replace; String.prototype.replace = function (a, b) { return "mine " + o.call(this, a, b); }; const r = "ab".replace("b", () => "B"); String.prototype.replace = o; return r; });
t("inside map", () => ["ab", "cd"].map((s) => s.replace(/./g, (c) => c + c)));
function* gen() { yield "ab".replace(/./g, (c) => c + "!"); }
t("inside generator", () => [...gen()]);

// Paths: one string match without arrays, the fast step between matches, the byte builder.
const built = ["the quick ", "brown fox ", "jumps over ", "the lazy dog"].join("");
for (const limit of [undefined, 0, 1, 3, 100]) {
  t("split built " + limit, () => [built.split(" ", limit), built.split("t", limit), built.split("g", limit), built.split("?", limit), built.split(A, limit)]);
}
t("one match", () => [built.replace("the", show), built.replace("dog", show).slice(30), built.replace(built, (m, p, s) => [m === s, p].join()), "".replace("", show), "abc".replace("", show), "abc".replace("zz", show), "ab".replace("abc", show)]);
t("one match returns", () => ["ab".replace("b", () => 7), "ab".replace("b", () => undefined), "ab".replace("b", () => null), "ab".replace("b", () => ({ toString: () => "o" })), "ab".replace("b", () => A), (A + "b").replace("b", () => "c")]);
t("number results", () => "aaaa".replace(/a/g, (m, i) => i * 1.5));
t("mixed results", () => "aaaaaaa".replace(/a/g, (m, i) => ["s", 1, true, undefined, null, "t", 2][i]));
t("widening", () => ["aaaa".replace(/a/g, (m, i) => (i === 2 ? A : "x")), "aaaa".replaceAll("a", (m, i) => (i === 3 ? FACE : i)), "aaaa".replace(/a/g, A), (A + "aa").replace(/a/g, "y"), "abab".replace(/b/g, "$&" + A + "$`")]);
t("params", () => ["abc".replace(/./g, () => "-"), "abc".replace(/./g, (m, i, s, extra) => m + i + s + extra), "abc".replace(/./g, (m, i = "d") => m + i), "abc".replace(/./g, function (m) { const r = m + arguments.length + arguments[2]; return r; }), "abc".replace(/./g, (...r) => r.length), "abc".replace(/(.)(z)?/g, (m, a, b) => typeof b + a)]);
t("assigned params", () => "abcd".replace(/./g, (m, i) => { const r = m + i; m = "Q"; i = 99; return r; }));
t("captured locals", () => { const out = []; const r = "abcd".replace(/./g, (m) => { let local; out.push(() => local); local = m; return m.toUpperCase(); }); return [r, out.map((f) => f())]; });
const patterns = "x".repeat(40) + "[$&|$1|$$|$`|$'|$9|$10]";
t("long patterns", () => ["abab".replace(/(b)/g, patterns), "abab".replaceAll("b", patterns), "abab".replace("b", patterns), "abc".replace(/b/g, "$0 $2 $<x> $")]);
t("many matches", () => { const s = "ab".repeat(5000); return [s.replace(/a/g, "xy").length, s.replace(/b/g, (m, i) => i).length, s.split("a").length]; });
t("results reused", () => { const a = "abc".replace(/b/g, (m) => "xyz".replace(/y/g, (n) => m + n)); return [a, "abc".replace(/c/g, "!")]; });
module.exports = out.join("\n");
