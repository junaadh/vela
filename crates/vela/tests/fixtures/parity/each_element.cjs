const lines = [];
const show = (value) => {
  if (Array.isArray(value)) return value.constructor.name + "(" + value.length + ")" + JSON.stringify(Object.keys(value).map((key) => [key, show(value[key])]));
  if (typeof value === "object" && value !== null) return JSON.stringify(value);
  return Object.is(value, -0) ? "-0" : typeof value === "string" ? JSON.stringify(value) : String(value);
};
const t = (name, f) => {
  let shown;
  try { shown = show(f()); } catch (error) { shown = "throws " + (error?.name ?? error); }
  lines.push(name + " => " + shown);
};
const methods = ["map", "forEach", "filter", "some", "every", "find", "findIndex", "reduce"];
class List extends Array {}
const holes = [1, , 3, , undefined, null];
const made = {
  numbers: () => [1, 2, 3, 0, -0, NaN], empty: () => [], holes: () => holes.slice(), strings: () => ["a", "", "b"], list: () => List.from([1, 2, 0]),
  long: () => Array.from({ length: 100 }, (_, i) => i - 50), frozen: () => Object.freeze([1, 0, 2]), sparse: () => { const a = []; a[5] = 1; return a; },
  like: () => ({ length: 3, 0: "x", 2: "z", __proto__: Array.prototype }), typed: () => Object.setPrototypeOf(new Uint8Array([1, 0, 2]), Array.prototype),
  proxy: () => new Proxy([1, , 3], {}), species: () => { const a = [1, 2]; a.constructor = { [Symbol.species]: List }; return a; },
  getter: () => Object.defineProperty([1, 2, 3], 1, { get() { return "got"; }, enumerable: true, configurable: true }),
};
for (const method of methods) {
  for (const [name, make] of Object.entries(made)) {
    const seen = [];
    t(method + " " + name, () => {
      "use strict";
      const array = make();
      const result = array[method](function (...args) {
        const last = args.pop();
        seen.push(args.map((arg) => (Object.is(arg, array) ? "array" : show(arg))).join(":") + (last === array) + args.length + (this === undefined));
        return method === "reduce" ? args[0] + String(args[1]) : args[0];
      }, ...(method === "reduce" ? ["start"] : []));
      return Object.is(result, array) ? "the array" : result;
    });
    lines.push(seen.join(" "));
  }
  // What it is called with, and returns.
  const it = { name: "it" };
  t(method + " this", () => { let self; [1][method](function () { "use strict"; self = this; }, it); return self === it; });
  t(method + " this primitive", () => { let self; [1][method](function () { "use strict"; self = this; }, 5); return self; });
  t(method + " bound", () => [4][method](function (...args) { return [this.name, args.length].join(); }.bind(it), 0));
  t(method + " rest, arguments", () => { let seen; [4][method](function (a, ...rest) { seen = [arguments.length, rest.length]; }, 0); return seen; });
  for (const bad of [undefined, null, 5, "f", {}, Object.assign(() => 1, { x: 1 })]) t(method + " with " + typeof bad, () => [1, 2][method](bad, 0));
  t(method + " with nothing", () => [1][method]());
  t(method + " empty with nothing", () => [][method]());
  t(method + " truthy", () => ["", 0, NaN, null, undefined, "0", {}].map((value) => show([1, 2][method](() => value, 7))).join());
  t(method + " async", () => typeof [1][method](async (x) => x, 0));
  // Throwing, at once and from below, then working again.
  t(method + " throws", () => [1, 2, 3][method]((x, y) => { if (x === 2 || y === 2) throw new RangeError(); }, 0));
  t(method + " throws a value", () => { try { [1][method](() => { throw 7; }, 0); } catch (error) { return error; } });
  t(method + " finally", () => { const order = []; try { [1, 2][method](() => { try { throw 1; } finally { order.push("inner"); } }, 0); } catch { order.push("caught"); } finally { order.push("outer"); } return order.join(); });
  t(method + " caught inside", () => { let n = 0; [1, 2, 3][method](() => { try { throw 1; } catch { n++; } return method === "every"; }, 0); return n; });
  // The array changes as it goes.
  t(method + " grows", () => { const a = [1, 2]; let n = 0; a[method](() => { a.push(n); n++; return method === "every"; }, 0); return [n, a.length]; });
  t(method + " shrinks", () => { const a = [1, 2, 3, 4]; const seen = []; const r = a[method]((x, y) => { seen.push(method === "reduce" ? y : x); a.pop(); return method === "every"; }, 0); return [seen, r]; });
  t(method + " empties", () => { const a = [{ a: 1 }, { a: 2 }, { a: 3 }]; let n = 0; const r = a[method](() => { a.length = 0; n++; return true; }, 0); return [n, r]; });
  t(method + " deletes", () => { const a = [1, 2, 3]; const seen = []; const r = a[method]((x, y) => { seen.push(method === "reduce" ? y : x); delete a[1]; return method === "every"; }, 0); return [seen, r]; });
  t(method + " writes", () => { const a = [1, 2, 3]; return a[method]((x, i, b) => { if (method === "reduce") { a[b + 1] = 9; return x + i; } a[i + 1] = 9; return i < 3 && method !== "find"; }, 0); });
  t(method + " accessor appears", () => { const a = [1, 2, 3]; return show(a[method]((x, y) => { Object.defineProperty(a, 2, { get: () => "late", configurable: true }); return method === "reduce" ? x + String(y) : method === "find" ? x === "late" : x; }, 0)); });
  t(method + " accessor throws", () => { const a = [1, 2, 3]; return a[method]((x) => { Object.defineProperty(a, 2, { get() { throw new SyntaxError(); }, configurable: true }); return method === "every"; }, 0); });
  t(method + " inherited element", () => { Array.prototype[1] = "proto"; try { return [1, , 3][method]((x, y) => (method === "reduce" ? x + String(y) : method === "find" || method === "findIndex" ? x === "proto" : x), 0); } finally { delete Array.prototype[1]; } });
  // Within itself, deeply, and with much garbage.
  t(method + " nested", () => [1, 2][method]((x) => [3, 4][method]((y) => [5][method](() => x, 0), 0), 0));
  t(method + " deep", () => { const down = (n) => (n === 0 ? 1 : [n][method](() => down(n - 1), 0)); down(60); return "done"; });
  t(method + " too deep", () => { const down = () => [1][method](down, 0); return down(); });
  t(method + " garbage", () => {
    const a = Array.from({ length: 300 }, (_, i) => ({ i }));
    const r = a[method]((x, y, z) => {
      const item = method === "reduce" ? y : x, index = method === "reduce" ? z : y;
      a[index] = null;
      let kept; for (let k = 0; k < 400; k++) kept = { item: "x".repeat(20) + k, list: [k, index] };
      if (method === "reduce") return { sum: x.sum + item.i, last: kept };
      return method === "map" ? { was: item.i, kept } : method === "filter" ? item.i % 50 === 0 : method === "find" || method === "findIndex" || method === "some" ? item.i === 299 : true;
    }, { sum: 0 });
    return method === "map" ? [r.length, r[0], r[299], r.every((x, i) => x.was === i)] : r;
  });
}
t("reduce with no value", () => [[1, 2, 3].reduce((a, b) => a + b), [, 5].reduce(() => 1), [5].reduce(() => 1)]);
t("reduce nothing", () => [].reduce((a, b) => a + b));
t("reduce holes only", () => [, ,].reduce((a, b) => a + b));
t("reduce from undefined", () => [1, 2].reduce((a, b) => String(a) + b, undefined));
t("map keeps holes", () => { const r = holes.map((x) => x); return [1 in r, 4 in r, r.length, r]; });
t("map at the end", () => { const r = [1, , ,].map((x) => x); return [r.length, 2 in r]; });
t("map result is its own", () => { const a = [1, 2], r = a.map((x) => x); r.push(3); r[0] = 9; return [a, r, r === a]; });
t("subclass", () => { class Mine extends Array { map(f) { return "mine " + super.map(f).length; } } return Mine.from([1, 2]).map((x) => x); });
t("called on others", () => [Array.prototype.map.call("ab", (x) => x + x), Array.prototype.filter.call({ length: 2, 0: 1, 1: 0 }, (x) => x), Array.prototype.map.call([1, 2], (x) => x * 2)]);
t("on null", () => Array.prototype.map.call(null, (x) => x));
t("generator inside", () => { function* g() { yield [1, 2].map((x) => x + 1); yield [3].some((x) => x); } return [...g()]; });
t("from a callback of sort", () => [3, 1, 2].sort((a, b) => [a].map((x) => x - b)[0]));
for (const text of ["", "a", "caf" + String.fromCharCode(233), String.fromCharCode(0x787, 0x20ac), String.fromCodePoint(0x1f600) + "x", "a" + String.fromCharCode(0xd800), String.fromCharCode(0xdc00) + "b", "x".repeat(300)]) {
  t("encode " + text.length, () => { const bytes = new TextEncoder().encode(text); return [Object.getPrototypeOf(bytes) === Uint8Array.prototype, bytes.buffer.byteLength === bytes.length, bytes.byteOffset, [...bytes].slice(0, 12).join()]; });
}
t("encode others", () => [new TextEncoder().encode().length, new TextEncoder().encode(undefined).length, [...new TextEncoder().encode(null)].join(), [...new TextEncoder().encode(12)].join()]);
module.exports = lines.join("\n");
