// Array methods by the specification's steps: length before the callback, copy order, errors.
const log = [];
const t = (name, f) => {
  let shown;
  try {
    const value = f();
    shown = Object.is(value, -0) ? "-0" : typeof value === "string" || (typeof value === "object" && value !== null) ? JSON.stringify(value) : String(value);
  } catch (error) {
    shown = error.name + ": " + error.message;
  }
  log.push(name + " => " + shown);
};
const lengthOf = () => ({ get length() { log.push("len"); return { valueOf() { log.push("val"); return 2; } }; }, 0: 1, 1: 2 });
for (const m of ["every", "some", "filter", "map", "forEach", "reduce", "reduceRight", "find", "findIndex", "findLast", "findLastIndex", "flatMap"]) {
  t(m + " order", () => Array.prototype[m].call(lengthOf(), 5));
}
t("reduceRight 9-9", () => {
  let called = 0;
  const a = [0, 1, 2, 3];
  Object.defineProperty(a, "4", { get() { a.length = 2; }, configurable: true });
  a.reduceRight(() => { called++; }, 0);
  return called;
});
t("toReversed order", () => { const order = []; const a = { length: 3, get 0() { order.push(0); }, get 1() { order.push(1); }, get 2() { order.push(2); } }; Array.prototype.toReversed.call(a); return order; });
t("toReversed holes", () => [3, , 2].toReversed());
t("toSorted holes", () => [3, , 2].toSorted());
t("toSpliced skip", () => Array.prototype.toSpliced.call({ 0: "a", 1: "b", get 2() { throw new Error("got 2"); }, 3: "c", length: 4 }, 2, 1));
t("toSpliced none", () => [1, 2, 3].toSpliced());
t("toSpliced 2^53", () => Array.prototype.toSpliced.call({ length: 2 ** 53 - 1 }, 0, 0, 1));
t("toSpliced 2^32", () => Array.prototype.toSpliced.call({ length: 2 ** 32 - 1 }, 0, 0, 1));
t("with skip", () => { const a = [0, 1, 2, 3]; Object.defineProperty(a, "2", { get() { throw new Error("got 2"); } }); return a.with(2, 6); });
t("with boolean", () => Array.prototype.with.call(true, 0, 0));
t("with range", () => [1, 2].with(2, 0));
t("map too long", () => Array.prototype.map.call({ length: 2 ** 32 }, (x) => x));
t("map bad too long", () => Array.prototype.map.call({ length: 2 ** 32 }, 1));
t("slice too long", () => Array.prototype.slice.call({ length: 2 ** 32 }));
t("splice too long", () => Array.prototype.splice.call({ length: 2 ** 32 + 1 }, 0, 2 ** 32));
t("splice -0", () => { let seen; const a = [1]; a.constructor = { [Symbol.species]: function (n) { seen = n; return []; } }; a.splice(-0, -0); return seen; });
t("flat order", () => { const seen = []; const a = new Proxy([1, 2], { get(o, k) { seen.push(String(k)); return o[k]; } }); Array.prototype.flat.call(a); return seen; });
t("flatMap order", () => { const seen = []; const a = new Proxy([1, 2], { get(o, k) { seen.push(String(k)); return o[k]; } }); Array.prototype.flatMap.call(a, (x) => x); return seen; });
t("indexOf empty", () => [].indexOf(1, { valueOf() { throw 1; } }));
t("includes empty", () => [].includes(1, { valueOf() { throw 1; } }));
t("lastIndexOf empty", () => [].lastIndexOf(1, { valueOf() { throw 1; } }));
t("fill boolean", () => Object.prototype.toString.call(Array.prototype.fill.call(true)));
t("sort primitive", () => Object.prototype.toString.call(Array.prototype.sort.call(false)));
t("toLocaleString prop", () => { const d = Object.getOwnPropertyDescriptor(Array.prototype, "toLocaleString"); return [typeof d.value, d.writable, d.enumerable, d.configurable, d.value.length, d.value.name]; });
t("toLocaleString holes", () => [1, null, undefined, , "a"].toLocaleString());
t("toLocaleString args", () => [{ toLocaleString(...a) { return JSON.stringify(a); } }].toLocaleString("de-DE", { style: "decimal" }));
t("toLocaleString cycle", () => { const a = [1]; a.push(a, [a, 2]); return a.toLocaleString(); });
t("toLocaleString shrink", () => { const a = [1, 2, 3, 4]; a[0] = { toLocaleString() { a.length = 2; return 0; } }; return a.toLocaleString(); });
t("typed toLocaleString", () => typeof Uint8Array.prototype.toLocaleString);
// fromAsync closes its iterator when the mapper fails. (Node 26 never settles when
// that `return()` itself fails, so that is not compared.)
const source = (isAsync, calls) => {
  let i = 0;
  const step = () => ({ done: i >= 2, value: i++ });
  const iterator = {
    next() { calls.push("next"); return isAsync ? Promise.resolve(step()) : step(); },
    return() { calls.push("return"); return isAsync ? Promise.resolve({ done: true }) : { done: true }; },
  };
  return { [isAsync ? Symbol.asyncIterator : Symbol.iterator]: () => iterator };
};
for (const isAsync of [true, false]) {
  for (const [name, mapper] of [["throws", () => { throw new RangeError("thrown"); }], ["rejects", async () => { throw new RangeError("rejected"); }]]) {
    const calls = [];
    try { await Array.fromAsync(source(isAsync, calls), mapper); }
    catch (error) { log.push((isAsync ? "async " : "sync ") + name + " => " + error.message + " " + calls.join()); }
  }
}
{
  const calls = [];
  const C = function (...args) { calls.push("construct " + args.length); };
  const filled = await Array.fromAsync.call(C, [1, 2]);
  const like = await Array.fromAsync.call(C, { length: 2, 0: 1, 1: 2 });
  log.push("this constructor => " + calls.join() + " " + (filled instanceof C) + " " + filled.length + " " + like.length);
}
log.join("\n");
