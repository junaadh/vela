// What Node's own library code relies on, and the prelude's internals staying hidden.
const out = [];
const t = (label, f) => {
  try {
    out.push(label + "=" + f());
  } catch (e) {
    out.push(label + " " + e.constructor.name + ": " + e.message);
  }
};
const o = { valueOf() { return 3; } };
t("slice", () => String.prototype.slice.call("hello", 1, 3) + String.prototype.slice.call(12345, 1, o) + String.prototype.slice.length);
t("slice null", () => String.prototype.slice.call(null));
t("fast paths", () => ["12345".slice(1, o), "12345".indexOf("3", { valueOf() { return 3; } }), [1, 2, 3, 4].slice(o).join(), [1, 2, 3].includes(1, { valueOf() { return 1; } })].join("|"));
t("captureStackTrace", () => {
  const target = { name: "X", message: "m" };
  Error.captureStackTrace(target);
  return target.stack.split("\n")[0] + " " + Object.getOwnPropertyDescriptor(target, "stack").enumerable;
});
t("captureStackTrace bad", () => Error.captureStackTrace(1));
t("stackTraceLimit", () => JSON.stringify(Object.getOwnPropertyDescriptor(Error, "stackTraceLimit")));
t("descriptors", () => {
  const s = Symbol("s");
  const d = Object.getOwnPropertyDescriptors({ a: 1, get b() { return 2; }, [s]: 3 });
  return Reflect.ownKeys(d).map(String).join() + " " + typeof d.b.get + " " + Object.keys(Object.getOwnPropertyDescriptors("ab")).join();
});
t("hidden", () => [typeof jobQueues, typeof stackFrames, typeof globalObject, typeof installGlobals].join());
out.join(" ; ");
