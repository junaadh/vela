// Names in stack traces: inferred names, receiver types, sort frames.
const short = (line) => line.trim().replace(/\(?(?:[^\s()]*[\/\\])?[^\s()\/\\]*\.js:\d+:\d+\)?$/, (m) => m.startsWith("(") ? "(F)" : "F");
function t(label, f, lines = 1) {
  try { f(); console.log(label, "no error"); }
  catch (e) { console.log(label, "|", e.stack.split("\n").slice(2, 2 + lines).map(short).join(" | ")); }
}
function E() { throw new Error("x"); }
const a = {}, b = {};

// inferred names
exports.thrower = () => { E() }; t("exports", () => exports.thrower());
module.exports.zz = function () { E() }; t("module.exports", () => module.exports.zz());
a.b = {}; a.b.c = function () { E() }; t("a.b.c", () => a.b.c());
a.b.d = async () => {}; a.b.d = () => E(); t("arrow member", () => a.b.d());
a["q r"] = function () { E() }; t("string key", () => a["q r"]());
const k = "z"; a[k] = function () { E() }; t("computed", () => a[k]());
a[0] = function () { E() }; t("index", () => a[0]());
a.cond = k ? function () { E() } : null; t("conditional", () => a.cond());
a.or = null || function () { E() }; t("or", () => a.or());
a.log ||= function () { E() }; t("or assign", () => a.log());
a.comma = (0, function () { E() }); t("comma", () => a.comma());
a.x = b.y = function () { E() }; t("chain", () => a.x()); t("chain other", () => b.y.call(null));
a.arr = [function () { E() }]; t("array literal", () => a.arr[0]());
function wrap(f) { return f }
a.w = wrap(function () { E() }); t("call argument", () => a.w());
a.iife = (function () { return function () { E() } })(); t("from iife", () => a.iife());
function P() {} P.prototype.go = function () { E() }; t("prototype", () => new P().go());
function F() { this.m = () => E(); a.inF = function () { E() } } const made = new F();
t("this in ctor", () => made.m.call(null)); t("member in ctor", () => a.inF.call(null));
function low() { this.n = function () { E() } } const l = {}; low.call(l); t("this in lower", () => l.n.call(null));
class C { constructor() { this.h = () => E() } later() { this.i = () => E() } }
const c = new C(); c.later(); t("class ctor this", () => c.h.call(null)); t("method this", () => c.i.call(null));
a.K = function () { E() }; t("new member", () => new a.K());
a.Cl = class { constructor() { E() } }; t("new class member", () => new a.Cl());
a.Cm = class { m() { E() } static s() { E() } }; t("class member method", () => new a.Cm().m()); t("class member static", () => a.Cm.s());
console.log("names", JSON.stringify([exports.thrower.name, a.b.c.name, a.x.name, a.K.name, a.Cl.name]));

// receiver types
function run() { E() }
class Base { run() { E() } static make() { E() } get x() { E() } set y(v) { E() } }
class Derived extends Base {}
t("inherited", () => new Derived().run());
t("static", () => Base.make()); t("static inherited", () => Derived.make());
t("getter", () => new Derived().x); t("setter", () => { new Base().y = 1 });
const n = Object.create(null); n.go = function () { E() }; t("null proto", () => n.go());
t("top level", () => run());
t("literal", () => ({ run }).run());
t("shorthand", () => ({ go() { E() } }).go());
const r = { method: run }; t("renamed", () => r.method());
const two = { p: run, q: run }; t("two names", () => two.p());
const d = new Derived(); d.alias = Base.prototype.run; t("alias", () => d.alias());
const arr = []; arr.go = run; t("array", () => arr.go());
const fn = function () {}; fn.go = run; t("function", () => fn.go());
const C2 = class {}; const c2 = new C2(); c2.z = run; t("class const", () => c2.z());
const anon = new (class {})(); anon.z = run; t("anonymous class", () => anon.z());
t("tag", () => ({ [Symbol.toStringTag]: "Tagged", z: run }).z());
t("map", () => { const m = new Map(); m.z = run; m.z() });
t("create", () => Object.create(Derived.prototype).run());
t("created plain", () => Object.create({ go: run }).go());
t("call object", () => run.call({})); t("call null", () => run.call(null)); t("global", () => { globalThis.gg = run; globalThis.gg() });
Number.prototype.boom = function () { "use strict"; E() }; t("number strict", () => (5).boom());
String.prototype.boom = function () { E() }; t("string sloppy", () => "s".boom());
t("receiver reused", () => { const o = { go() { const x = [1, 2, 3].join(); E() } }; o.go() });
t("nested receivers", () => { const inner = new Derived(); const outer = { go() { inner.run() } }; outer.go() }, 2);

