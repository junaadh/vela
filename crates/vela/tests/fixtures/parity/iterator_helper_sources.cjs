// Helpers over arrays, other helpers and hand-written iterators: order, closing and re-entry.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.map(String).join(' ')) };
const lines = []; const print = (...a) => lines.push(a.map(String).join(' '));
// Iterator helpers: observable behaviour that the faster stepping must keep.
const log = (...a) => print(...a);
const t = (label, fn) => {
  try {
    log(label, JSON.stringify(fn()));
  } catch (e) {
    log(label, "threw", e.constructor.name, e.message);
  }
};
const range = (n) => Array.from({ length: n }, (_, i) => i);

// Array iterator underneath: values, keys, entries, holes, growth, shrink, exhaustion.
t("map", () => range(5).values().map((x) => x * 2).toArray());
t("keys", () => ["a", "b"].keys().map((x) => x).toArray());
t("entries", () => ["a", "b"].entries().filter(() => true).toArray());
t("holes", () => [...[1, , 3].values().map((x) => String(x))]);
t("grow", () => { const a = [1, 2]; return a.values().map((x) => { if (a.length < 5) a.push(x + 10); return x; }).toArray(); });
t("shrink", () => { const a = [1, 2, 3, 4]; return a.values().map((x) => { a.length = 2; return x; }).toArray(); });
t("exhausted stays", () => { const a = [1]; const it = a.values(); const h = it.map((x) => x); h.toArray(); a.push(2); return [it.next(), h.next()]; });
t("element getter order", () => {
  const seen = [];
  const a = [0, 0, 0, 0];
  for (let i = 0; i < 4; i++) Object.defineProperty(a, i, { get() { seen.push("get" + i); return i; } });
  const out = a.values().drop(2).take(1).toArray();
  return [seen, out];
});

// next read once, even when replaced during the walk.
t("next patched after creation", () => {
  const proto = Object.getPrototypeOf([].values());
  const original = proto.next;
  const h = [1, 2, 3].values().map((x) => x);
  const first = h.next();
  proto.next = () => ({ done: true });
  const rest = h.toArray();
  const fresh = [1, 2].values().map((x) => x).toArray();
  proto.next = original;
  return [first, rest, fresh];
});
t("next patched before", () => {
  const proto = Object.getPrototypeOf([].values());
  const original = proto.next;
  let calls = 0;
  proto.next = function () { calls++; return original.call(this); };
  const out = [1, 2].values().map((x) => x).toArray();
  proto.next = original;
  return [out, calls];
});
t("helper next patched", () => {
  const proto = Object.getPrototypeOf([].values().map((x) => x));
  const original = proto.next;
  let calls = 0;
  proto.next = function () { calls++; return original.call(this); };
  const a = [...[1, 2].values().map((x) => x)];
  const b = [1, 2].values().map((x) => x).filter(() => true).toArray();
  proto.next = original;
  return [a, b, calls];
});

// Generic iterators: done before value, value not read when done or when dropped.
const logged = (n, seen, tag = "") => ({
  __proto__: Iterator.prototype,
  i: 0,
  get next() {
    seen.push(tag + "read next");
    return function () {
      const i = this.i++;
      seen.push(tag + "call " + i);
      return { get done() { seen.push(tag + "done " + i); return i >= n; }, get value() { seen.push(tag + "value " + i); return i; } };
    };
  },
  return() { seen.push(tag + "return"); return {}; },
});
for (const [label, run] of [
  ["drop take", (i) => i.drop(2).take(1).toArray()],
  ["map filter", (i) => i.map((x) => x).filter((x) => x % 2).toArray()],
  ["some", (i) => i.some((x) => x === 1)],
  ["every", (i) => i.every((x) => x < 1)],
  ["find", (i) => i.find((x) => x === 1)],
  ["reduce", (i) => i.reduce((a, b) => a + b)],
  ["forEach", (i) => i.forEach(() => {})],
  ["spread", (i) => [...i.map((x) => x)]],
  ["concat", (i) => Iterator.concat(i).toArray()],
  ["flatMap inner", (i) => [0].values().flatMap(() => i).toArray()],
  ["from", (i) => Iterator.from(i).map((x) => x).toArray()],
]) {
  t("order " + label, () => { const seen = []; const out = run(logged(3, seen)); return [out, seen]; });
}

