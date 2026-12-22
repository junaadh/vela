// Map/Set delete, new Set(set)/new Map(map) copies, and Object.fromEntries.
// The expected value is Node's output of this file.
const log = [];
const t = (label, f) => {
  try {
    log.push(label + " " + f());
  } catch (e) {
    log.push(label + " ! " + e.name + " " + e.message);
  }
};
const show = (v) => (typeof v === "number" && v !== v ? "NaN" : Object.is(v, -0) ? "-0" : String(v));
const showSet = (set) => [...set].map(show).join();
const showMap = (map) => [...map].map(([k, v]) => show(k) + ":" + show(v)).join();

t("map delete", () => {
  const m = new Map([["a", 1], ["b", 2], ["a", 3]]);
  return [m.delete("a"), m.delete("a"), m.delete("z"), m.has("b"), m.size, showMap(m)].join();
});
t("set delete", () => {
  const s = new Set(["a", "b", "a"]);
  return [s.delete("a"), s.delete("a"), s.delete("z"), s.has("b"), s.size, showSet(s)].join();
});
t("delete zero nan", () => {
  const m = new Map([[-0, 1], [NaN, 2]]);
  const s = new Set([-0, NaN]);
  return [m.delete(0), m.delete(NaN), m.size, s.delete(0), s.delete(NaN), s.size].join();
});
t("delete string", () => {
  const m = new Map([["long-enough-key-for-heap", 1], ["xy", 2]]);
  return [m.delete("long-enough-key-for-heap"), m.delete("xy"), m.size].join();
});
t("delete missing", () => new Map().delete("a") + "," + new Set().delete("a"));
t("delete bad map", () => Map.prototype.delete.call({}, 1));
t("delete bad set", () => Set.prototype.delete.call({}, 1));
t("delete during iter", () => {
  const s = new Set(["a", "b", "c"]);
  const out = [];
  for (const v of s) {
    out.push(v);
    if (v === "a") s.delete("b");
  }
  return out.join() + "|" + showSet(s);
});
t("queue compact", () => {
  const s = new Set();
  for (let i = 0; i < 11; i++) s.add(i);
  for (let i = 0; i < 40; i++) {
    s.add(11 + i);
    s.delete(i);
  }
  return s.size + "|" + showSet(s);
});
t("set copy", () => {
  const a = new Set([3, 1, 2, 1, -0, NaN]);
  const b = new Set(a);
  b.add(9);
  return showSet(a) + "|" + showSet(b) + "|" + (a !== b);
});
t("set copy holes", () => {
  const a = new Set(["a", "b", "c"]);
  a.delete("b");
  return showSet(new Set(a));
});
t("map copy", () => {
  const a = new Map([["a", 1], ["b", 2]]);
  const b = new Map(a);
  b.set("c", 3);
  a.set("a", 9);
  return showMap(a) + "|" + showMap(b) + "|" + (a !== b);
});
t("map copy holes", () => {
  const a = new Map([["a", 1], ["b", 2], ["c", 3]]);
  a.delete("b");
  return showMap(new Map(a));
});
t("copy empty", () => new Set(new Set()).size + "," + new Map(new Map()).size);
t("set copy map", () => showSet(new Set(new Map([["a", 1]]))));
t("map copy set", () => {
  try {
    return showMap(new Map(new Set([1, 2])));
  } catch (e) {
    return e.name;
  }
});
t("copy weak", () => {
  const k = {};
  const wm = new WeakMap([[k, 1]]);
  const ws = new WeakSet([k]);
  try {
    new Map(wm);
    return "map-ok";
  } catch (e) {
    const a = e.name;
    try {
      new Set(ws);
      return a + ",set-ok";
    } catch (e2) {
      return a + "," + e2.name;
    }
  }
});
t("copy patched add", () => {
  const orig = Set.prototype.add;
  Set.prototype.add = function (value) {
    return orig.call(this, value + 1);
  };
  try {
    return showSet(new Set(new Set([1, 2])));
  } finally {
    Set.prototype.add = orig;
  }
});
t("copy patched set", () => {
  const orig = Map.prototype.set;
  Map.prototype.set = function (key, value) {
    return orig.call(this, key, value + 1);
  };
  try {
    return showMap(new Map(new Map([["a", 1]])));
  } finally {
    Map.prototype.set = orig;
  }
});
t("copy patched iterator", () => {
  const orig = Set.prototype[Symbol.iterator];
  Set.prototype[Symbol.iterator] = function () {
    return orig.call(new Set([9]));
  };
  try {
    return showSet(new Set(new Set([1, 2])));
  } finally {
    Set.prototype[Symbol.iterator] = orig;
  }
});
t("copy patched next", () => {
  const proto = Object.getPrototypeOf(new Set()[Symbol.iterator]());
  const orig = proto.next;
  proto.next = function () {
    return { value: 7, done: true };
  };
  try {
    return showSet(new Set(new Set([1, 2])));
  } finally {
    proto.next = orig;
  }
});
t("copy map patched next", () => {
  const proto = Object.getPrototypeOf(new Map()[Symbol.iterator]());
  const orig = proto.next;
  let n = 0;
  proto.next = function () {
    n++;
    return orig.call(this);
  };
  try {
    return showMap(new Map(new Map([["a", 1]]))) + "|" + n;
  } finally {
    proto.next = orig;
  }
});
t("copy subclass source", () => {
  class S extends Set {}
  class M extends Map {}
  return showSet(new Set(new S([1, 2]))) + "|" + showMap(new Map(new M([["a", 1]])));
});
t("copy subclass this", () => {
  class S extends Set {}
  class M extends Map {}
  return showSet(new S(new Set([1, 2]))) + "|" + showMap(new M(new Map([["a", 1]])));
});
t("from entries", () => {
  const o = Object.fromEntries([["a", 1], ["b", 2], ["a", 3]]);
  return [o.a, o.b, Object.keys(o).join(), Object.getPrototypeOf(o) === Object.prototype].join();
});
t("from empty", () => Object.keys(Object.fromEntries([])).length);
t("from proto", () => {
  const o = Object.fromEntries([["__proto__", { x: 1 }], ["a", 2]]);
  return [Object.hasOwn(o, "__proto__"), o.a, o.x, Object.getPrototypeOf(o) === Object.prototype].join();
});
t("from setter", () => {
  let called = 0;
  Object.defineProperty(Object.prototype, "hook", {
    configurable: true,
    set() {
      called++;
    },
  });
  try {
    const o = Object.fromEntries([["hook", 4]]);
    return [called, o.hook, Object.hasOwn(o, "hook")].join();
  } finally {
    delete Object.prototype.hook;
  }
});
t("from symbol", () => {
  const s = Symbol("k");
  const o = Object.fromEntries([[s, 5], [1, 6]]);
  return [o[s], o[1], Object.getOwnPropertySymbols(o).length].join();
});
t("from hole pair", () => {
  try {
    return JSON.stringify(Object.fromEntries([["a", 1], ["b"]]));
  } catch (e) {
    return e.name;
  }
});
t("from object key", () => {
  const o = Object.fromEntries([[{ toString() { return "k"; } }, 1]]);
  return o.k;
});
t("from not array", () => {
  const o = Object.fromEntries(new Map([["a", 1]]));
  return o.a;
});
t("from bad", () => Object.fromEntries(5));
log.join("\n");
