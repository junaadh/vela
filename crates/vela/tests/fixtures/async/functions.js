// Async arrows, methods, class methods and function expressions: their this and
// arguments, names, lengths, and that new refuses them.
const out = [];
const named = async function named(a, b) {};
out.push(named.name + " " + named.length + " " + typeof named);
const arrow = async (x) => x;
out.push(arrow.name + " " + arrow.length);
try {
  new named();
} catch (e) {
  out.push(e.constructor.name);
}
function outer() {
  const inner = async () => {
    await null;
    return this.tag + " " + arguments[0];
  };
  return inner();
}
outer.call({ tag: "outer" }, "arg").then((v) => out.push("arrow this " + v));
class Counter {
  constructor() { this.count = 0; }
  async add(n) { await null; this.count += n; return this.count; }
  static async make() { const c = new Counter(); await c.add(2); return c; }
}
Counter.make().then((c) => out.push("static " + c.count));
const literal = { v: 3, async get() { return this.v; } };
literal.get().then((v) => out.push("literal " + v));
out.push(Object.prototype.toString.call(named) + " " + (Object.getPrototypeOf(arrow) === Object.getPrototypeOf(named)) + " " + (Object.getPrototypeOf(named) !== Function.prototype) + " " + ("prototype" in named) + " " + Object.getPrototypeOf(named).constructor.name);
const p = (async () => {})();
out.push(Object.prototype.toString.call(p));
module.exports = out;
