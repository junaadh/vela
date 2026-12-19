// A module's own names hide the built-ins of the same name, in it only.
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
function WeakMap() { return "function"; }
const WeakSet = "const";
let DataView = "let";
var escape = "var";
class FinalizationRegistry { kind = "class"; }
t("function", () => [WeakMap(), globalThis.WeakMap === WeakMap, typeof globalThis.WeakMap]);
t("const", () => [WeakSet, typeof globalThis.WeakSet]);
t("let", () => { DataView = "changed"; return [DataView, typeof globalThis.DataView]; });
t("var", () => [escape, typeof globalThis.escape]);
t("class", () => [new FinalizationRegistry().kind, globalThis.FinalizationRegistry === FinalizationRegistry]);
t("inner", () => { const Map = 1; return [Map, typeof globalThis.Map]; });
t("the rest", () => [globalThis.Map === Map, globalThis.Promise === Promise, globalThis.globalThis === globalThis]);
t("nothing else shows", () => [typeof primordials, typeof iterableOf, typeof globalObject, typeof __vela_node_version, typeof nothing]);
t("helpers", () => { const m = new Map([[1, 2]]); return [[...m], `${{ toString: () => "text" }}`, (function () { return arguments.length; })(1, 2)]; });
t("assigned", () => { globalThis.made = 1; made = 2; return [made, globalThis.made]; });
t("missing", () => missing);
t("run later", () => [new Function("return typeof WeakMap + typeof WeakSet + typeof primordials")(), (0, eval)("typeof DataView + escape('é')")]);
out.join("\n");
