// Loads the C addon in basic.c (built next to it as basic.node) and prints what it does.
const addon = require("./basic.node");
const show = (value) => {
  if (typeof value === "bigint") return value + "n";
  if (value instanceof Error) return value.constructor.name + "(" + value.message + (value.code ? ", " + value.code : "") + ")";
  // Node's buffers are Buffers, Vela's Uint8Arrays: both shown as bytes.
  if (value instanceof Uint8Array) return "u8[" + Array.from(value).join(",") + "]";
  if (value instanceof Uint16Array) return "u16[" + Array.from(value).join(",") + "]";
  if (Array.isArray(value)) return "[" + value.map(show).join(", ") + "]";
  if (value && typeof value === "object") return "{" + Object.entries(value).map(([k, v]) => k + ": " + show(v)).join(", ") + "}";
  if (typeof value === "string") return JSON.stringify(value);
  return String(value);
};
const out = [];
const log = (label, value) => out.push(label + ": " + show(value));

log("keys", Object.keys(addon).join(","));
log("answer", addon.answer);
log("add", addon.add(2, 3.5));
log("add.name/length", addon.add.name + "/" + addon.add.length);
try {
  addon.add("x", 1);
} catch (error) {
  log("add throws", error);
}
log("greet", addon.greet("wörld"));
log("kinds", addon.kinds(undefined, null, true, 1, "s", Symbol("q"), {}, () => 1, 10n, [1]));
log("map", addon.map([1, 2, 3], (x, i) => x * 10 + i));
try {
  addon.map([1, 2], (x) => {
    if (x === 2) throw new RangeError("two");
    return x;
  });
} catch (error) {
  log("map throws through", error);
}
log("attempt ok", addon.attempt(() => 5));
log("attempt caught", addon.attempt(() => {
  throw new Error("boom");
}));
log("attempt caught value", addon.attempt(() => {
  throw 17;
}));
log("make", addon.make());
log("numbers 3.9", addon.numbers(3.9));
log("numbers -1", addon.numbers(-1));
log("numbers 2**32+5", addon.numbers(2 ** 32 + 5));
log("numbers NaN", addon.numbers(NaN));
log("numbers 1e20", addon.numbers(1e20));
try {
  addon.numbers("1");
} catch (error) {
  log("numbers string", error);
}
log("bigints 5n", addon.bigints(5n));
log("bigints -1n", addon.bigints(-1n));
log("bigints 2n**64n+3n", addon.bigints(2n ** 64n + 3n));

const counter = new addon.Counter(5);
log("counter", [counter.increment(), counter.increment(), counter.count]);
counter.count = 40;
log("counter set", [counter.increment(), counter instanceof addon.Counter, addon.Counter.kind()]);
log("counter proto", Object.getOwnPropertyNames(addon.Counter.prototype).sort().join(","));
try {
  addon.Counter(1);
} catch (error) {
  log("Counter()", error);
}
try {
  addon.Counter.prototype.increment.call({});
} catch (error) {
  log("increment on {}", error);
}
class Sub extends addon.Counter {
  twice() {
    this.increment();
    return this.increment();
  }
}
log("subclass", new Sub(1).twice());

const array = new Uint8Array([1, 2, 3, 4]);
log("bytes", addon.bytes(array.subarray(1)));
log("bytes wrote", array);

const proto = { inherited: 1 };
const object = Object.create(proto);
object.b = 2;
object[3] = "three";
object[Symbol("s")] = 4;
Object.defineProperty(object, "hidden", { value: 5, enumerable: false });
log("keys", addon.keys(object));
log("props", addon.props({ a: 1, b: 2 }, "a"));
log("props inherited", addon.props(Object.create({ a: 9 }), "a"));
try {
  addon.props({ "[object Object]": 3 }, {});
} catch (error) {
  log("props by object key", error);
}
log("errors", addon.errors());
log("version", addon.version());
addon.promise(true, "yes").then((value) => log("resolved", value));
addon.promise(false, new Error("no")).catch((error) => log("rejected", error));
log("require again", require("./basic.node") === addon);
module.exports = out;
