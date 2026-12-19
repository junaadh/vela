// call, apply, bind and Reflect.apply, which the VM redirects to the function they call.
// redirected_calls.txt is what Node gives.
const log = [];
const show = (v) => Array.isArray(v) ? "[" + Array.from({ length: v.length }, (_, i) => i in v ? show(v[i]) : "-").join() + "]" : typeof v === "function" ? "fn" : typeof v === "object" && v !== null ? "{" + Object.entries(v).map(([k, x]) => k + ":" + show(x)).join() + "}" : typeof v === "string" ? JSON.stringify(v) : String(v);
const t = (label, f) => { let r; try { r = show(f()); } catch (e) { r = "! " + (e && e.name); } log.push(label + " " + r); };
function see(...a) { return [this, a]; }
const lists = { none: undefined, null: null, empty: [], two: [1, 2], holes: [1, , 3], like: { length: 2, 0: "a", 1: "b" }, gap: { length: 3, 0: "a", 2: "c" }, nolen: { 0: 1 }, neg: { length: -1 }, frac: { length: 1.9, 0: 5, 1: 6 }, nan: { length: NaN, 0: 1 }, strlen: { length: "2", 0: 1, 1: 2 }, set: new Set([1, 2]), map: new Map([[1, 2]]), typed: new Uint8Array([7, 8]), string: "ab", number: 5, bool: true, symbol: Symbol(), boxed: Object("xy"), fn: function (a, b) {}, frozen: Object.freeze([4, 5]), inherits: Object.create({ length: 1, 0: "i" }) };
for (const [n, l] of Object.entries(lists)) { t("apply " + n, () => see.apply("T", l)); t("Reflect.apply " + n, () => Reflect.apply(see, "T", l)); t("Reflect.construct " + n, () => { function C(...a) { this.a = a; } return Reflect.construct(C, l); }); }
t("apply no args", () => see.apply());
t("apply arguments", () => (function () { return see.apply(this, arguments); }).call("T", 1, 2, 3));
t("arguments changed", () => (function () { arguments[1] = "w"; arguments.length = 2; return see.apply(0, arguments); })(1, 2, 3));
t("arguments longer", () => (function () { arguments.length = 4; return see.apply(0, arguments); })(1, 2)); t("arguments deleted", () => (function () { delete arguments[0]; return see.apply(0, arguments); })(1, 2));
t("arguments getter", () => (function () { let n = 0; Object.defineProperty(arguments, 0, { get() { return "g" + n++; } }); return see.apply(0, arguments); })(1, 2));
t("holes inherit", () => { Array.prototype[1] = "p"; try { return see.apply(0, [1, , 3]); } finally { delete Array.prototype[1]; } });
t("element getter", () => { const a = [1, 2]; Object.defineProperty(a, 0, { get: () => "got" }); return see.apply(0, a); });
t("iterator not asked", () => { const a = [1, 2]; a[Symbol.iterator] = () => { throw 1; }; const old = Array.prototype[Symbol.iterator]; Array.prototype[Symbol.iterator] = function () { throw new RangeError(); }; let r; try { const x = see.apply(0, a), y = Reflect.apply(see, 0, [3]); r = [x[1][0], x[1][1], y[1][0]]; } catch (e) { r = e.name; } finally { Array.prototype[Symbol.iterator] = old; } return r; });
t("list traps", () => { const l = []; const p = new Proxy({ length: 2, 0: "a", 1: "b" }, { get: (o, k) => { l.push(String(k)); return o[k]; }, has: (o, k) => { l.push("has " + String(k)); return k in o; } }); const r = see.apply(0, p); return [r, l]; });
t("not functions", () => [() => see.apply.call({}, 0, []), () => Reflect.apply({}, 0, []), () => Function.prototype.call.call(1), () => Function.prototype.apply.call(undefined), () => Function.prototype.bind.call(5)].map((f) => { try { return f(); } catch (e) { return e.name; } }));
class K { constructor(a) { this.a = a; } m() { return this; } static s() { return this === K; } }
t("nested", () => [see.call.call(see, 1, 2), see.apply.call(see, 1, [2]), see.call.apply(see, [1, 2, 3]), see.apply.apply(see, [1, [2, 3]]), Reflect.apply(Function.prototype.call, see, [1, 2]), Reflect.apply(Reflect.apply, null, [see, 1, [2]])]);
t("bound", () => [see.bind()(), see.bind(1)(2), see.bind(1, 2)(), see.bind(1, 2, 3)(4, 5), see.bind(1, 2).call(7, 8), see.bind(1, 2).apply(7, [8, 9]), see.bind(1, 2).bind(3, 4)(5), Reflect.apply(see.bind(1, 2), 7, [8])]);
t("bound arrow", () => ((...a) => a).bind(1, 2)(3));
t("uncurried", () => { const uncurry = Function.prototype.bind.bind(Function.prototype.call); const slice = uncurry(Array.prototype.slice), has = uncurry(Object.prototype.hasOwnProperty); return [slice([1, 2, 3], 1), has({ a: 1 }, "a"), has({}, "a"), uncurry(see)(1, 2, 3)]; });
t("apply bound", () => { const applyBind = Function.prototype.bind.bind(Function.prototype.apply); return [applyBind(see)(1, [2, 3]), applyBind(Math.max)(null, [3, 9, 2]), applyBind(Array.prototype.push, [])([1, 2])]; });
t("new bound", () => { function C(a, b) { this.a = a; this.b = b; this.t = new.target === C; } const Bd = C.bind({ no: 1 }, 1); const x = new Bd(2); return [x, x instanceof C, x instanceof Bd, Object.getPrototypeOf(x) === C.prototype, "prototype" in Bd]; });
t("new bound class", () => { const Bd = K.bind(null, 5); const x = new Bd(6); class L extends Bd {} return [x, x instanceof K, new L(), new L() instanceof K]; });
t("new unbound", () => { new ((() => {}).bind())(); }); t("instanceof bound twice", () => new K(1) instanceof K.bind().bind()); t("instanceof bound arrow", () => ({}) instanceof (() => {}).bind());
t("Reflect.construct bound", () => { function C(...a) { this.a = a; this.t = new.target === C; } class D {} const r = Reflect.construct(C.bind(0, 1), [2], D); return [r, r instanceof D]; });
t("names", () => [see.bind().name, see.bind().bind().name, (() => {}).bind().name, K.bind().name, see.bind().length, function (a, b, c) {}.bind(0, 1).length, K.bind(0, 1, 2).length]);
t("bound keys", () => { const b = see.bind(1); b.x = 1; return [Object.keys(b), Reflect.ownKeys(b).map(String), Object.isFrozen(Object.freeze(b)), b(2)]; });
t("bound args kept", () => { const o = { n: 1 }; const b = see.bind(o, o); o.n = 2; for (let i = 0; i < 20000; i++) ({ i }); return b(); });
t("callbacks", () => { const add = function (a, b) { return this.k + a + b; }; const b = add.bind({ k: 1 }, 10); return [[1, 2].map(b), [1, 2].reduce(add.bind({ k: 0 })), "a-b".replace(/-/, see.bind(0, "x")).length, [3, 1, 2].sort(((s, a, b) => s * (a - b)).bind(null, -1)), Array.from([1, 2], b)]; });
t("accessor bound", () => { const o = { k: 3 }; Object.defineProperty(o, "g", { get: function (x) { return [this.q, x]; }.bind({ q: 4 }, 5), set: function (a, v) { o.k = a + v; }.bind(null, 1) }); const g = o.g; o.g = 6; return [g, o.k]; });
t("method this", () => { const k = new K(8); return [k.m.call(k) === k, k.m.apply(k) === k, k.m.bind(k)() === k, K.s.call(K), K.s.bind(K)()]; });
t("throws", () => { const f = () => { throw new RangeError("x"); }; return [() => f.apply(), () => f.bind()(), () => Reflect.apply(f, 0, [])].map((g) => { try { g(); } catch (e) { return e.message; } }); });
t("generator", () => { function* g(...a) { yield this.v; yield* a; } return [[...g.apply({ v: 1 }, [2, 3])], [...g.bind({ v: 4 }, 5)(6)], [...g.call({ v: 7 })]]; });
t("proxy callee", () => { const l = []; const p = new Proxy(see, { apply: (f, self, a) => { l.push(self, a.length); return f.apply(self, a); } }); return [p.call(1, 2), p.apply(3, [4, 5]), p.bind(6, 7)(8), Reflect.apply(p, 9, [1]), l]; });
t("depth", () => { let n = 0; const down = function () { n++; down.apply(null, []); }; try { down(); } catch (e) { return [e.name, n > 500]; } }); t("depth bound", () => { let n = 0, b; const f = function () { n++; b(); }; b = f.bind(null, 1); try { b(); } catch (e) { return [e.name, n > 500]; } });
t("many", () => [Math.max.apply(null, Array.from({ length: 50000 }, (_, i) => i)), (function () { return arguments.length; }).apply(null, new Array(1000)), see.apply(0, Array.from({ length: 300 }, (_, i) => i))[1].length]);
t("replaced call", () => { const f = () => 1; f.call = () => "mine"; f.apply = () => "own"; return [f.call(), f.apply()]; });
t("evaluated", () => [new Function("a", "return [a]").apply(1, [2]), new Function("a", "b", "return a + b").bind(null, 1)(2), (0, eval)("(function () { return see2.apply(this, arguments); })") ? "ok" : 0]);
t("stack", () => { function inner() { return new Error().stack.split("\n").slice(1, 4).map((l) => l.trim().split(" ")[1]); } function outer() { return inner.apply(null, []); } function outer2() { return inner.bind(null)(); } return [outer().slice(0, 2), outer2().slice(0, 2)]; });
log.join("\n");
