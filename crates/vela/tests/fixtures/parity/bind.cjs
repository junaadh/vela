// Function.prototype.bind: shape, names, lengths, new, proxies and stack frames.
// Function.prototype.bind: what the direct way must keep.
const out = []; const log = (...a) => out.push(a.join(" "));
const t = (label, fn) => {
  try {
    log(label, JSON.stringify(fn()));
  } catch (e) {
    log(label, "threw", e.constructor.name, e.message);
  }
};
const props = (f) => Reflect.ownKeys(f).map((k) => {
  const d = Object.getOwnPropertyDescriptor(f, k);
  return [String(k), typeof d.value === "function" ? "fn" : d.value, d.writable, d.enumerable, d.configurable];
});

function plain(a, b, c) { return [this && this.tag, a, b, c, arguments.length]; }
const arrow = (a, b) => [a, b];
class K { constructor(a, b) { this.args = [a, b]; this.nt = new.target === K ? "K" : new.target.name; } }
async function af(a) { return a; }
function* gen(a) { yield a; yield this && this.tag; }
async function* ag() {}
const method = { m(x, y) { return x; } }.m;
const targets = { plain, arrow, K, af, gen, ag, method, anon: (() => function () {})(), max: Math.max, push: [].push, Array, Date, Function };

for (const [label, f] of Object.entries(targets)) {
  t("shape " + label, () => {
    const b = f.bind({ tag: "T" }, 1);
    return [b.name, b.length, props(b), Object.getPrototypeOf(b) === Function.prototype, "prototype" in b, typeof b, String(b), Object.prototype.toString.call(b)];
  });
}
t("lengths", () => [0, 1, 2, 3, 4, 9].map((n) => plain.bind(null, ...Array(n)).length));
t("twice", () => { const a = plain.bind({ tag: 1 }, 1); const b = a.bind({ tag: 2 }, 2); return [a.name, b.name, a.length, b.length, b(3, 4), props(b)]; });
t("fresh", () => { const a = plain.bind(); const b = plain.bind(); return [a === b, a(1), b(2)]; });
t("no args", () => [plain.bind()(), plain.bind(undefined)(1), plain.bind({ tag: "x" })(1, 2, 3, 4)]);
t("partials kept", () => { const o = {}; const args = [o, undefined, null, , 5]; const b = Array.of.bind(null, ...args); const r = b(6); return [r.length, r[0] === o, r, b.length]; });
t("many", () => { const b = Math.max.bind(null, ...Array.from({ length: 1000 }, (_, i) => i)); return [b(), b(5000), b.length]; });
t("loop", () => { let s = 0; const f = (...r) => r.length; for (let i = 0; i < 1000; i++) { const b = f.bind(null, 1); s += b(2) + b(); } return s; });

// new, instanceof, new.target.
t("new", () => { const B = K.bind(null, 1); const k = new B(2); return [k.args, k.nt, k instanceof K, k instanceof B, k.constructor === K]; });
t("new twice", () => { const B = K.bind(null, 1).bind(null, 2); const k = new B(3); return [k.args, k.nt, k instanceof B]; });
t("call class", () => K.bind(null)());
t("new ignores this", () => { function F(a) { this.a = a; } const that = {}; const o = new (F.bind(that, 7))(); return [o.a, that.a]; });
t("new returns object", () => { function F() { return [1]; } return new (F.bind())(); });
t("new target function", () => { function F() { return { nt: new.target === F }; } const B = F.bind(); return [new B().nt, B()]; });
t("subclass", () => { class D extends K {} const B = D.bind(null, 0); const d = new B(1); return [d.nt, d instanceof D, d instanceof B]; });
t("Reflect.construct", () => { class N {} const B = K.bind(null, 1); const a = Reflect.construct(B, [2], N); const b = Reflect.construct(B, [2], B); return [a.nt, a instanceof N, b.nt, b instanceof K]; });
t("bound as new.target", () => { const B = K.bind(); const o = Reflect.construct(K, [], B); return [o instanceof K, o.nt]; });
t("extends bound", () => { const B = K.bind(); class E extends B {} });
t("extends bound with prototype", () => { const B = K.bind(null, 1); B.prototype = { hi: true }; class E extends B {} const e = new E(2); return [e.args, e.nt, e instanceof E]; });
t("not constructors", () => [arrow, method, af, gen, Math.max].map((f) => { try { new (f.bind())(); return "made"; } catch (e) { return e.constructor.name; } }));
t("new builtins", () => [new (Array.bind(null, 3))().length, new (Date.bind(null, 0))().getTime()]);
t("hasInstance", () => { const B = plain.bind(); return [new plain() instanceof B, ({}) instanceof B, B[Symbol.hasInstance](new plain())]; });
t("hasInstance not bound", () => { function F() {} const has = Function.prototype[Symbol.hasInstance]; const made = new F(); const bare = [has.call(F, made), has.call(Object, made)]; F.own = 1; return [...bare, has.call(F, made), has.call(F, {}), made instanceof F]; });