// Errors from next, done, value: when the underlying iterator is closed.
const failing = (where, seen) => ({
  __proto__: Iterator.prototype,
  next() {
    if (where === "next") throw new Error("next");
    if (where === "nonobject") return 1;
    return { get done() { if (where === "done") throw new Error("done"); return false; }, get value() { if (where === "value") throw new Error("value"); return 1; } };
  },
  return() { seen.push("return"); return {}; },
});
const outer = (seen) => ({
  __proto__: Iterator.prototype,
  next() { return { done: false, value: 0 }; },
  return() { seen.push("outer return"); return {}; },
});
for (const where of ["next", "nonobject", "done", "value"]) {
  const seen = [];
  t(where + " in map", () => failing(where, seen).map((x) => x).next());
  t(where + " in spread", () => [...failing(where, seen).map((x) => x)]);
  t(where + " in toArray", () => failing(where, seen).toArray());
  t(where + " in flatMap inner", () => outer(seen).flatMap(() => failing(where, seen)).next());
  t(where + " in nested flatMap", () => outer(seen).flatMap(() => failing(where, seen)).map((x) => x).toArray());
  log(where, "closes", seen.join(","));
}

// A throw inside a helper finishes it.
t("done after throw", () => {
  let n = 0;
  const h = [1, 2, 3].values().map(() => { if (n++ === 0) throw new Error("cb"); return n; });
  const out = [];
  try { h.next(); } catch (e) { out.push(e.message); }
  out.push(h.next(), h.return());
  return out;
});
for (const [label, make] of [
  ["map", (f) => [1].values().map(f)],
  ["filter", (f) => [1].values().filter(f)],
  ["flatMap", (f) => [1].values().flatMap(f)],
  ["nested", (f) => [1].values().map(f).filter(() => true)],
]) {
  for (const [how, drive] of [
    ["next", (h) => h.next()],
    ["spread", (h) => [...h]],
    ["toArray", (h) => h.toArray()],
    ["for", (h) => { for (const x of h) return x; }],
  ]) {
    t("reentry next " + label + " " + how, () => { let h; h = make(() => { h.next(); return []; }); return drive(h); });
    t("reentry after " + label + " " + how, () => { let h; h = make(() => { h.next(); return []; }); try { drive(h); } catch {} return h.next(); });
  }
  t("reentry return " + label, () => { let h; h = make(() => { h.return(); return []; }); return h.toArray(); });
  t("reentry drain " + label, () => { let h; h = make(() => { h.toArray(); return []; }); return h.next(); });
  t("reentry caught " + label, () => { let h; let message; h = make(() => { try { h.next(); } catch (e) { message = e.message; } return [7]; }); return [h.toArray(), message]; });
}

// take, drop, return.
t("take closes", () => { const seen = []; const i = logged(5, seen); return [i.take(2).toArray(), seen.includes("return")]; });
t("take zero", () => { const seen = []; return [logged(5, seen).take(0).toArray(), seen]; });
t("take return throws", () => ({ __proto__: Iterator.prototype, next: () => ({ done: false, value: 1 }), return: () => 1 }).take(1).toArray());
t("drop past end", () => [1, 2].values().drop(5).toArray());
t("drop helper", () => { const seen = []; return [[1, 2, 3, 4].values().map((x) => { seen.push(x); return x; }).drop(2).toArray(), seen]; });
t("return then next", () => { const h = [1, 2].values().map((x) => x); h.next(); return [h.return(), h.next(), h.toArray(), [...h]]; });
t("half consumed spread", () => { const h = [1, 2, 3].values().map((x) => x); h.next(); return [[...h], [...h]]; });
t("flatMap break", () => { const seen = []; const h = [1, 2].values().flatMap(() => logged(3, seen)); for (const x of h) break; return seen; });
t("concat", () => [...Iterator.concat([1, 2], [3].values(), new Set([4]), [5].values().map((x) => x))]);
t("reduce index", () => [5, 6, 7].values().reduce((a, x, i) => a + ":" + i + "=" + x, "s"));
t("reduce no initial", () => [5, 6, 7].values().reduce((a, x, i) => a + ":" + i + "=" + x));
t("reduce empty", () => [].values().reduce((a) => a));
t("collections", () => [new Set([1, 2]).values().map((x) => x).toArray(), [...new Map([[1, 2]]).entries().map((x) => x)], "ab"[Symbol.iterator]().map((x) => x).toArray()]);
t("generator", () => { function* g() { try { yield 1; yield 2; } finally { log("finally"); } } return [g().map((x) => x).toArray(), g().take(1).toArray(), [...g().drop(1)]]; });
t("aggregate", () => new AggregateError([1, 2].values().map((x) => x)).errors);

module.exports = lines.join('\n');
}
module.exports = lines.join('\n').trimEnd();
