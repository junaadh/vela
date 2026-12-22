// `for...of` over a `Set`: walking an unmodified set, and falling back when iteration
// is patched. The expected value is Node's output of this file.
const log = [];
const t = (label, f) => {
  try {
    log.push(label + " " + f());
  } catch (e) {
    log.push(label + " ! " + e.name);
  }
};
const walk = (set) => {
  const out = [];
  for (const v of set) out.push(v);
  return out.join();
};

t("plain", () => walk(new Set([3, 1, 2, 1])));
t("empty", () => walk(new Set()) + "|");
t("order", () => {
  const s = new Set();
  s.add("b");
  s.add("a");
  s.add("b");
  return walk(s);
});
t("delete later", () => {
  const s = new Set(["a", "b", "c"]);
  const out = [];
  for (const v of s) {
    out.push(v);
    if (v === "a") s.delete("b");
  }
  return out.join();
});
t("delete current", () => {
  const s = new Set(["a", "b", "c"]);
  const out = [];
  for (const v of s) {
    out.push(v);
    s.delete(v);
  }
  return out.join() + "|" + s.size;
});
t("add later", () => {
  const s = new Set(["a", "b"]);
  const out = [];
  for (const v of s) {
    out.push(v);
    if (v === "a") s.add("c");
  }
  return out.join();
});
t("readd deleted", () => {
  const s = new Set(["a", "b"]);
  const out = [];
  for (const v of s) {
    out.push(v);
    if (v === "a") {
      s.delete("b");
      s.add("b");
    }
  }
  return out.join();
});
t("break", () => {
  const s = new Set([1, 2, 3]);
  const out = [];
  for (const v of s) {
    out.push(v);
    if (v === 2) break;
  }
  return out.join();
});
t("continue", () => {
  const s = new Set([1, 2, 3]);
  const out = [];
  for (const v of s) {
    if (v === 2) continue;
    out.push(v);
  }
  return out.join();
});
t("throw", () => {
  const s = new Set([1, 2, 3]);
  try {
    for (const v of s) {
      if (v === 2) throw new Error("stop");
    }
  } catch (e) {
    return e.message + "|" + walk(s);
  }
});
t("nested", () => {
  const a = new Set([1, 2]);
  const b = new Set(["x", "y"]);
  const out = [];
  for (const v of a) for (const w of b) out.push(v + w);
  return out.join();
});
t("keys same", () => {
  const s = new Set(["p", "q"]);
  const keys = [];
  for (const v of s.keys()) keys.push(v);
  return keys.join() + "|" + walk(s);
});
t("subclass", () => {
  class S extends Set {}
  return walk(new S([4, 5]));
});
t("same value", () => walk(new Set([0, -0, NaN, NaN])));
t("objects", () => {
  const a = { n: 1 };
  const b = { n: 1 };
  return walk(new Set([a, b, a])).length;
});
t("after walk", () => {
  const s = new Set([1, 2, 3]);
  walk(s);
  s.delete(2);
  s.add(4);
  return walk(s);
});
t("patched iterator", () => {
  const s = new Set([1, 2]);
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
    return walk(s);
  } finally {
    Set.prototype[Symbol.iterator] = orig;
  }
});
t("patched next", () => {
  const s = new Set([1, 2]);
  const proto = Object.getPrototypeOf(s.values());
  const orig = proto.next;
  let n = 0;
  proto.next = function () {
    n += 1;
    return n === 1 ? { value: "n", done: false } : { value: undefined, done: true };
  };
  try {
    return walk(s);
  } finally {
    proto.next = orig;
  }
});
t("return added on break", () => {
  const s = new Set([1, 2, 3]);
  const proto = Object.getPrototypeOf(s.values());
  const seen = [];
  try {
    for (const v of s) {
      proto.return = function () {
        seen.push("return:" + v);
        return { done: true };
      };
      seen.push(v);
      break;
    }
    return seen.join();
  } finally {
    delete proto.return;
  }
});
t("return added on throw", () => {
  const s = new Set([1, 2, 3]);
  const proto = Object.getPrototypeOf(s.values());
  const seen = [];
  try {
    for (const v of s) {
      proto.return = function () {
        seen.push("return:" + v);
        throw new Error("close");
      };
      seen.push(v);
      throw new Error("body");
    }
  } catch (e) {
    seen.push(e.message);
  } finally {
    delete proto.return;
  }
  return seen.join();
});
t("return added on return", () => {
  const s = new Set([1, 2, 3]);
  const proto = Object.getPrototypeOf(s.values());
  const seen = [];
  const run = () => {
    for (const v of s) {
      proto.return = function () {
        seen.push("return:" + v);
        return { done: true };
      };
      seen.push(v);
      return "fn";
    }
    return "none";
  };
  try {
    return run() + "|" + seen.join();
  } finally {
    delete proto.return;
  }
});
t("return saves iterator", () => {
  const s = new Set([1, 2, 3]);
  const proto = Object.getPrototypeOf(s.values());
  let saved;
  const seen = [];
  try {
    for (const v of s) {
      proto.return = function () {
        saved = this;
        seen.push("return:" + v);
        return { done: true };
      };
      seen.push(v);
      break;
    }
    seen.push(saved.next().value);
    seen.push(saved.next().value);
    seen.push(saved.next().done);
    return seen.join();
  } finally {
    delete proto.return;
  }
});
t("added return", () => {
  const s = new Set([1, 2, 3]);
  const proto = Object.getPrototypeOf(s.values());
  const seen = [];
  proto.return = function () {
    seen.push("return");
    return { done: true };
  };
  try {
    for (const v of s) {
      seen.push(v);
      break;
    }
    return seen.join();
  } finally {
    delete proto.return;
  }
});
t("own iterator", () => {
  const s = new Set([1, 2]);
  s[Symbol.iterator] = function () {
    return {
      next() {
        return { value: "own", done: true };
      },
    };
  };
  const first = [];
  for (const v of s) first.push(v);
  return first.join() + "|";
});
t("patched values", () => {
  const s = new Set([1]);
  const origIterator = Set.prototype[Symbol.iterator];
  const origValues = Set.prototype.values;
  Set.prototype.values = function () {
    return origValues.call(this);
  };
  Set.prototype[Symbol.iterator] = Set.prototype.values;
  try {
    return walk(s);
  } finally {
    Set.prototype.values = origValues;
    Set.prototype[Symbol.iterator] = origIterator;
  }
});
t("not a set", () => walk({ 0: 1, length: 1 }));
t("map", () => {
  const m = new Map([["a", 1]]);
  const out = [];
  for (const e of m) out.push(e.join(":"));
  return out.join();
});
t("array still", () => {
  const out = [];
  for (const v of [7, 8]) out.push(v);
  return out.join();
});
log.join("\n");
