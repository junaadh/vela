"use strict";
// `Function.prototype` is a built-in function; setters on functions get the function as
// `this`; `for...in` walks prototypes that are functions.
const P = Function.prototype;
const lines = [];
const t = (name, f) => {
  let shown;
  try { shown = String(f()); } catch (error) { shown = "throws " + error.name; }
  lines.push(name + " => " + shown);
};
t("typeof", () => typeof P);
t("call", () => P(1, 2));
t("new", () => new P());
t("name", () => JSON.stringify(P.name));
t("length", () => P.length);
t("proto", () => Object.getPrototypeOf(P) === Object.prototype);
t("of functions", () => [function () {}, () => 1, class {}, Object, Math.max, P.call, Function]
  .every((f) => Object.getPrototypeOf(f) === P));
t("of async and generators", () => [async function () {}, function* () {}, async function* () {}]
  .every((f) => Object.getPrototypeOf(Object.getPrototypeOf(f)) === P));
t("toString", () => P.toString());
t("tag", () => Object.prototype.toString.call(P));
t("own", () => Object.getOwnPropertyNames(P).sort().join());
t("Function.prototype", () => JSON.stringify(Object.getOwnPropertyDescriptor(Function, "prototype"), (k, v) => typeof v === "function" ? "fn" : v));
t("Function.length", () => Function.length);
t("instanceof", () => (function () {}) instanceof Function && !(P instanceof Function) && P instanceof Object);
t("bind", () => P.bind(null)());
t("as new.target", () => Reflect.construct(String, [], P));
t("extends a function", () => { function F() {} class A extends F {} return Object.getPrototypeOf(A) === F; });
t("extends null", () => { class A extends null {} return Object.getPrototypeOf(A) === P; });
t("caller", () => P.caller);
t("arguments set", () => { P.arguments = 1; });
t("restricted", () => { const d = Object.getOwnPropertyDescriptor(P, "caller"); return [d.enumerable, d.configurable, d.get.name, d.set.name]; });
const seen = [];
Object.defineProperty(P, "zz", { set(v) { seen.push(typeof this + " " + (this === f || this === a)); }, configurable: true });
const f = function () {};
f.zz = 1;
const a = () => 1;
a.zz = 2;
t("setter receiver", () => seen.join());
delete P.zz;
const keys = (o) => { const k = []; for (const p in o) k.push(p); return k.join(); };
P.prop = 1;
function G() {}
G.own = 1;
t("for in", () => [keys(function () {}), keys((function () {}).bind({})), keys(Object.create(G)), keys(class {})].join(" | "));
delete P.prop;
module.exports = lines.join("\n");