// name and length that are not the plain ones.
const named = (name, length) => { function f() {} if (name !== undefined) Object.defineProperty(f, "name", name); if (length !== undefined) Object.defineProperty(f, "length", length); return f; };
const look = (f, ...a) => { const b = f.bind(null, ...a); return [b.name, b.length]; };
t("name value", () => look(named({ value: "other" })));
t("name empty", () => look(named({ value: "" })));
t("name number", () => look(named({ value: 5 })));
t("name symbol", () => look(named({ value: Symbol("s") })));
t("name writable", () => { const f = named({ value: "w", writable: true }); f.name = "v"; return look(f); });
t("name deleted", () => { const f = named(); delete f.name; return look(f); });
t("name getter", () => { const seen = []; const f = named({ get() { seen.push("name"); return "g"; } }, { get() { seen.push("length"); return 3; } }); return [look(f, 1), seen]; });
t("static name method", () => { class S { static name() {} } return look(S); });
t("static name string", () => { class S { static name = "nm"; static length = 4; } return look(S, 1); });
for (const [label, value] of [["0", 0], ["-0", -0], ["1.5", 1.5], ["-3", -3], ["inf", Infinity], ["-inf", -Infinity], ["nan", NaN], ["big", 2 ** 40], ["string", "7"], ["object", {}]]) {
  t("length " + label, () => { const b = named(undefined, { value }).bind(null, 1); return [String(b.length), Object.is(b.length, -0)]; });
}
t("length deleted", () => { const f = named(); delete f.length; return look(f); });
t("props touched first", () => { function q(a) {} q.extra = 1; q.name; return [look(q), props(q.bind())]; });
t("frozen target", () => look(Object.freeze(function fz(a, b) {})));
t("reparented target", () => { const f = named(); Object.setPrototypeOf(f, null); const b = Function.prototype.bind.call(f); return [b.name, Object.getPrototypeOf(b) === Function.prototype]; });
t("result is ordinary", () => { const b = plain.bind(); b.x = 1; return [b.x, Object.keys(b), delete b.name, b.name, Object.isExtensible(b)]; });

// Proxies and non-functions.
t("proxy target", () => { const seen = []; const p = new Proxy(plain, { get(o, k) { seen.push("get " + String(k)); return o[k]; }, getPrototypeOf(o) { seen.push("proto"); return Reflect.getPrototypeOf(o); }, getOwnPropertyDescriptor(o, k) { seen.push("own " + String(k)); return Reflect.getOwnPropertyDescriptor(o, k); } }); const b = p.bind({ tag: "p" }, 1); const r = b(2); return [b.name, b.length, r]; });
for (const [label, value] of [["object", {}], ["undefined", undefined], ["number", 1], ["string", "f"]]) {
  t("bind " + label, () => Function.prototype.bind.call(value));
}
t("bind itself", () => { const b = Function.prototype.bind.bind(plain); return [b.name, b.length, b({ tag: "z" }, 1)()]; });
t("bound call apply", () => { const b = plain.bind({ tag: 1 }, 1); return [b.call({ tag: 2 }, 2), b.apply({ tag: 3 }, [3]), Reflect.apply(b, null, [4]), [5].map(b)[0]]; });

// Async and generators.
t("generator", () => [...gen.bind({ tag: "G" }, 1)()]);
t("generator instance", () => gen.bind()() instanceof gen);
t("kinds", () => [af, gen, ag].map((f) => Object.prototype.toString.call(f.bind())));
t("patched Function.prototype.name", () => { const d = Object.getOwnPropertyDescriptor(Function.prototype, "name"); Object.defineProperty(Function.prototype, "name", { value: "PN", configurable: true }); const f = named(); delete f.name; const r = [look(f), look(plain)]; Object.defineProperty(Function.prototype, "name", d); return r; });

// Stack traces: the frames a bound function shows.
const frames = (e) => e.stack.split("\n").slice(0, 3).map((l) => l.trim().replace(/\(?[^()\s]*bind\.cjs:\d+:\d+\)?/, "@"));
function boom() { throw new Error("boom"); }
function Boom() { throw new Error("Boom"); }
t("stack call", () => { try { boom.bind()(); } catch (e) { return frames(e); } });
t("stack new", () => { const B = Boom.bind(); try { new B(); } catch (e) { return frames(e); } });
t("stack method", () => { const o = { run: boom.bind() }; try { o.run(); } catch (e) { return frames(e); } });

module.exports = out.join("\n");
