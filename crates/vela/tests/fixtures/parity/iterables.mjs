// Spreading and array patterns over Sets, Maps, their iterators and strings, and
// falling back when iteration is patched. The expected value is Node's output of this file.
const log = [];
const t = (label, f) => {
  try {
    log.push(label + " " + f());
  } catch (e) {
    log.push(label + " ! " + e.name);
  }
};
const list = (xs) => xs.map((x) => (Array.isArray(x) ? x.join(":") : String(x))).join();
const call = (...xs) => list(xs);

t("set spread", () => list([...new Set([3, 1, 2, 1])]));
t("set call", () => call(...new Set(["a", "b"])));
t("set empty", () => list([...new Set()]) + "|");
t("map spread", () => list([...new Map([["a", 1], ["b", 2]])]));
t("map keys", () => list([...new Map([["a", 1], ["b", 2]]).keys()]));
t("map values", () => list([...new Map([["a", 1], ["b", 2]]).values()]));
t("map entries", () => list([...new Map([["a", 1]]).entries()]));
t("set values", () => list([...new Set(["p", "q"]).values()]));
t("set keys", () => list([...new Set(["p", "q"]).keys()]));
t("set entries", () => list([...new Set(["p"]).entries()]));
t("string", () => list([..."ab"]));
t("string pair", () => list([..."\uD83D\uDE00x"]));
t("string lone high", () => [..."\uD800"].map((c) => c.charCodeAt(0)).join());
t("string lone low", () => [..."\uDC00"].map((c) => c.charCodeAt(0)).join());
t("pattern set", () => {
  const [a, b] = new Set([7, 8, 9]);
  return a + "," + b;
});
t("pattern empty", () => {
  const [] = new Set([1, 2]);
  return "ok";
});
t("pattern string", () => {
  const [a, b] = "xy";
  return a + b;
});
t("pattern rest", () => {
  const [a, ...rest] = new Set([1, 2, 3]);
  return a + "|" + list(rest);
});
t("fresh pairs", () => {
  const m = new Map([["a", 1]]);
  const items = [...m];
  items[0][1] = 9;
  return m.get("a") + "|" + items[0][1];
});
t("partly set", () => {
  const it = new Set([1, 2, 3]).values();
  it.next();
  return list([...it]) + "|" + it.next().done;
});
t("partly map", () => {
  const it = new Map([["a", 1], ["b", 2], ["c", 3]]).entries();
  it.next();
  return list([...it]);
});
t("deleted", () => {
  const s = new Set(["a", "b", "c"]);
  const it = s.values();
  it.next();
  s.delete("b");
  return list([...it]);
});
t("pattern iterator", () => {
  const it = new Set([1, 2, 3]).values();
  const [a, b] = it;
  return a + "," + b + "|" + it.next().value;
});
t("pattern iterator empty", () => {
  const it = new Set([1, 2]).values();
  const [] = it;
  return String(it.next().value);
});
t("finished", () => {
  const it = new Set([1]).values();
  [...it];
  return list([...it]) + "|";
});
t("array still", () => list([...[4, 5]]));
t("generator", () => {
  function* g() {
    yield 1;
    yield 2;
  }
  return list([...g()]);
});
t("not iterable", () => [...{}]);
t("subclass set", () => {
  class S extends Set {}
  return list([...new S([4, 5])]);
});
t("subclass map", () => {
  class M extends Map {}
  return list([...new M([["k", 1]])]);
});
t("proxy set", () => list([...new Proxy(new Set([1, 2]), {})]));
t("own iterator set", () => {
  const s = new Set([1, 2]);
  s[Symbol.iterator] = function () {
    return {
      next() {
        return { value: "own", done: true };
      },
    };
  };
  return list([...s]) + "|";
});
t("patched set iterator", () => {
  const orig = Set.prototype[Symbol.iterator];
  Set.prototype[Symbol.iterator] = function () {
    return {
      i: 0,
      next() {
        this.i += 1;
        return this.i === 1 ? { value: "patched", done: false } : { value: undefined, done: true };
      },
    };
  };
  try {
    return list([...new Set([1, 2])]);
  } finally {
    Set.prototype[Symbol.iterator] = orig;
  }
});
t("patched map iterator", () => {
  const orig = Map.prototype[Symbol.iterator];
  Map.prototype[Symbol.iterator] = function () {
    let done = false;
    return {
      next() {
        const step = { value: ["p", 0], done };
        done = true;
        return step;
      },
    };
  };
  try {
    return list([...new Map([["a", 1]])]);
  } finally {
    Map.prototype[Symbol.iterator] = orig;
  }
});
t("patched set next", () => {
  const proto = Object.getPrototypeOf(new Set().values());
  const orig = proto.next;
  proto.next = function () {
    return { value: "n", done: true };
  };
  try {
    return list([...new Set([1, 2])]) + "|" + list([...new Set([1]).values()]);
  } finally {
    proto.next = orig;
  }
});
t("patched map next", () => {
  const proto = Object.getPrototypeOf(new Map().entries());
  const orig = proto.next;
  proto.next = function () {
    return { value: "n", done: true };
  };
  try {
    return list([...new Map([["a", 1]])]) + "|" + list([...new Map([["a", 1]]).keys()]);
  } finally {
    proto.next = orig;
  }
});
t("set return pattern", () => {
  const proto = Object.getPrototypeOf(new Set().values());
  const seen = [];
  proto.return = function () {
    seen.push("return");
    return { done: true };
  };
  try {
    const [a] = new Set([1, 2, 3]);
    return a + "|" + seen.join();
  } finally {
    delete proto.return;
  }
});
t("map return pattern", () => {
  const proto = Object.getPrototypeOf(new Map().entries());
  const seen = [];
  proto.return = function () {
    seen.push("return");
    return { done: true };
  };
  try {
    const [a] = new Map([["a", 1], ["b", 2]]);
    return list([a]) + "|" + seen.join();
  } finally {
    delete proto.return;
  }
});
t("iterator return pattern", () => {
  const proto = Object.getPrototypeOf(new Set().values());
  const seen = [];
  proto.return = function () {
    seen.push("return");
    return { done: true };
  };
  try {
    const it = new Set([1, 2, 3]).values();
    const [a] = it;
    return a + "|" + seen.join() + "|" + it.next().value;
  } finally {
    delete proto.return;
  }
});
t("iterator return on chain", () => {
  const proto = Object.getPrototypeOf(Object.getPrototypeOf(new Set().values()));
  const had = Object.prototype.hasOwnProperty.call(proto, "return");
  const orig = proto.return;
  proto.return = function () {
    return { done: true };
  };
  try {
    const [a] = new Set([8, 9]);
    return String(a);
  } finally {
    if (had) proto.return = orig;
    else delete proto.return;
  }
});
t("own next iterator", () => {
  const it = new Set([1, 2]).values();
  it.next = function () {
    return { value: "own", done: true };
  };
  return list([...it]) + "|";
});
t("own prop iterator", () => {
  const it = new Set([1, 2]).values();
  it.extra = 1;
  return list([...it]);
});
t("patched iterator symbol", () => {
  const proto = Object.getPrototypeOf(new Set().values());
  const had = Object.prototype.hasOwnProperty.call(proto, Symbol.iterator);
  const orig = proto[Symbol.iterator];
  proto[Symbol.iterator] = function () {
    return {
      next() {
        return { value: "sym", done: true };
      },
    };
  };
  try {
    return list([...new Set([1]).values()]) + "|";
  } finally {
    if (had) proto[Symbol.iterator] = orig;
    else delete proto[Symbol.iterator];
  }
});
t("patched iterator base", () => {
  const proto = Object.getPrototypeOf(Object.getPrototypeOf(new Set().values()));
  const orig = proto[Symbol.iterator];
  proto[Symbol.iterator] = function () {
    return {
      next() {
        return { value: "base", done: true };
      },
    };
  };
  try {
    return list([...new Set([1]).values()]) + "|";
  } finally {
    proto[Symbol.iterator] = orig;
  }
});
t("proxy iterator", () => {
  const it = new Set([1, 2]).values();
  return list([...new Proxy(it, {})]);
});
t("patched string iterator", () => {
  const orig = String.prototype[Symbol.iterator];
  String.prototype[Symbol.iterator] = function () {
    return {
      next() {
        return { value: "S", done: true };
      },
    };
  };
  try {
    return list([..."ab"]) + "|";
  } finally {
    String.prototype[Symbol.iterator] = orig;
  }
});
t("patched string next", () => {
  const proto = Object.getPrototypeOf(""[Symbol.iterator]());
  const orig = proto.next;
  proto.next = function () {
    return { value: "n", done: true };
  };
  try {
    return list([..."ab"]) + "|";
  } finally {
    proto.next = orig;
  }
});
t("string return pattern", () => {
  const proto = Object.getPrototypeOf(""[Symbol.iterator]());
  const seen = [];
  proto.return = function () {
    seen.push("return");
    return { done: true };
  };
  try {
    const [a] = "xy";
    return a + "|" + seen.join();
  } finally {
    delete proto.return;
  }
});
t("string object", () => list([...new String("ab")]));
t("holes deleted set", () => {
  const s = new Set([1, 2, 3]);
  s.delete(2);
  return list([...s]);
});
log.join("\n");
