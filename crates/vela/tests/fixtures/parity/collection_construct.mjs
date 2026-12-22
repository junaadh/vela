// Map, Set, WeakMap and WeakSet construction, and the weak methods. The expected
// value is Node's output of this file.
const log = [];
const t = (label, f) => {
  try {
    log.push(label + " " + f());
  } catch (e) {
    log.push(label + " ! " + e.name + " " + e.message);
  }
};
const showSet = (set) => [...set].map((v) => (typeof v === "number" && v !== v ? "NaN" : Object.is(v, -0) ? "-0" : String(v))).join();

t("map empty", () => {
  const a = new Map();
  const b = new Map(undefined);
  const c = new Map(null);
  return [a.size, b.size, c.size, a instanceof Map, Object.getPrototypeOf(a) === Map.prototype].join();
});
t("set empty", () => {
  const a = new Set();
  const b = new Set(undefined);
  const c = new Set(null);
  return [a.size, b.size, c.size, a instanceof Set].join();
});
t("weak empty", () => {
  const m = new WeakMap();
  const s = new WeakSet();
  const k = {};
  m.set(k, 1);
  s.add(k);
  return [m.has(k), m.get(k), s.has(k), m instanceof WeakMap, s instanceof WeakSet].join();
});
t("set array", () => showSet(new Set([3, 1, 2, 1, -0, NaN, NaN])));
t("set hole", () => showSet(new Set([1, , 3])));
t("set string", () => showSet(new Set("ab")));
t("map iterable", () => {
  const m = new Map([["a", 1], ["b", 2]]);
  return m.get("a") + "," + m.get("b") + "," + m.size;
});
t("call map", () => Map());
t("call set", () => Set());
t("call weakmap", () => WeakMap());
t("call weakset", () => WeakSet());
t("subclass map", () => {
  class M extends Map {}
  const m = new M();
  m.set("k", 1);
  return [m.size, m.get("k"), m instanceof M, m instanceof Map].join();
});
t("subclass set", () => {
  class S extends Set {}
  return showSet(new S([1, 2, 1])) + "|" + (new S() instanceof S);
});
t("subclass weak", () => {
  class WM extends WeakMap {}
  class WS extends WeakSet {}
  const k = {};
  const m = new WM();
  const s = new WS();
  m.set(k, 2);
  s.add(k);
  return [m.get(k), s.has(k), m instanceof WM, s instanceof WS].join();
});
t("reflect other", () => {
  function Other() {}
  Other.prototype = Map.prototype;
  const m = Reflect.construct(Map, [], Other);
  return [m.size, m instanceof Map, Object.getPrototypeOf(m) === Map.prototype].join();
});
t("reflect same", () => {
  const m = Reflect.construct(Map, []);
  const s = Reflect.construct(Set, [[4, 5]]);
  return m.size + "|" + showSet(s);
});
t("patched add", () => {
  const orig = Set.prototype.add;
  Set.prototype.add = function (value) {
    return orig.call(this, value + 1);
  };
  try {
    return showSet(new Set([1, 2]));
  } finally {
    Set.prototype.add = orig;
  }
});
t("accessor add", () => {
  const orig = Object.getOwnPropertyDescriptor(Set.prototype, "add");
  Object.defineProperty(Set.prototype, "add", {
    configurable: true,
    get() {
      return orig.value;
    },
  });
  try {
    return showSet(new Set([1, 2]));
  } finally {
    Object.defineProperty(Set.prototype, "add", orig);
  }
});
t("array subclass", () => {
  class A extends Array {}
  return showSet(new Set(A.from([1, 2, 2])));
});
t("weak map methods", () => {
  const m = new WeakMap();
  const a = {};
  const b = [];
  const f = function () {};
  m.set(a, 1).set(b, 2).set(f, 3);
  const got = [m.get(a), m.get(b), m.get(f), m.has(a), m.delete(a), m.has(a), m.get(a)];
  return got.join();
});
t("weak set methods", () => {
  const s = new WeakSet();
  const a = {};
  s.add(a).add(a);
  return [s.has(a), s.delete(a), s.has(a)].join();
});
t("weak bad key", () => new WeakMap().set(1, 1));
t("weak set bad", () => new WeakSet().add(1));
t("weak symbol", () => {
  const m = new WeakMap();
  const s = new WeakSet();
  const key = Symbol("k");
  m.set(key, 9);
  s.add(key);
  return [m.get(key), s.has(key)].join();
});
t("weak primitive has", () => {
  const m = new WeakMap();
  const s = new WeakSet();
  return [m.get(1), m.has(1), m.delete(1), s.has(1), s.delete(1)].join();
});
t("weak bad receiver", () => WeakMap.prototype.get.call({}, {}));
t("weak set bad receiver", () => WeakSet.prototype.add.call({}, {}));
t("map bad receiver", () => Map.prototype.get.call({}, 1));
log.join("\n");
