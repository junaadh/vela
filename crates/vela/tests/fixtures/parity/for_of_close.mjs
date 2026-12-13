const log = [];
const make = (tag, bad) => ({ [Symbol.iterator]() { let i = 0; return { next() { return { value: i++, done: i > 3 }; }, return() { log.push(tag + ":return"); if (bad) throw new Error("ret"); return {}; } }; } });
try { for (const x of make("a")) { if (x === 1) throw new Error("boom"); } } catch (e) { log.push("caught " + e.message); }
try { for (const x of make("b", true)) { throw new Error("first"); } } catch (e) { log.push("caught " + e.message); }
for (const x of make("c")) { if (x === 1) break; }
for (const x of make("d")) { if (x === 0) continue; }
try { for (const [p] of make("e")) {} } catch (e) { log.push("caught " + e.constructor.name); }
function f() { for (const x of make("f")) { return x; } }
f();
outer: for (const y of [1]) { for (const x of make("g")) { continue outer; } }
for (const x of [1, 2]) { try { throw 1; } catch {} }
let s = 0; for (const x of [1, 2, 3]) { s += x; } log.push(String(s));
log.join(" ");