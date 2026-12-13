// Functions as strings: their source text, V8's text for built-ins.
const out = [];
function f(a, b) { return a + b; }
const arrow = (x) => x * 2;
const obj = { m(a) { return a; }, async am() {}, *gen() {}, get g() { return 1; }, ["c" + 1]() {} };
class K { constructor(x) { this.x = x; } static s() { return 1; } get v() { return 2; } #p() {} }
out.push(String(f), arrow + "", `${obj.m}`, String(obj.am), String(obj.gen), String(Object.getOwnPropertyDescriptor(obj, "g").get), String(obj.c1));
out.push(String(K), String(K.s), String(Object.getOwnPropertyDescriptor(K.prototype, "v").get), String(Math.max), String(f.bind(null)), String([].push), typeof (f + 1), f == f.toString(), [f].join().length > 0);
try { Function.prototype.toString.call({}); } catch (e) { out.push(e.constructor.name, e.message); }
out.join(" | ");
