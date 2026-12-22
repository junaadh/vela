// Map and WeakMap getOrInsert / getOrInsertComputed. The expected value is Node's
// output of this file.
const log = [];
const t = (label, f) => {
  try {
    log.push(label + " " + f());
  } catch (e) {
    log.push(label + " ! " + e.name + " " + e.message);
  }
};
const show = (v) => (typeof v === "number" && v !== v ? "NaN" : Object.is(v, -0) ? "-0" : String(v));

t("map insert", () => {
  const m = new Map();
  const a = m.getOrInsert("a", 1);
  const b = m.getOrInsert("a", 2);
  return [a, b, m.get("a"), m.size].join();
});
t("map present undef", () => {
  const m = new Map([["a", undefined]]);
  return [m.getOrInsert("a", 1), m.get("a"), m.size].join();
});
t("map zero", () => {
  const m = new Map();
  m.getOrInsert(-0, 1);
  const keys = [...m.keys()].map(show);
  return [m.get(0), m.get(-0), keys.join(), Object.is([...m.keys()][0], -0)].join();
});
t("map computed miss", () => {
  const m = new Map();
  let seen;
  const v = m.getOrInsertComputed("k", function (key) {
    seen = [this === undefined, arguments.length, key];
    return 7;
  });
  return [v, m.get("k"), seen.join()].join();
});
t("map computed hit", () => {
  const m = new Map([["k", 1]]);
  let calls = 0;
  const v = m.getOrInsertComputed("k", () => {
    calls++;
    return 2;
  });
  return [v, calls, m.get("k")].join();
});
t("map computed zero", () => {
  const m = new Map();
  let seen;
  m.getOrInsertComputed(-0, (key) => {
    seen = key;
    return 3;
  });
  return [show(seen), Object.is(seen, -0), m.get(0)].join();
});
t("map computed overwrite", () => {
  const m = new Map();
  const v = m.getOrInsertComputed("k", (key) => {
    m.set(key, 1);
    return 2;
  });
  return [v, m.get("k")].join();
});
t("map computed throw", () => {
  const m = new Map();
  try {
    m.getOrInsertComputed("k", () => {
      throw new Error("boom");
    });
  } catch (e) {
    return [e.message, m.has("k"), m.size].join();
  }
});
t("map computed bad", () => new Map().getOrInsertComputed("k", 2));
t("map computed bad undef", () => new Map().getOrInsertComputed("k"));
t("map bad receiver", () => Map.prototype.getOrInsert.call({}, "k", 1));
t("map computed bad receiver", () => Map.prototype.getOrInsertComputed.call({}, "k", () => 1));
t("map computed receiver first", () => Map.prototype.getOrInsertComputed.call({}, "k", 2));
t("weak insert", () => {
  const m = new WeakMap();
  const k = {};
  return [m.getOrInsert(k, 1), m.getOrInsert(k, 2), m.get(k)].join();
});
t("weak computed", () => {
  const m = new WeakMap();
  const k = {};
  let seen;
  const v = m.getOrInsertComputed(k, function (key) {
    seen = [this === undefined, arguments.length, key === k];
    return 4;
  });
  return [v, m.get(k), seen.join()].join();
});
t("weak computed hit", () => {
  const m = new WeakMap();
  const k = {};
  m.set(k, 1);
  let calls = 0;
  return [m.getOrInsertComputed(k, () => (calls++, 2)), calls].join();
});
t("weak bad key", () => new WeakMap().getOrInsert(1, 1));
t("weak computed bad key", () => new WeakMap().getOrInsertComputed(1, () => 1));
t("weak computed not callable first", () => new WeakMap().getOrInsertComputed(1, 2));
t("weak computed bad", () => new WeakMap().getOrInsertComputed({}, 2));
t("weak bad receiver", () => WeakMap.prototype.getOrInsert.call({}, {}, 1));
t("weak computed bad receiver", () => WeakMap.prototype.getOrInsertComputed.call(new Map(), {}, () => 1));
t("names", () => {
  const a = Map.prototype.getOrInsert;
  const b = Map.prototype.getOrInsertComputed;
  const c = WeakMap.prototype.getOrInsert;
  const d = WeakMap.prototype.getOrInsertComputed;
  return [a.name, a.length, b.name, b.length, c.name, c.length, d.name, d.length].join();
});
t("not ctor", () => {
  try {
    new Map.prototype.getOrInsert();
    return "map";
  } catch (e) {
    try {
      new WeakMap.prototype.getOrInsertComputed();
      return e.name + ",weak";
    } catch (e2) {
      return e.name + "," + e2.name;
    }
  }
});
t("map keys", () => Object.getOwnPropertyNames(Map.prototype).join());
t("weak keys", () => Object.getOwnPropertyNames(WeakMap.prototype).join());
t("map own", () => Reflect.ownKeys(Map.prototype).map(String).join());
t("weak own", () => Reflect.ownKeys(WeakMap.prototype).map(String).join());
log.join("\n");
