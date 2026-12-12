import * as ns from "./m.mjs";
const out = [];
const d = Object.getOwnPropertyDescriptor(ns, "count");
out.push(JSON_s(d), Object.prototype.toString.call(ns), String(ns[Symbol.toStringTag]), Object.getOwnPropertySymbols(ns).length);
const t = Object.getOwnPropertyDescriptor(ns, Symbol.toStringTag);
out.push(t.value, t.writable, t.enumerable, t.configurable);
const copy = { ...ns }; ns.bump(); out.push(Object.keys(copy).join(), copy.count, ns.count, typeof copy.bump);
const { count, ...rest } = ns; out.push(count, Object.keys(rest).join());
const getters = { a: 1, get b() { return this.a + 1; }, c: 3 }; const g2 = { ...getters, z: 0 }; out.push(JSON_s(Object.getOwnPropertyDescriptor(g2, "b")), Object.keys(g2).join());
let calls = 0; const counted = { get x() { calls++; return calls; } }; const { ...r2 } = counted; out.push(r2.x, calls);
out.push(Object.isExtensible(ns), Object.isFrozen(ns), Object.isSealed(ns));
function JSON_s(o) { return Object.keys(o).map((k) => k + "=" + o[k]).join(","); }
"" + out.join(" | ");