// sort frames
t("sort", () => [3, 2, 1].sort(() => E()), 2);
t("sort named", () => [3, 2, 1].sort(function cmp() { E() }), 2);
t("toSorted", () => [3, 2, 1].toSorted(() => E()), 2);
t("sort member", () => [3, 2, 1].sort(a.b.c), 2);
t("sort caught inside", () => { [2, 1].sort((x, y) => { try { E() } catch {} return x - y }); E() });

// prepareStackTrace section: every getter of each call site, the innermost ones.
const base = (s) => (s == null ? s : String(s).replace(/(?:[^\s()]*[\/\\])?([^\s()\/\\]+\.js)/g, "$1"));
const getters = ["getTypeName", "getFunctionName", "getMethodName", "getFileName", "getLineNumber", "getColumnNumber",
  "isConstructor", "isToplevel", "isAsync", "isEval", "isNative"];
function show(label, error, count) {
  const before = Error.prepareStackTrace;
  Error.prepareStackTrace = (_, sites) => sites.slice(0, count + 1);
  const sites = error.stack.filter((site) => !String(site.getFileName()).startsWith("node:"));
  Error.prepareStackTrace = before;
  for (const site of sites.slice(0, count)) {
    const values = getters.map((g) => JSON.stringify(base(site[g]())) ?? "undefined");
    console.log(label, "|", values.join(" "), "|", base(site.toString()));
  }
}
const make = () => { const e = new Error("p"); return e };
function capture(label, call, count = 2) {
  let error;
  call(() => { error = new Error("p"); return 0 });
  show(label, error, count);
}
function plainFn(site) { return site() }
const obj = { method(site) { return site() } };
obj.renamed = plainFn;
class K { m(site) { return site() } static s(site) { return site() } constructor(site) { if (site) site() } #p(site) { return site() } priv(site) { return this.#p(site) } }
class L extends K {}
function Old(site) { site() }
const inferred = {}; inferred.arrow = (site) => site();
capture("plain", (s) => plainFn(s));
capture("method", (s) => obj.method(s));
capture("renamed", (s) => obj.renamed(s));
capture("class method", (s) => new K().m(s));
capture("inherited", (s) => new L().m(s));
capture("static", (s) => K.s(s));
capture("static inherited", (s) => L.s(s));
capture("private", (s) => new K().priv(s));
capture("constructor", (s) => new K(s));
capture("derived constructor", (s) => new L(s), 3);
capture("function constructor", (s) => new Old(s));
capture("inferred", (s) => inferred.arrow(s));
capture("null proto", (s) => { const n = Object.create(null); n.go = plainFn; n.go(s) });
capture("primitive", (s) => { Number.prototype.go = function (f) { return f() }; (1).go(s) });
capture("forEach thisArg", (s) => [1].forEach(function each() { s() }, obj), 3);
capture("sort", (s) => [2, 1].sort(function cmp() { s(); return 0 }), 3);
const lib = require("./stack-names-lib-a.js");
capture("cross method", (s) => lib.callMethod(s), 3);
capture("cross class", (s) => lib.callClass(s), 3);
capture("cross static", (s) => lib.callStatic(s), 3);
capture("cross new", (s) => lib.callNew(s), 3);
capture("cross plain", (s) => lib.callPlain(s), 3);
capture("cross renamed", (s) => lib.callRenamed(s), 3);
capture("cross map thisArg", (s) => { require("./stack-names-lib-b.js").api.site = s; lib.callEach(s) }, 4);
// A thrown error of the VM itself.
try { obj.fail = function () { null.x }; obj.fail() } catch (e) { show("vm error", e, 1) }
show("module top", new Error("top"), 1);
// Text of e.stack across files, and after the receiver changes between captures.
function text(e, n) { return e.stack.split("\n").slice(1, 1 + n).map((l) => base(l.trim())).join(" | ") }
{ let e; lib.callMethod(() => { e = new Error("p") }); console.log("cross text", text(e, 3)); }
{ const run = function () { return new Error("loop") }; const a = { run }, c = new K(); c.run = run; const all = [];
  for (const o of [a, c, a, c]) all.push(text(o.run(), 1)); console.log("alternating", all.join(" ; ")); }
(async () => {
  class A { async go() { await null; throw new Error("late") } async first() { throw new Error("now") } }
  class B extends A {}
  const outer = { async run() { await new B().go() } };
  for (const [label, f] of [["async resumed", () => outer.run()], ["async object", () => ({ async f() { await 1; throw new Error("o") } }).f()]]) {
    try { await f() } catch (e) { show(label, e, 3); }
  }
  const gen = { *items() { yield 1; throw new Error("g") } };
  const it = gen.items(); it.next();
  try { it.next() } catch (e) { show("generator", e, 1) }
})();
