// What a comparison function may be, do and see.
const vm = require("vm");
const log = [];
const say = (...x) => log.push(x.join(" "));
const base = () => [5, 2, 8, 1, 9, 3, 7, 4, 6, 0];
const trim = (e, n) => e.stack.split("\n").filter((l) => !l.includes("node:") && !l.includes("Array.sort")).slice(0, n).map((l) => l.trim().replace(/(\/[^\/ :()]+)*\//, "")).join(" | ");

const objs = Array.from({ length: 3000 }, (_, i) => ({ x: (i * 7919) % 101, i }));
const sorted = objs.slice().sort((a, b) => a.x - b.x);
say("stable", sorted.every((v, i) => i === 0 || sorted[i - 1].x < v.x || (sorted[i - 1].x === v.x && sorted[i - 1].i < v.i)));
say(base().sort((a, b) => (a < b ? -1 : 1)).join());
const dir = -1;
say(base().sort((a, b) => dir * (a - b)).join());
let count = 0;
base().sort((a, b) => { count++; return a - b; });
say("captured counter", count);
say(base().sort(function (a, b) { "use strict"; if (this !== undefined || arguments.length !== 2) throw new Error("bad"); return a - b; }).join());
say(base().sort(function (a, b) { return this === globalThis ? a - b : 0; }).join());
say(base().sort((...r) => r.length === 2 ? r[0] - r[1] : 0).join());
say(base().sort(function () { return arguments[0] - arguments[1]; }).join());
say(base().sort((a, b, c = 1) => (a - b) * c).join());
say(base().sort(function named(a, b) { return typeof named === "function" ? a - b : 0; }).join());

// Locals must start fresh on every call.
say(base().sort((a, b) => { let t; var v; if (t !== undefined || v !== undefined) throw new Error("stale"); t = a; v = b; return t - v; }).join());
try { base().sort((a, b) => { if (a > b) { let z = 1; } return later; let later = 1; }); } catch (e) { say(e.constructor.name); }
const made = [];
base().sort((a, b) => { made.push(() => a * 10 + b); return a - b; });
say("closures", made.slice(0, 5).map((f) => f()).join());

// Throws, inside and outside the comparator.
say(base().sort((a, b) => { try { if (a % 2) throw new Error("x"); return a - b; } catch (e) { return a - b; } finally { count++; } }).join());
const kept = base();
let n = 0;
try { kept.sort((a, b) => { if (++n === 7) throw new Error("seventh"); return a - b; }); } catch (e) { say(e.message, kept.join()); }
function thrower(a, b) { throw new Error("trace"); }
function caller() { base().sort(thrower); }
try { caller(); } catch (e) { say(trim(e, 3)); }
try { base().sort((a, b) => null.x); } catch (e) { say(e.constructor.name, trim(e, 1).replace(/:.*/, "")); }
base().sort(function once(a, b) { if (a === 5 || b === 5) { if (!once.done) { once.done = true; say(trim(new Error("mid"), 2)); } } return a - b; });

// Calls, recursion and nested sorts from the comparator.
const depth = (d) => d === 0 ? 0 : depth(d - 1);
say(base().sort((a, b) => depth(50) + a - b).join());
say(base().sort((a, b) => { const inner = base().sort((x, y) => y - x); return inner[0] === 9 ? a - b : 0; }).join());
say(base().sort((a, b) => [b, a].sort((x, y) => x - y)[0] === a ? -1 : 1).join());
try { base().sort(function deep(a, b) { [2, 1].sort(deep); return 0; }); } catch (e) { say(e.constructor.name); }
try { base().sort(function r() { return r(); }); } catch (e) { say(e.constructor.name); }
say(base().sort((a, b) => a - b).join(), "after overflow");

// Results that need conversion, between ordinary ones.
let k = 0;
say(base().sort((a, b) => (++k % 3 === 0 ? { valueOf() { [3, 1].sort((x, y) => x - y); return a - b; } } : k % 3 === 1 ? String(a - b) : a - b)).join());
say(base().sort((a, b) => undefined).join(), base().sort((a, b) => NaN).join(), base().sort((a, b) => a > b).join());
try { base().sort((a, b) => 1n); } catch (e) { say(e.constructor.name); }
try { base().sort((a, b) => ({ valueOf() { throw new Error("valueOf"); } })); } catch (e) { say(e.message); }

// Async and generator comparators, other kinds of functions.
say(base().sort(async (a, b) => a - b).join());
say(base().sort(async (a, b) => { await 0; return a - b; }).join());
say(base().sort(async (a, b) => { throw new Error("rejected"); }).join());
say(base().sort(function* (a, b) { yield 1; }).join());
const gen = (function* () { const out = base().sort((a, b) => a - b); yield out.join(); yield base().sort((a, b) => b - a).join(); })();
say(gen.next().value, gen.next().value);
say(base().sort(((a, b) => a - b).bind(null)).join(), base().sort(new Proxy((a, b) => a - b, {})).join(), base().sort(Math.min).join());
try { base().sort(class {}); } catch (e) { say(e.constructor.name); }
const ctx = vm.createContext({});
say(base().sort(vm.runInContext("(a, b) => [a, b].length === 2 ? a - b : 0", ctx)).join());

// Collections during comparisons.
const many = Array.from({ length: 20000 }, (_, i) => [(i * 7919) % 100003, "s" + i, i]);
many.sort((a, b) => { const tmp = [a.slice(), { s: a[1] + b[1] }]; return tmp[0][0] - b[0]; });
say("gc", many[0][1], many[19999][1], many.length);
process.on("unhandledRejection", () => {});
setTimeout(() => console.log(log.join("\n")), 10);
