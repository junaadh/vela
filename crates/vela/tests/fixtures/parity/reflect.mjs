// Reflect.
const out = [];
const o = { a: 1, get g() { return this.a * 10; }, set s(v) { this.a = v; } };
const sym = Symbol("k"); o[sym] = 2; Object.defineProperty(o, "hidden", { value: 3, enumerable: false });
out.push(Reflect.ownKeys(o).map(String).join(), Reflect.has(o, "a"), Reflect.get(o, "g"), Reflect.get(o, "g", { a: 7 }));
out.push(Reflect.set(o, "s", 5), o.a, Reflect.set(Object.freeze({ x: 1 }), "x", 2));
const recv = {}; out.push(Reflect.set(o, "fresh", 9, recv), recv.fresh, "fresh" in o);
out.push(Reflect.defineProperty(Object.freeze({}), "y", { value: 1 }), Reflect.deleteProperty(o, "a"), "a" in o, Reflect.deleteProperty(Object.freeze({ z: 1 }), "z"));
out.push(Reflect.getPrototypeOf([]) === Array.prototype, Reflect.setPrototypeOf({}, null), Reflect.setPrototypeOf(Object.preventExtensions({}), {}), Reflect.isExtensible(Object.seal({})));
out.push(Reflect.apply(Math.max, null, [1, 5, 3]), Reflect.apply(function () { return this.v; }, { v: "t" }, []));
class P { constructor(x) { this.x = x; this.nt = new.target.name; } }
class Q extends P {}
const made = Reflect.construct(P, [4], Q);
out.push(made.x, made.nt, made instanceof Q, Reflect.construct(Array, [3]).length, Reflect.construct(Date, [0]).getTime());
try { Reflect.get(1, "a"); } catch (e) { out.push(e.constructor.name, e.message); }
try { Reflect.construct(() => {}, []); } catch (e) { out.push(e.constructor.name); }
out.push(String(Reflect), Object.prototype.toString.call(Reflect), typeof globalThis.Reflect);
out.join(" | ");
