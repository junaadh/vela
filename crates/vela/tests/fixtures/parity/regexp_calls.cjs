const wide = String.fromCharCode(0x787, 0x7a8, 0x782);
const show = (m) => m === null ? "null" : JSON.stringify([...m]) + " " + m.index + " " + JSON.stringify(m.input) + " " + JSON.stringify(m.groups) + " " + Object.keys(m);
const attempt = (f) => { try { return f(); } catch (e) { return e.constructor.name; } };
const lines = [];
const log = (name, ...values) => lines.push([name, ...values].map(String).join(" "));

// exec and test, matching and not, in strings of each width.
for (const text of ["", "a1b22", "xa1", "caf" + String.fromCharCode(233) + "7", wide + "12" + wide, "a fairly long line of text, longer than short strings are, 42 in it"]) {
  for (const re of [/\d+/, /^a(\d)?(z)?/, /^a/, /^[ax]/, /(x)|(\d)/, /$/, /^/m, /A/i, /./u]) {
    log(String(re), show(re.exec(text)), re.test(text), re.lastIndex);
  }
}
// Anchored patterns.
log("anchored", "ba\na".replace(/^a/g, "x"), "ba\na".replace(/^a/gm, "x"), "ba".replace(/^a|b/g, "x"), "aaa".replace(/^a/g, "x"), "ab".replace(/^ab/, "x"), "b".replace(/^a*/, "x"));
// The `g` flag keeps its place.
const g = /a(.)/g;
for (let i = 0; i < 4; i++) log("g", show(g.exec("a1a2a3")), g.lastIndex);
for (let i = 0; i < 4; i++) log("g test", g.test("a1a2a3"), g.lastIndex);
for (const at of [2, 2.9, -1, NaN, 6, 7, Infinity, "3", undefined, null, { valueOf() { log("valueOf"); return 2; } }]) {
  g.lastIndex = at;
  log("lastIndex", String(at), show(g.exec("a1a2a3")), g.lastIndex);
}
const empty = /(?:)/g;
log("empty", show(empty.exec("ab")), empty.lastIndex, "ab".replace(empty, "-"));
const not = /a/; not.lastIndex = 5;
log("no g", not.test("a"), not.lastIndex);
// The other flags and named groups.
const y = /a/y;
log("y", y.test("ba"), y.lastIndex, y.test("ab"), y.lastIndex, "aab".replace(/a/y, "x"));
log("d", JSON.stringify(/a(b)/d.exec("ab").indices));
log("named", show(/(?<first>a)(?<second>z)?/.exec("ab")), /(?<n>a)/.test("a"), "ab".replace(/(?<n>a)/g, "[$<n>]"), "ab".replace(/(?<n>a)/g, "x"));
// Arguments that are not strings.
log("converted", show(/1/.exec(123)), /undefined/.test(), /null/.test(null), show(/o/.exec({ toString: () => "foo" })), attempt(() => /a/.exec(Symbol())), "a1".replace(/1/, 2), "a1".replace(/1/), "a1".replace(/1/, null));
// replace.
log("replace", "a-b-c".replace(/-/g, "+"), "a-b-c".replace(/-/, "+"), "a-b".replace(/-/, "[$&$`$'$$]"), "a-b".replace(/(-)/, "$1$1"), "abc".replace(/-/g, "$&"), "abc".replace(/-/, () => "never"), "a-b".replace(/-/, (...all) => JSON.stringify(all)));
g.lastIndex = 3;
log("replace g", "a1a2".replace(g, "x"), g.lastIndex);
g.lastIndex = 3;
log("replace g, none", "zzz".replace(g, "x"), g.lastIndex, "zzz".replace(g, () => "x"), g.lastIndex);
log("wide", (wide + "-" + wide).replace(/-/g, "+") === wide + "+" + wide, "a-b".replace(/-/, wide) === "a" + wide + "b");
// What exec gives is an array like any other.
const m = /b(c)/.exec("abcd");
m.extra = 1; m.push("more"); m.index = 9;
log("result", Array.isArray(m), m.length, show(m), Object.getPrototypeOf(m) === Array.prototype, JSON.stringify(Object.getOwnPropertyDescriptor(/a/.exec("a"), "index")), show(/a/.exec("a")));
// Patterns a program changed.
const frozen = Object.freeze(/a/g);
log("frozen", attempt(() => frozen.exec("a")), attempt(() => frozen.test("b")), attempt(() => "a".replace(frozen, "b")));
const own = /a/; own.exec = () => { log("own exec"); return null; };
log("own", own.test("a"), own.exec("a"), "a".replace(own, "b"));
class Sub extends RegExp { exec(s) { log("sub exec"); return super.exec(s); } }
log("subclass", new Sub("a").test("a"), show(new Sub("a").exec("a")), "a".replace(new Sub("a"), "b"));
log("detached", attempt(() => RegExp.prototype.exec.call({}, "a")), attempt(() => RegExp.prototype.exec("a")), show(RegExp.prototype.exec.call(/a/, "a")));
const exec = RegExp.prototype.exec, replace = String.prototype.replace, symbolReplace = RegExp.prototype[Symbol.replace];
RegExp.prototype.exec = function (s) { log("patched exec"); return exec.call(this, s); };
log("patched", /a/.test("a"), show(/a/.exec("a")), "a".replace(/a/, "b"));
RegExp.prototype.exec = exec;
RegExp.prototype[Symbol.replace] = function () { return "patched replace"; };
log("patched", "a".replace(/a/, "b"), /a/.test("a"));
Object.defineProperty(RegExp.prototype, Symbol.replace, { value: symbolReplace, writable: true, configurable: true, enumerable: false });
String.prototype.replace = function () { return "mine"; };
log("patched", "a".replace(/a/, "b"));
String.prototype.replace = replace;
log("restored", "a".replace(/a/, "b"), /a/.test("a"), show(/a/.exec("a")));
module.exports = lines.join("\n");
