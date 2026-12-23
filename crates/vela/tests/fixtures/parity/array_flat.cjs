// Array.prototype.flat over every kind of item and depth.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.map(String).join(' ')) };
// Array.prototype.flat: what the direct way must keep.
const log = (...a) => console.log(...a);
const show = (v) => {
  if (!Array.isArray(v)) return typeof v === "object" && v !== null ? "obj:" + Object.prototype.toString.call(v) : String(v);
  const parts = [];
  for (let i = 0; i < v.length; i++) parts.push(i in v ? show(v[i]) : "<hole>");
  return "[" + parts.join(",") + "]";
};
const t = (label, fn) => {
  try {
    log(label, fn());
  } catch (e) {
    log(label, "threw", e.constructor.name, e.message);
  }
};
const nested = () => [1, [2, [3, [4, [5]]]], [], 6];

t("default", () => show(nested().flat()));
for (const d of [undefined, 0, -0, -1, -Infinity, NaN, 0.9, 1.9, 2, 3, 4, 63, 64, 65, 1e9, Infinity]) {
  t("depth " + d, () => show(nested().flat(d)));
}
for (const [label, d] of [["string", "2"], ["null", null], ["bool", true], ["array", [2]]]) {
  t("depth " + label, () => show(nested().flat(d)));
}
t("depth object", () => { let n = 0; const r = nested().flat({ valueOf() { n++; return 2; } }); return show(r) + " " + n; });
t("depth symbol", () => show(nested().flat(Symbol())));
t("depth bigint", () => show(nested().flat(1n)));
t("fresh", () => { const a = [1, [2]]; const b = a.flat(0); return [b !== a, b[1] === a[1], show(b)].join(); });
t("length and name", () => [Array.prototype.flat.length, Array.prototype.flat.name].join());

// Holes at every level, undefined kept.
t("holes", () => show([1, , [2, , [3, , 4]], , undefined, [undefined]].flat(Infinity)));
t("holes at depth 0", () => show([1, , [2, , 3]].flat(0)));
t("only holes", () => show([, , [, ,]].flat()));
t("new Array", () => show(new Array(3).flat()) + show([new Array(2), 1].flat()));
t("result not holey", () => { const r = [1, , 2].flat(); return Object.keys(r).join() + " " + r.length; });
t("nan and strings", () => show([NaN, "ab", ["cd"], null, [null]].flat()));

// Deep nesting and cycles.
const deep = (n) => { let a = [0]; for (let i = 0; i < n; i++) a = [a]; return a; };
for (const n of [62, 63, 64, 65, 200, 1000]) {
  t("deep " + n, () => show(deep(n).flat(Infinity)));
  t("deep " + n + " to 63", () => show(deep(n).flat(63)).length);
}
t("cycle infinite", () => { const a = [1]; a.push(a); return show(a.flat(Infinity)); });
t("cycle two wide", () => { const a = []; a.push(a, a); return show(a.flat(Infinity)); });
t("cycle finite", () => { const a = [1]; a.push(a); return a.flat(100).length; });
t("shared child", () => { const c = [1, 2]; return show([c, c, [c]].flat(2)); });

// Things that are or look like arrays.
class Sub extends Array {}
t("subclass receiver", () => { const r = Sub.from([1, [2]]).flat(); return [r instanceof Sub, show(r)].join(); });
t("subclass item", () => show([Sub.from([1, [2]]), 3].flat(2)));
t("subclass item depth 0", () => { const r = [Sub.from([1])].flat(0); return r[0] instanceof Sub; });
t("proxy item", () => { const seen = []; const p = new Proxy([1, [2]], { get(o, k) { seen.push(String(k)); return o[k]; }, has(o, k) { seen.push("has " + String(k)); return k in o; } }); return show([p].flat(2)) + " " + seen.join("|"); });
t("proxy item depth 0", () => { const p = new Proxy([1], {}); return [p].flat(0)[0] === p; });
t("proxy of object", () => show([new Proxy({ a: 1 }, {})].flat()));
t("revoked proxy item", () => { const r = Proxy.revocable([], {}); r.revoke(); return show([r.proxy].flat()); });
t("revoked proxy depth 0", () => { const r = Proxy.revocable([], {}); r.revoke(); return [r.proxy].flat(0).length; });
t("proxy receiver", () => show(new Proxy([1, [2]], {}).flat()));
t("Array.prototype item", () => show([Array.prototype, 1].flat()));
t("typed and arguments", () => { const args = (function () { return arguments; })(1, 2); return show([new Uint8Array([1]), args, { length: 1, 0: "x" }].flat()); });
t("array-like receiver", () => show(Array.prototype.flat.call({ length: 3, 0: [1], 2: 2 })));
t("string receiver", () => show(Array.prototype.flat.call("ab")));
t("null receiver", () => Array.prototype.flat.call(null));
t("undefined receiver", () => Array.prototype.flat.call(undefined));
t("frozen", () => show(Object.freeze([1, Object.freeze([2])]).flat()));
t("extra props on item", () => { const c = [1]; c.extra = 2; return show([c].flat()); });
t("extra prop on receiver", () => { const a = [[1]]; a.extra = 2; return show(a.flat()); });
t("own constructor", () => { const a = [[1]]; a.constructor = { [Symbol.species]: function (n) { log("species", n); return {}; } }; return JSON.stringify(a.flat()); });
t("constructor undefined", () => { const a = [[1]]; a.constructor = undefined; return show(a.flat()); });
t("constructor number", () => { const a = [[1]]; a.constructor = 1; return show(a.flat()); });
t("constructor non-constructor", () => { const a = [[1]]; a.constructor = { [Symbol.species]: 1 }; return show(a.flat()); });

// Accessors: run in order, may change the walk.
t("getter item", () => { const a = [0, [9]]; Object.defineProperty(a, 0, { get() { a[1].push(10); return [1]; }, enumerable: true }); return show(a.flat()); });
t("nested getter", () => { const c = [0]; Object.defineProperty(c, 0, { get: () => "g" }); return show([[1], c].flat()); });

// Patched built-ins.
t("prototype index", () => {
  Array.prototype[1] = "P";
  const r = show([0, , [2, , 3]].flat());
  delete Array.prototype[1];
  return r;
});
t("reparented Array.prototype", () => {
  Object.setPrototypeOf(Array.prototype, { __proto__: Object.prototype, 1: "R" });
  const r = show([0, , [2, , 3]].flat());
  Object.setPrototypeOf(Array.prototype, Object.prototype);
  return r;
});
t("Object.prototype index", () => {
  Object.prototype[1] = "O";
  const r = show([[0, ,], , 2].flat());
  delete Object.prototype[1];
  return r;
});
t("patched species", () => {
  const d = Object.getOwnPropertyDescriptor(Array, Symbol.species);
  let n = 0;
  Object.defineProperty(Array, Symbol.species, { configurable: true, get() { n++; return this; } });
  const r = show([[1]].flat());
  Object.defineProperty(Array, Symbol.species, d);
  return r + " " + n;
});
t("patched prototype constructor", () => {
  const c = Array.prototype.constructor;
  Array.prototype.constructor = { [Symbol.species]: function () { return { made: true }; } };
  const r = [[1]].flat();
  Array.prototype.constructor = c;
  return JSON.stringify(r);
});
t("after restore", () => show([[1]].flat()));
t("flatMap", () => show([1, , 3].flatMap((x) => [x, [x], , undefined])) + show([1].flatMap((x) => x)));
}
module.exports = lines.join('\n').trimEnd();
