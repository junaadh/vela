// A file without "use strict": failed writes are passed over, a missing `this` is the
// global object, and code that opts into strict mode, or is in a class, stays strict.
const lines = [];
const t = (name, f) => {
  let shown;
  try { shown = JSON.stringify(f()) ?? "undefined"; } catch (error) { shown = "throws " + error.name; }
  lines.push(name + " => " + shown);
};
const frozen = Object.freeze({ a: 1, list: Object.freeze([1, 2]) });
const getter = { get a() { return 1; } };
const thrower = { set a(value) { throw new RangeError("set"); } };
const key = "a";
t("frozen", () => { frozen.a = 2; frozen.b = 3; frozen[key] = 4; return frozen; });
t("frozen list", () => { frozen.list[0] = 9; frozen.list[5] = 9; return frozen.list; });
t("getter only", () => { getter.a = 2; getter[key] = 3; return getter.a; });
t("inherited read only", () => { const o = Object.create(frozen); o.a = 5; return [o.a, Object.keys(o)]; });
t("not extensible", () => { const o = Object.preventExtensions({ a: 1 }); o.a = 2; o.b = 3; return o; });
t("primitive", () => { const s = "text"; s.extra = 1; s[key] = 2; return [s.extra, s]; });
t("value of a failed write", () => (frozen.a = 7));
t("setter throws", () => { thrower.a = 1; });
t("nullish", () => { undefined.a = 1; });
t("loop", () => { let n = 0; for (let i = 0; i < 50; i++) { frozen.a = i; n += frozen.a; } return n; });
t("strict function", () => { (function () { "use strict"; frozen.a = 2; })(); });
t("inside a strict function", () => { (function () { "use strict"; (() => { frozen.a = 2; })(); })(); });
t("class method", () => { new (class { m() { (() => { frozen.a = 2; })(); } })().m(); });
t("object method", () => { ({ m() { frozen.a = 2; } }).m(); return "kept"; });
function self() { return this === globalThis; }
function strictSelf() { "use strict"; return this === undefined; }
function after(a, b = this === globalThis, ...rest) { return [a, b, rest, this === globalThis, (() => this === globalThis)()]; }
async function later(a) { return [a, this === globalThis]; }
function* each(a) { yield a; yield this === globalThis; }
t("this", () => [self(), strictSelf(), self.call(null), self.call({}), after(1), after(1, 2, 3)]);
t("generator this", () => [...each(1)]);
t("method this", () => { const o = { f() { return this === o; }, g: self }; return [o.f(), o.g(), (0, o.g)()]; });
t("callback this", () => [1].map(function () { return this === globalThis; }));
t("construct", () => { function P(x) { this.x = x; } return new P(3); });
const WeakSet = "const";
let DataView = "let";
class Error { constructor(m) { this.m = m; } }
t("own names", () => { DataView = "changed"; return [WeakSet, typeof globalThis.WeakSet, DataView, typeof globalThis.DataView, new Error(1).m]; });
t("replaced global", () => { const old = globalThis.Set; globalThis.Set = 5; try { return Set; } finally { globalThis.Set = old; } });
later(1);
t("module arguments", () => null);
lines.push([typeof arguments, arguments.length, arguments[0] === exports, (() => arguments[2] === module)(), (function () { return arguments.length; })(1)].join());
function directive() { 'use strict'
  return this === undefined; }
function notDirective() { 'use strict'
  + ""; return this === globalThis; }
lines.push([directive(), notDirective()].join());
module.exports = lines.join("\n");
