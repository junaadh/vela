var r = [];
// yield inside expressions keeps the values around it
function* ex() { const a = 1; const b = a + (yield "x") * 2; r.push(b); const c = [a, yield "y", b]; r.push(c.join("/")); return (yield 1) ? yield 2 : 3; }
const e = ex(); e.next(); e.next(5); e.next(9); e.next(true); r.push(e.next(4).value);
// try/catch around yield sees throw()
function* tc() { while (true) { try { yield 1; } catch (err) { r.push("caught " + err); } } }
const t = tc(); t.next(); t.next(); t.throw("a"); t.throw("b"); r.push(t.return(7).value);
// return() runs finally, which may yield
function* fy() { try { yield 1; } finally { yield 2; r.push("cleanup"); } }
const f = fy(); f.next(); let s = f.return(9); r.push(s.value + ":" + s.done); s = f.next(); r.push(s.value + ":" + s.done);
// finally's return overrides
function* fo() { try { yield 1; } finally { return "over"; } }
const o = fo(); o.next(); r.push(o.return("x").value);
// yield* passes next/throw/return through
function* inner() { try { const v = yield "i1"; r.push("inner got " + v); yield "i2"; } finally { r.push("inner done"); } return "ret"; }
function* outer() { const v = yield* inner(); r.push("outer got " + v); yield "o"; }
let it = outer(); r.push(it.next().value, it.next("A").value, it.next().value, it.next().done);
it = outer(); it.next(); const rr = it.return(5); r.push(rr.value + "/" + rr.done);
it = outer(); it.next(); try { it.throw(new Error("E")); } catch (err) { r.push("thrown " + err.message); }
// methods, computed and symbol
class Tree { constructor(v, l, rr) { this.v = v; this.l = l; this.r = rr; }
  *[Symbol.iterator]() { if (this.l) yield* this.l; yield this.v; if (this.r) yield* this.r; } }
const tree = new Tree(2, new Tree(1), new Tree(4, new Tree(3)));
r.push([...tree].join(""));
const obj = { *gen(n) { for (let i = 0; i < n; i++) yield this.k + i; }, k: 10 };
r.push([...obj.gen(3)].join(","));
// early exit from for-of closes the generator
function* closing() { try { yield 1; yield 2; yield 3; } finally { r.push("closed"); } }
for (const x of closing()) { if (x === 2) break; }
const [first] = closing();
r.push(first);
// defaults run at the call, the body at the first next()
const order = [];
function* lazy(a = order.push("default")) { order.push("body"); }
const l = lazy(); order.push("called"); l.next();
r.push(order.join(">"));
// closures and state
function counter() { let n = 0; return function* () { while (true) n += yield n; }; }
const c = counter()(); c.next(); c.next(5); r.push(c.next(2).value);
// already running
function* selfish() { yield me.next(); }
var me = selfish();
try { me.next(); } catch (err) { r.push(err.constructor.name + ": " + err.message); }
r.push(me.next().done);
// Map and Array.from take generators
function* pairs() { yield ["a", 1]; yield ["b", 2]; }
r.push(new Map(pairs()).get("b"), Array.from(pairs(), (p) => p[0]).join(""));
// prototypes
function* g() {}
const GF = Object.getPrototypeOf(g);
r.push(Object.getPrototypeOf(g()) === g.prototype, Object.getPrototypeOf(g.prototype) === GF.prototype, Object.getOwnPropertyNames(g.prototype).length, typeof GF.prototype.next, g.prototype.hasOwnProperty("constructor"));
g.prototype = null;
r.push(Object.getPrototypeOf(g()) === GF.prototype);
try { new g(); } catch (err) { r.push(err.constructor.name); }
// deep recursion through yield*
function* deep(n) { if (n > 0) yield* deep(n - 1); else yield "bottom"; }
r.push(deep(500).next().value);
module.exports = r.join(" | ");
