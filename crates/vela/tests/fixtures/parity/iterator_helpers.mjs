// Iterator and its helpers: descriptors, closing, from, concat and dispose.
const log = [];
const show = (v) => {
  try {
    return JSON.stringify(v, (k, x) => (x === undefined ? "<u>" : x));
  } catch {
    return String(v);
  }
};
const run = (n, f) => {
  try {
    const r = f();
    log.push(n + " " + (r === undefined ? "" : show(r)));
  } catch (e) {
    log.push(n + " ! " + e.name + " " + e.message);
  }
};
const flags = (d) =>
  ("value" in d ? (d.writable ? "w" : "-") : (d.get ? "g" : "") + (d.set ? "s" : "")) + (d.enumerable ? "e" : "-") + (d.configurable ? "c" : "-");
const dump = (n, o) => {
  for (const k of Reflect.ownKeys(o)) {
    const d = Object.getOwnPropertyDescriptor(o, k);
    log.push(n + "." + String(k) + " " + flags(d) + " " + (typeof d.value === "function" ? d.value.name + "/" + d.value.length : d.get ? d.get.name + " " + d.set?.name : ""));
  }
};
const IP = Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]()));
dump("Iterator", Iterator);
dump("Iterator.prototype", Iterator.prototype);
dump("Helper", Object.getPrototypeOf([].values().map((x) => x)));
dump("Wrap", Object.getPrototypeOf(Iterator.from({ next() {} })));
run("same proto", () => Iterator.prototype === IP);
run("helper chain", () => {
  const h = [].values().map((x) => x);
  const P = Object.getPrototypeOf(h);
  return [Object.getPrototypeOf(P) === IP, P === Object.getPrototypeOf(Iterator.concat()), String(h), typeof globalThis.IteratorHelper];
});
run("new Iterator", () => new Iterator());
run("Iterator()", () => Iterator());
run("subclass", () => {
  class A extends Iterator {
    next() {
      return { done: true };
    }
  }
  const a = new A();
  return [a instanceof Iterator, a.toArray()];
});
run("instanceof", () => [[].values() instanceof Iterator, {} instanceof Iterator]);
for (const key of ["constructor", Symbol.toStringTag]) {
  const d = Object.getOwnPropertyDescriptor(Iterator.prototype, key);
  const k = String(key);
  run(k + " set prim", () => d.set.call(1, 2));
  run(k + " set home", () => d.set.call(Iterator.prototype, 2));
  run(k + " set plain", () => {
    const o = {};
    d.set.call(o, 3);
    return [o[key], flags(Object.getOwnPropertyDescriptor(o, key))];
  });
  run(k + " inherit assign", () => {
    const o = Object.create(Iterator.prototype);
    o[key] = "T";
    return [o[key], Object.keys(o).length];
  });
}
const it = (values, extra = {}) => {
  let i = 0;
  return Object.setPrototypeOf(
    {
      get next() {
        log.push("get next");
        return function () {
          const at = i++;
          return at < values.length ? { done: false, value: values[at] } : { done: true };
        };
      },
      return() {
        log.push("return");
        return {};
      },
      ...extra,
    },
    Iterator.prototype,
  );
};
run("map bad arg", () => it([1]).map({}));
run("map run", () => it([1, 2, 3]).map((x) => x > 1).toArray());
run("filter run", () => it([1, 2, 3]).filter((x) => x > 1).toArray());
run("take run", () => it([1, 2, 3]).take(2).toArray());
run("drop run", () => it([1, 2, 3]).drop(2).toArray());
run("reduce run", () => it([1, 2, 3]).reduce((a, b) => a + b));
run("reduce empty", () => it([]).reduce((a) => a));
run("some run", () => it([1, 2, 3]).some((x) => x > 1));
run("every run", () => it([1, 2, 3]).every((x) => x > 1));
run("find run", () => it([1, 2, 3]).find((x) => x > 1));
run("take 0", () => it([1]).take(0).next());
run("take nan", () => it([1]).take(NaN));
run("helper return before start", () => {
  const h = it([1, 2]).map((x) => x);
  return [h.return(), h.next()];
});
run("helper brand", () => Object.getPrototypeOf(it([1]).map((x) => x)).next.call({}));
run("running", () => {
  let h;
  h = it([1]).map((x) => {
    h.next();
  });
  return h.next();
});
run("flatMap strings", () => [1].values().flatMap(() => "ab").next());
run("flatMap string object", () => [1].values().flatMap(() => new String("ab")).toArray());
run("from prim", () => Iterator.from(1));
run("from string", () => Iterator.from("ab").toArray());
run("from array same", () => {
  const a = [1].values();
  return Iterator.from(a) === a;
});
run("wrap next", () => {
  const r = { odd: 1 };
  const w = Iterator.from({
    next(...a) {
      log.push("args" + a.length);
      return r;
    },
  });
  return w.next(5) === r;
});
run("concat", () => Iterator.concat([1, 2], new Set([3])).toArray());
run("concat string", () => Iterator.concat("ab"));
run("concat return before", () => {
  const h = Iterator.concat({
    [Symbol.iterator]() {
      log.push("open");
      return [1].values();
    },
  });
  return [h.return(), h.next()];
});
run("concat identity", () => Iterator.concat({ [Symbol.iterator]: () => ({ next: () => ({ done: false, value: 1, extra: 2 }) }) }).next());
run("dispose", () => {
  it([1])[Symbol.dispose]();
  Iterator.prototype[Symbol.dispose].call(1);
});
run("dispose bad return", () => Iterator.prototype[Symbol.dispose].call({ return: 1 }));
run("patched next", () => {
  const a = [1, 2].values();
  const P = Object.getPrototypeOf(a);
  const next = P.next;
  const h = a.map((x) => x);
  P.next = () => ({ done: true });
  try {
    return h.toArray();
  } finally {
    P.next = next;
  }
});
run("spread", () => [[...[1, 2].values()], [...new Set([1]).values()], [..."ab"], [...new Set([1, 2]).values().map((x) => x + 1)]]);
log.join("\n");
