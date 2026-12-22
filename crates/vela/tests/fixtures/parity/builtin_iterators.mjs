// Built-in Map, Set and Array iterators: creation, receivers, and stores that stay
// pinned while an iterator runs. The expected value is Node's output of this file.
const log = [];
const t = (label, f) => {
  try {
    log.push(label + " " + f());
  } catch (e) {
    log.push(label + " ! " + e.name);
  }
};
const list = (xs) => xs.map((x) => (Array.isArray(x) ? x.join(":") : String(x))).join();
const own = (it) => Object.getOwnPropertyNames(it).join() + "/" + Object.getOwnPropertySymbols(it).length;
const tag = (it) => Object.prototype.toString.call(it);
const sameProto = (a, b) => Object.getPrototypeOf(a) === Object.getPrototypeOf(b);

t("map values", () => list([...new Map([["a", 1], ["b", 2]]).values()]));
t("map keys", () => list([...new Map([["a", 1], ["b", 2]]).keys()]));
t("map entries", () => list([...new Map([["a", 1], ["b", 2]]).entries()]));
t("set values", () => list([...new Set(["p", "q"]).values()]));
t("set keys", () => list([...new Set(["p", "q"]).keys()]));
t("set entries", () => list([...new Set(["p"]).entries()]));
t("set keys same", () => String(Set.prototype.keys === Set.prototype.values));
t("set iterator same", () => String(Set.prototype[Symbol.iterator] === Set.prototype.values));
t("array values", () => list([...["x", "y"].values()]));
t("array keys", () => list([...["x", "y"].keys()]));
t("array entries", () => list([...["x", "y"].entries()]));
t("array iterator same", () => String(Array.prototype[Symbol.iterator] === Array.prototype.values));
t("map iterator proto", () => {
  const it = new Map().values();
  return sameProto(it, new Map().keys()) + " " + tag(it) + " " + own(it) + " " + String(it[Symbol.iterator]() === it);
});
t("set iterator proto", () => {
  const it = new Set().values();
  return sameProto(it, new Set().entries()) + " " + tag(it) + " " + own(it);
});
t("array iterator proto", () => {
  const it = [].values();
  return sameProto(it, [].keys()) + " " + tag(it) + " " + own(it) + " " + String(typeof it.next === "function");
});
t("map next", () => {
  const it = new Map([[1, 2]]).entries();
  const a = it.next();
  const b = it.next();
  return a.value.join(":") + " " + a.done + " " + b.done;
});
t("array next", () => {
  const it = [9].values();
  const a = it.next();
  const b = it.next();
  return a.value + " " + a.done + " " + b.done;
});

t("map wrong", () => Map.prototype.values.call({}));
t("set wrong", () => Set.prototype.values.call([]));
t("map null", () => Map.prototype.keys.call(null));
t("set primitive", () => Set.prototype.entries.call(1));
t("array null", () => Array.prototype.values.call(null));
t("array undefined", () => Array.prototype.keys.call(undefined));

class MyMap extends Map {}
class MySet extends Set {}
class MyArray extends Array {}
t("map subclass", () => list([...new MyMap([["k", 3]]).values()]) + " " + tag(new MyMap().entries()));
t("set subclass", () => list([...new MySet([4, 5]).keys()]) + " " + tag(new MySet().values()));
t("array subclass", () => list([...MyArray.from([6, 7]).entries()]) + " " + tag(new MyArray().values()));

t("map proxy", () => Map.prototype.values.call(new Proxy(new Map([[1, 2]]), {})));
t("set proxy", () => Set.prototype.values.call(new Proxy(new Set([1]), {})));
t("array proxy", () => list([...Array.prototype.values.call(new Proxy(["a", "b"], {}))]));

t("typed values", () => list([...new Uint8Array([8, 9]).values()]));
t("typed as array", () => list([...Array.prototype.values.call(new Uint8Array([8, 9]))]));
t("typed keys", () => list([...Array.prototype.keys.call(new Int16Array([1, 2]))]));
t("string receiver", () => list([...Array.prototype.values.call("ab")]));
t("array like", () => list([...Array.prototype.entries.call({ 0: "z", length: 1 })]));
t("arguments", () => {
  function f() {
    return list([...Array.prototype.values.call(arguments)]);
  }
  return f(3, 4);
});

t("map clear live", () => {
  const m = new Map([["a", 1], ["b", 2], ["c", 3]]);
  const it = m.keys();
  const first = it.next().value;
  m.clear();
  m.set("d", 4);
  return first + " " + list([...it]);
});
t("set shrink live", () => {
  const s = new Set([1, 2, 3, 4]);
  const it = s.values();
  const first = it.next().value;
  s.delete(2);
  s.delete(3);
  s.add(5);
  return first + " " + list([...it]);
});
t("two iterators", () => {
  const m = new Map([["a", 1], ["b", 2]]);
  const a = m.values();
  const b = m.values();
  a.next();
  return a.next().value + " " + list([...b]);
});
t("squeeze after", () => {
  const s = new Set();
  for (let i = 0; i < 20; i++) s.add(i);
  const it = s.values();
  it.next();
  for (let i = 1; i < 18; i++) s.delete(i);
  const rest = list([...it]);
  s.add(20);
  return rest + " | " + list([...s.values()]);
});
t("array kept", () => {
  const a = [1, 2, 3];
  const it = a.values();
  a.shift();
  a.push(4);
  return list([...it]);
});

log.join("\n");
