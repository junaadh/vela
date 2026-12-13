const s = Symbol("q"), t = Symbol("q"); const w = Object(s); const r = [];
const d = Object.getOwnPropertyDescriptor(Symbol.prototype, Symbol.toPrimitive);
r.push([d.writable, d.enumerable, d.configurable, d.value.name, d.value.length].join());
r.push(Symbol.prototype[Symbol.toStringTag], Object.prototype.toString.call(s));
r.push([w == s, s == w, w == t, w != s, ({}) == s].join());
try { w + ""; } catch (e) { r.push(e.constructor.name); }
try { Symbol.prototype[Symbol.toPrimitive].call(1); } catch (e) { r.push(e.message); }
r.push(w[Symbol.toPrimitive]("number") === s);
r.join(" | ");
