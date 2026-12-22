var out = [];
const tries = [
  () => Object.getPrototypeOf(function*(){}).prototype.next.call({}),
  () => Object.getPrototypeOf(function*(){}).prototype.return.call(1),
  () => { function* g(){ it.next(); yield 1 } var it = g(); it.next(); },
  () => { function* g(){ yield* {[Symbol.iterator](){return {next(){return 1}}}} } g().next(); },
  () => { function* g(){ yield* {[Symbol.iterator](){return {next(){return {done:false}}}}} } const i = g(); i.next(); i.throw(5); },
  () => { function* g(){} new g(); },
  () => { function* g(){ yield* 5 } g().next(); },
];
for (const t of tries) { try { t(); out.push("ok"); } catch (e) { out.push(e.constructor.name + ": " + e.message); } }
function* g(){}
const GF = Object.getPrototypeOf(g);
out.push(Object.getOwnPropertyNames(g).join(), Object.getOwnPropertyNames(g.prototype).length, Object.getOwnPropertyNames(GF).join(), Object.getOwnPropertyNames(GF.prototype).join());
out.push(String(g()), Object.prototype.toString.call(g), GF.prototype[Symbol.toStringTag], GF[Symbol.toStringTag]);
const d = Object.getOwnPropertyDescriptor(GF.prototype, "next"), p = Object.getOwnPropertyDescriptor(g, "prototype");
out.push([d.writable, d.enumerable, d.configurable, p.writable, p.enumerable, p.configurable, GF.prototype.next.name, GF.prototype.next.length, GF.prototype.return.name, g.name, g.length].join());
module.exports = out.join("\n");
