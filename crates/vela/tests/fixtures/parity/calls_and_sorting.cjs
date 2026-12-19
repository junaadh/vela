"use strict";
// Sorting long arrays (which pairs the comparison gets, too), calls with `...x` and
// `arguments`. calls_and_sorting.txt is what Node gives.
const log = []; let seed = 11; const rand = (n) => (seed = (seed * 1103515245 + 12345) % 2147483648) % n;
const smile = String.fromCodePoint(128512), last = String.fromCharCode(65535);
const hash = (l) => { let h = 7; for (const x of l) h = (h * 31 + x) % 1000000007; return h; };
const shapes = { random: (i) => rand(1e6), few: () => rand(4), up: (i) => i, down: (i) => -i, saw: (i) => i % 50, runs: (i) => (i % 200 < 120 ? i : -i), nearly: (i) => (i % 97 ? i : rand(5000)), two: (i, n) => (i < n / 2 ? i * 2 : (i - n / 2) * 2 + 1), blocks: (i, n) => (i * 7 % 10) * 1000 + i };
for (const [k, f] of Object.entries(shapes)) for (const n of [64, 65, 100, 129, 500, 1000, 5000]) { const a = Array.from({ length: n }, (_, i) => f(i, n)); const t = []; const r = a.map((v, i) => ({ v, i })).sort((x, y) => { t.push(x.i, y.i); return x.v - y.v; }); log.push(k + n + " " + t.length + " " + hash(t) + " " + hash(r.map((x) => x.i))); }
for (const n of [64, 300, 2000]) { const t = []; const r = Array.from({ length: n }, (_, i) => i).sort((a, b) => { t.push(a, b); return rand(3) - 1; }); log.push("senseless " + n + " " + t.length + " " + hash(t) + " " + hash(r)); }
log.push([10, 9, "1", true, null, 2n, -3.5, "a", undefined, [4], { toString: () => "5" }].sort().map(String).join());
log.push([10, 9, "1", true, null, 2n, -3.5, "a", undefined].sort().map(String).join(), ["b", "a" + smile, "a" + last, "", "ab", "a"].sort().map(escape).join());
class C { constructor() { } } for (const c of [Array, String, new Proxy((a, b) => b - a, {}), Math.max, Object.is]) { try { log.push([1, 3, 2].sort(c).join()); } catch (e) { log.push(e.name); } }
const f = (...a) => a.length + ":" + a.join(); const o = { f, get g() { return f; }, x: 1, m(...a) { return this.x + f(...a); } };
log.push(f(...[1, , 3]), f(...("a" + smile + "b")), f(...[]), f(...[1, 2], ...new Set([3])), o.f(...[1, 2]), o.g(...[4]), o.m(...[5, 6]), Math.max(...[1, 9, 3]), String.fromCharCode(...[72, 105]), [].concat(...[[1], [2]]).join(), String(...[5]), Array(...[3]).length, new Array(...[1, 2]).join(), Error(...["m"]).message, [].push(...[1, 2, 3]), f.call(...[null, 8]), f.apply(...[null, [7]]), Reflect.construct(Date, [0]).getTime());
for (const g of [() => f(...5), () => o.nope(...[1]), () => null.f(...[1]), () => o.x(...[]), () => { throw f(...[1]); }]) try { g(); log.push("no"); } catch (e) { log.push(typeof e === "string" ? e : e.name); }
const deep = (n) => (n ? deep(...[n - 1]) : "end"); log.push(deep(2000)); const rec = () => rec(...[]); try { rec(); } catch (e) { log.push(e.name); }
(function (a) { arguments[0] = 9; arguments.length = 1; log.push(arguments.length, [...arguments].join(), Object.prototype.toString.call(arguments), Object.keys(arguments).join(), JSON.stringify(Object.getOwnPropertyDescriptor(arguments, "length"))); })(1, 2);
(function () { log.push(arguments.length, arguments[0], f.apply(null, arguments), f(...arguments)); })();

const argsCases = {
  count: function () { return arguments.length; }, named(a, b) { a = 5; return arguments.length + ":" + a + b; }, inArrow() { return (() => arguments.length)(); }, nested() { return arguments.length + (function () { return arguments.length; })(1, 2, 3); },
  byDefault(a = arguments.length) { return a + ":" + arguments.length; }, assigned() { arguments.length = 7; return arguments.length; }, raised() { arguments.length++; return arguments.length; }, removed() { delete arguments.length; return typeof arguments.length; },
  destructured() { [arguments.length] = [9]; return arguments.length; }, pattern([x], ...r) { return arguments.length + ":" + x + r.length; }, computed() { return arguments["length"]; },
  shadowed() { { let arguments_ = 1; } const f = (arguments_) => arguments.length; return f(); }, evaluated() { return arguments.length + eval("arguments.length"); }, optional() { return arguments?.length; }, both() { return arguments.length + typeof arguments; }, many() { return Object.keys(arguments).length + ":" + arguments.length; } };
for (const [k, g] of Object.entries(argsCases)) for (const list of [[], [[1]], [[1], 2, 3]]) { let r; try { r = g(...list); } catch (e) { r = e.name; } log.push(k + list.length + " " + r); }
class Counted { constructor(a, b) { this.n = arguments.length; } } class Derived extends Counted { constructor() { super(...arguments); this.m = arguments.length; } } log.push(new Counted(1, 2, 3).n, JSON.stringify(new Derived(1, 2)), Counted.length);
for (const n of [0, 1, 3, 15, 16, 17, 40]) log.push((function () { const a = arguments; return Object.entries(a).join(";") + a.length; })(...Array.from({ length: n }, (_, i) => i)));
module.exports = log.join("\n");
