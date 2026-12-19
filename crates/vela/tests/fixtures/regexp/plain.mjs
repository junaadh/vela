// The string methods on an unmodified regular expression, which the VM matches in one go,
// and everything that must stop it from doing so. plain.txt is Node 26's output, with
// console.log of the last line.
const log = [];
const t = (label, f) => { try { log.push(label + " " + JSON.stringify(f())); } catch (e) { log.push(label + " ! " + e.name); } };
const face = String.fromCharCode(0xd83d, 0xde00), lone = String.fromCharCode(0xd800), thaana = String.fromCharCode(0x780, 0x7a6, 0x784);
const texts = ["", "a", "aaa", "abcabc", "/a/:id/b/:name/", "x$y", face + "a" + face, lone + "a" + lone, thaana + "a" + thaana, "long ".repeat(60) + "a"];
const patterns = [/a/, /a/g, /^/, /$/g, /(?:)/g, /(?:)/gu, /x*/g, /x*/gu, /(a)|(b)/g, /(a)(z)?/, /\/:(\w+)/g, /\/*\*?$/, /^\/*/, /./gs, /./gu, /[^a]+/g, /A/gi, /b|$/gm];
const texts2 = ["", "-", "$&$&", "[$1|$2]", "$`<$'>", "$$", "$3$0$10", "$", "$<n>"];
for (const p of patterns) {
  t("replace " + p, () => texts.map(s => texts2.map(r => s.length < 20 ? s.replace(p, r) : s.replace(p, r).length)));
  t("function " + p, () => texts.map(s => { const seen = []; const out = s.replace(p, (...a) => { seen.push(a.slice(0, -1)); return "<" + a[0] + ">"; }); return s.length < 20 ? [out, seen, p.lastIndex] : out.length; }));
  t("match " + p, () => texts.map(s => { const m = s.match(p); return s.length < 20 ? [m, m && m.index, p.lastIndex] : m && m.length; }));
}
t("named", () => ["2026-01".replace(/(?<y>\d+)-(?<m>\d+)/, "$<m>/$<y>"), "a1".replace(/(?<n>\d)/g, (...a) => JSON.stringify(a))]);
t("sticky", () => { const r = /a/y; r.lastIndex = 1; return ["bab".replace(r, "X"), r.lastIndex, "bab".replace(r, "X"), r.lastIndex, "aab".replace(/a/gy, "X")]; });
t("lastIndex", () => { const g = /a/g, n = /a/; g.lastIndex = 2; n.lastIndex = 2; return ["aba".replace(g, "X"), g.lastIndex, "aba".replace(n, "X"), n.lastIndex, "zzz".replace(g, "X"), g.lastIndex]; });
t("lastIndex-object", () => { let calls = 0; const r = /a/; r.lastIndex = { valueOf() { calls++; return 0; } }; return ["aba".replace(r, "X"), calls]; });
t("frozen-global", () => "aba".replace(Object.freeze(/a/g), "X"));
t("frozen", () => "aba".replace(Object.freeze(/a/), "X"));
t("own-exec", () => { const r = /a/g; let n = 0; r.exec = function (s) { return n++ ? null : Object.assign(["b"], { index: 1 }); }; return "aba".replace(r, "X"); });
t("own-flags", () => { const r = /a/; Object.defineProperty(r, "flags", { value: "g" }); let n = 0; r.exec = function (s) { return n++ < 1 ? RegExp.prototype.exec.call(this, s) : null; }; return ["aba".replace(r, "X"), n]; });
t("own-global", () => { const r = /a/g; Object.defineProperty(r, "global", { value: false }); return ["aba".replace(r, "X"), "aba".match(r)]; });
t("patched-exec", () => { const old = RegExp.prototype.exec; let calls = 0; RegExp.prototype.exec = function (s) { calls++; return old.call(this, s); }; try { return ["aba".replace(/a/g, "X"), "aba".match(/a/g), calls]; } finally { RegExp.prototype.exec = old; } });
t("patched-global", () => { const old = Object.getOwnPropertyDescriptor(RegExp.prototype, "global"); Object.defineProperty(RegExp.prototype, "global", { ...old, get() { return false; } }); try { return ["aba".replace(/a/g, "X"), "aba".match(/a/g)]; } finally { Object.defineProperty(RegExp.prototype, "global", old); } });
t("patched-flags", () => { const old = Object.getOwnPropertyDescriptor(RegExp.prototype, "flags"); Object.defineProperty(RegExp.prototype, "flags", { ...old, get() { return ""; } }); try { return "aba".replace(/a/g, "X"); } finally { Object.defineProperty(RegExp.prototype, "flags", old); } });
t("restored", () => ["aba".replace(/a/g, "X"), "aba".match(/a/g)]);
t("patched-replace", () => { const old = RegExp.prototype[Symbol.replace]; RegExp.prototype[Symbol.replace] = () => "mine"; try { return "aba".replace(/a/g, "X"); } finally { RegExp.prototype[Symbol.replace] = old; } });
t("subclass", () => "aba".replace(new (class extends RegExp {})("a", "g"), "X"));
t("callback-changes-it", () => { const r = /a/g; return ["aba".replace(r, () => { r.lastIndex = 5; RegExp.prototype.extra = 1; delete RegExp.prototype.extra; return "X"; }), r.lastIndex]; });
t("callback-throws", () => "aba".replace(/a/g, () => { throw new RangeError("no"); }));
t("callback-values", () => "abc".replace(/./g, (c, i) => [undefined, null, { toString: () => "o" }][i]));
t("replacement-order", () => { const seen = []; "a".replace(/a/g, { toString() { seen.push("text"); return "$&"; } }); return seen; });
t("not-a-string", () => [String.prototype.replace.call(121, /2/, "$&$&"), /a/[Symbol.replace]("bab", 5), RegExp.prototype[Symbol.replace].call(/b/g, { toString: () => "bob" }, "-")]);
t("replaceAll", () => ["aba".replaceAll(/a/g, "$&$&"), "a.b".replaceAll(/\./g, () => "!")]);
t("global-loop", () => { let n = 0; const s = "ab".repeat(500); s.replace(/b/g, (m, at) => { n += at; return ""; }); return n; });
log.join("\n");
