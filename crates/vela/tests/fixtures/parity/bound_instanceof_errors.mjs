// Bound constructors, Symbol.hasInstance, isConcatSpreadable, error causes and lazy stacks.
const out = [];
function F(x, y) { this.x = x; this.y = y; this.nt = new.target === F; }
const B = F.bind(null, 1);
const b = new B(2);
out.push(b.x, b.y, b.nt, b instanceof F, b instanceof B, Object.getOwnPropertyNames(B).join(), "prototype" in B, B.name, B.length);
class K { constructor(a) { this.a = a; } }
const BK = K.bind(null, 7);
out.push(new BK().a, new BK() instanceof K, new BK() instanceof BK);
try { class Sub extends BK {} out.push(typeof Sub); } catch (e) { out.push(e.constructor.name); }
const arrow = (() => 1).bind(null);
try { new arrow(); } catch (e) { out.push(e.constructor.name); }
const BB = B.bind(null, 2); out.push(new BB().y, BB.name, new BB() instanceof F);
const Even = { [Symbol.hasInstance](n) { return n % 2 === 0; } };
out.push(2 instanceof Even, 3 instanceof Even);
class Q { static [Symbol.hasInstance](v) { return v === "q"; } }
out.push("q" instanceof Q, new Q() instanceof Q);
out.push(typeof Function.prototype[Symbol.hasInstance], Function.prototype[Symbol.hasInstance].name, Function.prototype[Symbol.hasInstance].call(F, b));
try { ({}) instanceof { [Symbol.hasInstance]: 1 }; } catch (e) { out.push(e.constructor.name, e.message); }
const spreadable = { length: 2, 0: "a", 1: "b", [Symbol.isConcatSpreadable]: true };
const noSpread = [9, 8]; noSpread[Symbol.isConcatSpreadable] = false;
out.push(JSON.stringify([1].concat(spreadable, noSpread, [2, , 3])), [1, , 2].concat([3]).length, 1 in [1, , 2].concat([3]));
out.push(Object.keys(Array.prototype[Symbol.unscopables]).length, Object.getPrototypeOf(Array.prototype[Symbol.unscopables]));
out.push(typeof Symbol.dispose, typeof Symbol.asyncDispose, String(Symbol.hasInstance));
const c = new Error("m", { cause: 42 });
out.push(c.cause, Object.getOwnPropertyNames(c).join(), new Error("m", {}).hasOwnProperty("cause"), new Error("m", { cause: undefined }).hasOwnProperty("cause"));
const ag = new AggregateError([1], "agg", { cause: "c" });
out.push(Object.getOwnPropertyNames(ag).join(), ag.cause);
class E extends Error { constructor() { super("m"); this.name = "E"; } }
out.push(new E().stack.split("\n")[0]);
const late = new Error("x"); late.message = "changed"; out.push(late.stack.split("\n")[0]);
const read = new Error("x"); read.stack; read.name = "After"; out.push(read.stack.split("\n")[0]);
const set = new Error("x"); set.stack = 7; out.push(set.stack, typeof Object.getOwnPropertyDescriptor(set, "stack").get);
const d = Object.getOwnPropertyDescriptor(new Error("x"), "stack");
out.push(d.enumerable, d.configurable, d.get === Object.getOwnPropertyDescriptor(new TypeError("y"), "stack").get, d.get.name === "");
try { null.x; } catch (e) { e.name = "Renamed"; out.push(e.stack.split(":")[0], typeof Object.getOwnPropertyDescriptor(e, "stack").get); }
const o = Object.create(new Error("z")); o.stack = 5; out.push(Object.getOwnPropertyNames(o).length, o.stack);
out.push(Error.length, AggregateError.length, new Error("s").stack.split("\n").length > 1);
out.join(" | ");
