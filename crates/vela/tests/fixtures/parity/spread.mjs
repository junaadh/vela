// Spread of arrays, holes, patched iterators, and Math.max/min. The expected value is
// Node's output of this file.
const log = [];
const t = (label, f) => {
  try {
    log.push(label + " " + f());
  } catch (e) {
    log.push(label + " ! " + e.name + " " + e.message);
  }
};
const show = (v) => (typeof v === "number" && v !== v ? "NaN" : Object.is(v, -0) ? "-0" : String(v));
const list = (xs) => xs.map(show).join();

t("plain literal", () => list([0, ...[1, 2], 3]));
t("plain call", () => {
  const f = (...xs) => list(xs);
  return f(0, ...[1, 2], 3);
});
t("plain new", () => {
  function C(...xs) {
    this.xs = xs;
  }
  return list(new C(0, ...[1, 2], 3).xs);
});

t("getter literal", () => {
  const a = [1, 2];
  Object.defineProperty(a, "1", {
    get() {
      log.push("get 1");
      return 9;
    },
    enumerable: true,
    configurable: true,
  });
  return list([...a]);
});
t("getter call", () => {
  const a = [1, 2];
  Object.defineProperty(a, "0", {
    get() {
      log.push("get 0");
      return 8;
    },
    enumerable: true,
    configurable: true,
  });
  const f = (...xs) => list(xs);
  return f(...a);
});

t("hole proto literal", () => {
  const proto = Object.create(Array.prototype);
  proto[1] = "p";
  const a = [0, , 2];
  Object.setPrototypeOf(a, proto);
  return list([...a]);
});
t("hole proto call", () => {
  const proto = Object.create(Array.prototype);
  proto[1] = "p";
  const a = [0, , 2];
  Object.setPrototypeOf(a, proto);
  const f = (...xs) => list(xs);
  return f(...a);
});
t("hole proto new", () => {
  const proto = Object.create(Array.prototype);
  proto[1] = "p";
  const a = [0, , 2];
  Object.setPrototypeOf(a, proto);
  function C(...xs) {
    this.xs = xs;
  }
  return list(new C(...a).xs);
});
t("Array.prototype hole", () => {
  Array.prototype[1] = "q";
  try {
    const a = [0, , 2];
    const f = (...xs) => list(xs);
    return list([...a]) + " " + f(...a);
  } finally {
    delete Array.prototype[1];
  }
});

t("patched iterator literal", () => {
  const saved = Array.prototype[Symbol.iterator];
  Array.prototype[Symbol.iterator] = function* () {
    yield "x";
    yield "y";
  };
  try {
    return list([...[1, 2]]);
  } finally {
    Array.prototype[Symbol.iterator] = saved;
  }
});
t("patched iterator variable", () => {
  const a = [1, 2];
  const saved = Array.prototype[Symbol.iterator];
  Array.prototype[Symbol.iterator] = function* () {
    yield "x";
    yield "y";
  };
  try {
    const f = (...xs) => list(xs);
    return list([...a]) + " " + f(...a);
  } finally {
    Array.prototype[Symbol.iterator] = saved;
  }
});

t("spread then mutate", () => {
  const a = [1, 2];
  const b = [...a];
  a[0] = 9;
  a.push(3);
  return list(b) + " " + list(a);
});
t("spread onto self", () => {
  const a = [1, 2];
  a.push(...a);
  return list(a);
});

t("set", () => list([...new Set([1, 2, 1])]));
t("string literal", () => list([..."ab"]));
t("string call", () => {
  const f = (...xs) => list(xs);
  return f(..."ab");
});
t("generator", () => {
  function* g() {
    yield 1;
    yield 2;
  }
  return list([...g()]);
});

t("max empty", () => show(Math.max()));
t("min empty", () => show(Math.min()));
t("max two", () => show(Math.max(1, 2)));
t("min two", () => show(Math.min(1, 2)));
t("max nan", () => show(Math.max(1, NaN, 2)));
t("min nan", () => show(Math.min(1, NaN, 2)));
t("max zeros", () => show(Math.max(-0, 0)) + " " + Object.is(Math.max(-0, 0), 0));
t("min zeros", () => show(Math.min(0, -0)) + " " + Object.is(Math.min(0, -0), -0));
t("max strings", () => show(Math.max("2", "10")));
t("min strings", () => show(Math.min("2", "10")));
t("max spread", () => show(Math.max(...[3, 1, 2])));
t("min spread", () => show(Math.min(...[3, 1, 2])));

log.join("\n");
