// Properties read and written where a cache remembers them, then changed beneath it.
// cached_changes.txt is what Node gives.
const log = [];
const D = Object.defineProperty, F = Object.freeze;
const warm = (f, ...a) => { for (let i = 0; i < 50; i++) f(...a); };
const tried = (f) => { try { return String(f()); } catch (e) { return "! " + e.name; } };
const t = (label, f) => log.push(label + " " + tried(f));
const changes = {
  freeze: (o) => F(o), seal: (o) => Object.seal(o), prevent: (o) => Object.preventExtensions(o),
  "read-only": (o) => D(o, "p", { value: "ro", writable: false, configurable: true }),
  getter: (o) => D(o, "p", { get() { return "got"; }, configurable: true }),
  accessor: (o) => D(o, "p", { get() { return "got"; }, set(v) { this.seen = v; }, configurable: true }),
  proto: (o) => Object.setPrototypeOf(o, { p: "new", q: "new q" }),
  "read-only proto": (o) => Object.setPrototypeOf(o, F({ p: "new", q: "new q" })),
  "null proto": (o) => Object.setPrototypeOf(o, null),
  remove: (o) => { delete o.p; }, add: (o) => { o.q = "q"; }, "Reflect": (o) => Reflect.defineProperty(o, "p", { value: "r" }),
  "by apply": (o) => F.apply(null, [o]), "by call": (o) => D.call(null, o, "p", { value: "c", writable: false, configurable: true }),
  "by forEach": (o) => [o].forEach(F),
};
const shapes = {
  own: () => { const o = { p: 1 }; return [o, () => o]; },
  empty: () => { const o = {}; return [o, () => ({ __proto__: o })]; },
  proto: () => { const o = { p: 1 }; return [o, () => ({ __proto__: o })]; },
  "two up": () => { const o = { p: 1 }, m = { __proto__: o, m: 1 }; return [o, () => ({ __proto__: m })]; },
  middle: () => { const o = { __proto__: { p: 1 }, m: 1 }; return [o, () => ({ __proto__: o })]; },
  "three up": () => { const o = { p: 1 }, m = { __proto__: { __proto__: o } }; return [o, () => ({ __proto__: m })]; },
  class: () => { class A {} A.prototype.p = 1; return [A.prototype, () => new A()]; },
  "parent class": () => { class A {} A.prototype.p = 1; class B extends A {} return [A.prototype, () => new B()]; },
  statics: () => { class A { static p = 1; } class B extends A {} return [A, () => B]; },
  function: () => { const f = () => 1; f.p = 1; return [f, () => ({ __proto__: f })]; },
  "own function": () => { const f = () => 1; f.p = 1; return [f, () => f]; },
  "own array": () => { const a = [1]; a.p = 1; return [a, () => a]; },
};
for (const [shape, make] of Object.entries(shapes)) for (const [change, apply] of Object.entries(changes)) {
  t(shape + ", " + change, () => {
    const [changed, inst] = make();
    const read = (o) => o.p, readQ = (o) => o.q, has = (o) => "p" in o;
    const write = (o, v) => { o.p = v; return o.p; }, add = (o, v) => { o.q = v; return o.q; };
    warm(() => { const o = inst(); read(o); readQ(o); has(o); if (o !== changed) { write(o, 2); add(o, 3); } });
    if (inst() !== changed) apply(changed); else { read(changed); write(changed, 1); apply(changed); }
    return [() => read(inst()), () => readQ(inst()), () => has(inst()), () => write(inst(), 5), () => add(inst(), 6)].map(tried).join();
  });
}
t("Object.prototype", () => { const add = (o) => { o.zz = 1; return o.zz; }, read = (o) => o.zz; warm(() => { add({}); read({}); }); D(Object.prototype, "zz", { value: "o", configurable: true }); try { return [read({}), read([]), read("s"), tried(() => add({}))].join(); } finally { delete Object.prototype.zz; } });
for (const [name, value, proto] of [["String", "s", String.prototype], ["Number", 1, Number.prototype], ["Array", [], Array.prototype], ["Function", () => 1, Function.prototype]]) {
  t(name + ".prototype", () => { const read = (o) => o.zz; warm(read, value); proto.zz = 1; const first = read(value); warm(read, value); D(proto, "zz", { get() { return "got"; }, configurable: true }); const second = read(value); warm(read, value); delete proto.zz; return [first, second, read(value)].join(); });
  t(name + ".prototype method", () => { const key = name === "Number" ? "toFixed" : name === "Function" ? "bind" : "slice"; const call = (o) => typeof o[key]; const old = Object.getOwnPropertyDescriptor(proto, key); warm(call, value); D(proto, key, { value: 1, configurable: true, writable: true }); const during = call(value); D(proto, key, old); return [during, call(value)].join(); });
}
t("private fields", () => { class A { #x = 1; y = 2; get x() { return this.#x++; } } class B extends A { #z = 3; z() { return this.#z + this.y; } } let sum = 0; for (let i = 0; i < 50; i++) { const b = new B(); sum += b.x + b.z() + b.x; } return sum; });
t("private on frozen", () => { class Base { constructor(o) { return o; } } class S extends Base { #x = 7; static of(o) { return o.#x; } } const p = F({ a: 1 }), o = { __proto__: p }; const add = (q) => { q.a = 2; return q.a; }; warm(() => { new S({ __proto__: p }); }); let out; try { new S(o); out = S.of(o); } catch (e) { out = e.name; } return [out, tried(() => add(o))].join(); });
t("frozen elements", () => { const make = (i) => { const e = { props: { i } }; F(e.props); F(e); return e; }; let sum = 0; for (let i = 0; i < 100; i++) sum += make(i).props.i; return [sum, tried(() => { make(1).props.i = 2; })].join(); });
log.join("\n");
