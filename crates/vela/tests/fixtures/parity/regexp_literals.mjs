// Regular expression literals are new objects each time, as `new RegExp` makes them, and
// the matching shortcuts step aside for a program's own methods.
const out = [];
const t = (name, f) => {
  let shown;
  try {
    const value = f();
    shown = Object.is(value, -0) ? "-0" : typeof value === "string" || (typeof value === "object" && value !== null) ? JSON.stringify(value) : String(value);
  } catch (error) {
    shown = error.name;
  }
  out.push(name + " => " + shown);
};
const make = () => /a(b)?/g;
t("new each time", () => make() !== make());
t("properties", () => [Object.getOwnPropertyNames(make()), Object.getOwnPropertySymbols(make()).length, Object.getOwnPropertyDescriptor(make(), "lastIndex")]);
t("kind", () => [make() instanceof RegExp, make().constructor === RegExp, Object.getPrototypeOf(make()) === RegExp.prototype, Object.prototype.toString.call(make()), Object.isExtensible(make())]);
t("text", () => [String(make()), make().source, make().flags, String(/[/]\/\n/dgimsy), /(?:)/.source, new RegExp(make()).flags, new RegExp(make(), "i").flags]);
t("own lastIndex", () => { const a = make(), b = make(); a.test("ab"); return [a.lastIndex, b.lastIndex, make().lastIndex]; });
t("added property", () => { const a = make(); a.x = 1; return [Object.keys(a), Object.keys(make()), "ab".replace(a, "-")]; });
t("frozen", () => "xab".replace(Object.freeze(/a/), "-"));
t("frozen global", () => "xab".replace(Object.freeze(/a/g), "-"));
t("null", () => "null".replace(null, "-"));
t("object", () => "[object Object]".replace({}, "-"));
t("own replace", () => "ab".replace({ [Symbol.replace]: (s, r) => s + r }, "-"));
t("number receiver", () => String.prototype.replace.call(121, /2/, "-"));
t("null receiver", () => String.prototype.replace.call(null, /2/, "-"));
t("callback", () => "abcab".replace(/a(b)?/g, (...a) => JSON.stringify(a)));
t("callback sees lastIndex", () => { const r = /a/g; r.lastIndex = 5; return ["aba".replace(r, () => r.lastIndex), r.lastIndex]; });
t("callback throws", () => "ab".replace(/a/, () => { throw new RangeError("x"); }));
t("value converted", () => "ab".replace(/a/, { toString() { return "[$&]"; } }));
t("value undefined", () => "ab".replace(/a/, undefined));
t("lastIndex object", () => { const r = /a/g, log = []; r.lastIndex = { valueOf() { log.push("read"); return 0; } }; return ["aa".replace(r, "b"), log, r.lastIndex]; });
t("sticky", () => { const r = /a/y; r.lastIndex = 1; return ["aab".replace(r, "-"), r.lastIndex]; });
t("own exec", () => { const r = /a/; r.exec = () => null; return ["a".replace(r, "b"), r.test("a"), "a".match(r)]; });
t("subclass", () => { class R extends RegExp { exec(s) { return super.exec(s + "a"); } } return ["b".replace(new R("a"), "-"), new R("a").test("b")]; });
t("constructor", () => [new RegExp("a", "gi").flags, new RegExp().source, new RegExp("").source, new RegExp(undefined, "g").flags, new RegExp(null).source, new RegExp(12).source, RegExp("/").source]);
for (const flags of ["gg", "x", "uv", "", "dgimsuy"]) t("flags " + flags, () => new RegExp("a", flags).flags);
t("bad pattern", () => new RegExp("("));
const exec = RegExp.prototype.exec, replace = RegExp.prototype[Symbol.replace];
RegExp.prototype.exec = function (s) { return exec.call(this, s.toUpperCase()); };
t("patched exec", () => ["a".replace(/A/, "-"), /A/.test("a"), "a".match(/A/)]);
RegExp.prototype.exec = exec;
RegExp.prototype[Symbol.replace] = () => "patched";
t("patched replace", () => "a".replace(/a/, "-"));
RegExp.prototype[Symbol.replace] = replace;
t("restored", () => ["a".replace(/a/, "-"), /a/.test("a"), "a".match(/a/)]);
out.join("\n");
