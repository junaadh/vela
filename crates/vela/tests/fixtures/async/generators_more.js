// Async generators: yield* ticks, requests while running, methods, labeled continue, closing errors.
// Expected: Node 26's log (tests/async.rs). Ends with the log, read once the jobs ran.
const show = (r) => "{" + Object.keys(r).filter((k) => r[k] !== undefined).map((k) => '"' + k + '":' + (typeof r[k] === "string" ? '"' + r[k] + '"' : String(r[k]))).join(",") + "}";

const log = [];
const tick = (n) => { let p = Promise.resolve(); for (let i = 0; i < n; i++) p = p.then(() => {}); return p; };
function ticker(label, n) { let p = Promise.resolve(); for (let i = 1; i <= n; i++) { p = p.then(() => log.push(label + i)); } }
async function main() {
  // A. yield* ticks
  async function* inner() { yield 1; return 2; }
  async function* outer() { const r = yield* inner(); log.push("r" + r); }
  ticker("a", 10);
  const io = outer();
  io.next().then((r) => log.push("A1 " + show(r)));
  io.next().then((r) => log.push("A2 " + show(r)));
  await tick(12);
  // B. return() through yield* with inner return method (done true)
  async function* inner2() { try { yield 1; } finally { log.push("inner2 finally"); } }
  async function* outer2() { try { yield* inner2(); } finally { log.push("outer2 finally"); } }
  ticker("b", 10);
  const o2 = outer2();
  await o2.next();
  o2.return(7).then((r) => log.push("B " + show(r)));
  await tick(12);
  // C. return() through yield* to a sync iterable without return
  async function* outer3() { yield* [1, 2]; }
  ticker("c", 10);
  const o3 = outer3();
  await o3.next();
  o3.return(Promise.resolve(8)).then((r) => log.push("C " + show(r)));
  await tick(12);
  // C2. return through yield* to an async iterator without return
  const noReturn = { [Symbol.asyncIterator]() { return { next() { return Promise.resolve({ value: 1, done: false }); } }; } };
  async function* outer4() { yield* noReturn; }
  ticker("d", 10);
  const o4 = outer4();
  await o4.next();
  o4.return(9).then((r) => log.push("C2 " + show(r)));
  await tick(12);
  // D. requests while executing / awaiting
  async function* slow() { log.push("slow start"); await null; log.push("slow mid"); yield "x"; await null; yield "y"; }
  const s = slow();
  s.next().then((r) => log.push("D1 " + show(r)));
  s.return("early").then((r) => log.push("D2 " + show(r)));
  s.next().then((r) => log.push("D3 " + show(r)));
  await tick(10);
  // E. async * methods
  const obj = { async *m() { yield this === obj; } };
  class K { async *gen() { yield 1; yield 2; } static async *s() { yield "s"; } }
  log.push("E " + show(await obj.m().next()));
  const vals = []; for await (const v of new K().gen()) vals.push(v); for await (const v of K.s()) vals.push(v);
  log.push("E2 " + vals.join());
  log.push("E3 " + Object.prototype.toString.call(K.prototype.gen) + " " + K.prototype.gen.name + " " + typeof K.prototype.gen.prototype);
  // F. labeled continue out of for await closes inner
  async function* src(name) { try { yield 1; yield 2; } finally { log.push(name + " closed"); } }
  outer: for (const i of [1, 2]) { for await (const v of src("src" + i)) { log.push("F " + i + v); continue outer; } }
  // G. return inside for await in async function
  async function firstOf(it) { for await (const v of it) { return v; } }
  log.push("G " + await firstOf(src("G")));
  // H. close errors: return() result not an object on break
  const badClose = { [Symbol.asyncIterator]() { return { next() { return { value: 1, done: false }; }, return() { return 5; } }; } };
  try { for await (const v of badClose) { break; } } catch (e) { log.push("H " + e.constructor.name + ": " + e.message); }
  // H2. throw in body with return() rejecting: original error wins
  const rejClose = { [Symbol.asyncIterator]() { return { next() { return { value: 1, done: false }; }, return() { log.push("rej return"); return Promise.reject(new Error("close")); } }; } };
  try { for await (const v of rejClose) { throw new Error("orig"); } } catch (e) { log.push("H2 " + e.message); }
  // H3. break with return() rejecting: rejection thrown
  try { for await (const v of rejClose) { break; } } catch (e) { log.push("H3 " + e.message); }
  // I. next() returning non-object in for await
  const badNext = { [Symbol.asyncIterator]() { return { next() { return 3; } }; } };
  try { for await (const v of badNext) {} } catch (e) { log.push("I " + e.message); }
  // J. sync iterator yielding rejected promise in for await: closes sync iterator
  const syncRej = { [Symbol.iterator]() { return { next() { return { value: Promise.reject(new Error("sv")), done: false }; }, return() { log.push("syncRej return"); return {}; } }; } };
  try { for await (const v of syncRej) {} } catch (e) { log.push("J " + e.message); }
  // K. yield inside for await in async generator
  async function* relay(it) { for await (const v of it) yield v * 10; }
  const got = []; for await (const v of relay(src("K"))) got.push(v);
  log.push("K " + got.join());
  // L. await in finally during return(), and throw() into yield*
  async function* inner5() { try { yield 1; } catch (e) { log.push("inner5 caught " + e); yield 2; } }
  async function* outer5() { yield* inner5(); }
  const o5 = outer5(); await o5.next();
  log.push("L " + show(await o5.throw("boom")));
  // M. Symbol.asyncIterator basics
  log.push("M " + typeof Symbol.asyncIterator + " " + String(Symbol.asyncIterator) + " " + (Symbol.asyncIterator in (async function* () {})()));
  // N. generator prototype property chain
  async function* named() {}
  log.push("N " + (Object.getPrototypeOf(named) === Object.getPrototypeOf(async function* () {})) + " " + (Object.getPrototypeOf(named.prototype) === Object.getPrototypeOf(named).prototype) + " " + named.prototype.hasOwnProperty("constructor") + " " + (named() instanceof named));
  // O. yield in expression, yield precedence, yield undefined
  async function* expr() { const a = (yield 1) + (yield 2); yield a; yield; }
  const e = expr(); const parts = [];
  parts.push((await e.next()).value, (await e.next(10)).value, (await e.next(20)).value, (await e.next()).value);
  log.push("O " + parts.join());
  // P. many awaits ticker interplay
  async function* counter() { for (let i = 0; i < 3; i++) { await null; yield i; } }
  ticker("p", 12);
  const pv = []; for await (const v of counter()) { pv.push(v); log.push("pv" + v); }
  await tick(14);
}
main().then(() => {}, (e) => log.push("FAIL " + e + " " + (e && e.stack)));
module.exports = log;
