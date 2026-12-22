// v8.serialize decides kinds by brands, not instanceof.
const log = [];
const t = (label, f) => {
  try {
    const r = f();
    log.push(label + " " + (r === undefined ? "" : String(r)));
  } catch (e) {
    log.push(label + " ! " + e.name + " " + e.message);
  }
};
const v8 = require("v8");
const rt = (v) => v8.deserialize(v8.serialize(v));
const show = (v) => require("util").inspect(v, { breakLength: Infinity });

t("inherit date", () => show(rt(Object.create(new Date(0)))));
t("inherit map", () => show(rt(Object.create(new Map()))));
t("fake date", () => show(rt(Object.setPrototypeOf({ a: 1 }, Date.prototype))));
t("date no proto", () => show(rt(Object.setPrototypeOf(new Date(0), null))));
t("map no proto", () => show(rt(Object.setPrototypeOf(new Map([[1, 2]]), null))));
t("proxy", () => rt(new Proxy({}, {})));
t("boxsym", () => rt(Object(Symbol("b"))));
t("boxbig", () => show(rt(Object(5n))));
t("weakmap", () => rt(new WeakMap()));
t("weakref", () => rt(new WeakRef({})));
t("promise", () => rt(Promise.resolve()));
t("fn", () => rt(function f() {}));
t("err", () => { const e = new TypeError("m"); delete e.stack; return show(rt(e)); });
const stack = (e) => { const d = Object.getOwnPropertyDescriptor(e, "stack"); return [d !== undefined, d && d.enumerable, e.stack === undefined ? "undefined" : String(e.stack).split("\n")[0], Object.getOwnPropertyNames(e)]; };
t("stack untouched", () => stack(rt(new TypeError("m"))));
t("stack deleted", () => { const e = new TypeError("m"); delete e.stack; return stack(rt(e)); });
t("stack undefined", () => { const e = new TypeError("m"); e.stack = undefined; return stack(rt(e)); });
t("stack string", () => { const e = new TypeError("m"); e.stack = "S"; return stack(rt(e)); });
t("stack number", () => { const e = new TypeError("m"); e.stack = 5; return stack(rt(e)); });
t("stack no message", () => { const e = new Error(); delete e.stack; return stack(rt(e)); });
t("fake err", () => show(rt(Object.create(Error.prototype))));
t("patched", () => {
  const f = Map.prototype.forEach, g = Date.prototype.getTime;
  Map.prototype.forEach = Date.prototype.getTime = () => { log.push("called"); };
  try { return show(rt([new Map([[1, 2]]), new Date(0)])); }
  finally { Map.prototype.forEach = f; Date.prototype.getTime = g; }
});

module.exports = log.join("\n");
