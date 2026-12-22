// Async generators and for await: the queue, return/throw, yield*, closing, errors.
// Expected: Node 26's log (tests/async.rs). Ends with the log, read once the jobs ran.
const show = (r) => "{" + Object.keys(r).filter((k) => r[k] !== undefined).map((k) => '"' + k + '":' + (typeof r[k] === "string" ? '"' + r[k] + '"' : String(r[k]))).join(",") + "}";

const log = [];
const tick = (n) => { let p = Promise.resolve(); for (let i = 0; i < n; i++) p = p.then(() => {}); return p; };
function ticker(label, n) { let p = Promise.resolve(); for (let i = 1; i <= n; i++) { p = p.then(() => log.push(label + i)); } }
async function main() {
  // 1. basic
  async function* g1() { log.push("g1 start"); const x = yield 1; log.push("got " + x); yield await Promise.resolve(2); return 3; }
  const it = g1();
  log.push(Object.prototype.toString.call(it) + " " + typeof it.next + " " + (it[Symbol.asyncIterator]() === it));
  const p1 = it.next("a"); const p2 = it.next("b"); const p3 = it.next("c"); const p4 = it.next("d");
  log.push("queued " + (p1 instanceof Promise));
  for (const p of [p1, p2, p3, p4]) { const r = await p; log.push(show(r)); }
  // 2. tick ordering of next vs ticker
  async function* g2() { yield 1; yield 2; }
  const i2 = g2();
  ticker("t", 6);
  i2.next().then((r) => log.push("n1 " + r.value));
  i2.next().then((r) => log.push("n2 " + r.value));
  i2.next().then((r) => log.push("n3 " + r.done));
  await tick(10);
  // 3. yield a promise: awaited
  async function* g3() { const v = yield Promise.resolve("p"); log.push("g3 got " + v); }
  const i3 = g3();
  log.push("g3 " + show(await i3.next()));
  // 4. rejection inside: rejects and then done
  async function* g4() { yield 1; throw new Error("boom"); }
  const i4 = g4();
  await i4.next();
  try { await i4.next(); } catch (e) { log.push("g4 " + e.message); }
  log.push("g4 after " + show(await i4.next()));
  // 5. return() while suspended at yield, with finally
  async function* g5() { try { yield 1; yield 2; } finally { log.push("g5 finally"); await null; log.push("g5 finally2"); } }
  const i5 = g5(); await i5.next();
  log.push("g5 ret " + show(await i5.return(9)));
  log.push("g5 next " + show(await i5.next()));
  // 6. return() before start, with promise value; throw() before start
  async function* g6() { log.push("g6 never"); }
  log.push("g6 ret " + show(await g6().return(Promise.resolve(5))));
  try { await g6().throw(new Error("t6")); } catch (e) { log.push("g6 throw " + e.message); }
  // 7. throw() into a suspended yield, caught
  async function* g7() { try { yield 1; } catch (e) { log.push("g7 caught " + e); yield 2; } }
  const i7 = g7(); await i7.next();
  log.push("g7 " + show(await i7.throw("x")));
  // 8. return with rejected promise
  async function* g8() { return Promise.reject(new Error("r8")); }
  try { await g8().next(); } catch (e) { log.push("g8 " + e.message); }
  async function* g8b() { try { return Promise.reject(new Error("r8b")); } catch (e) { log.push("g8b caught " + e.message); return 1; } }
  log.push("g8b " + show(await g8b().next()));
  // 9. return(rejected) at yield: becomes throw at yield
  async function* g9() { try { yield 1; } catch (e) { log.push("g9 caught " + e); } }
  const i9 = g9(); await i9.next();
  log.push("g9 " + show(await i9.return(Promise.reject("rr"))));
  // 10. for await over async gen, array of promises, sync iterable with break
  async function* nums() { try { yield 1; yield 2; yield 3; } finally { log.push("nums closed"); } }
  for await (const n of nums()) { log.push("n" + n); if (n === 2) break; }
  for await (const v of [Promise.resolve("a"), "b"]) log.push("v" + v);
  const sync = { [Symbol.iterator]() { let i = 0; return { next() { i++; return { value: i, done: i > 3 }; }, return() { log.push("sync return"); return {}; } }; } };
  for await (const s of sync) { log.push("s" + s); if (s === 2) break; }
  // 11. for await with throw in body closes
  try { for await (const n of nums()) { throw new Error("body"); } } catch (e) { log.push("caught " + e.message); }
  // 12. yield* async
  async function* inner() { const x = yield "i1"; log.push("inner got " + x); return "iret"; }
  async function* outer() { const r = yield* inner(); log.push("outer r " + r); yield* ["s1", "s2"]; }
  const io = outer();
  log.push(show(await io.next()), show(await io.next("X")), show(await io.next()), show(await io.next()), show(await io.next()));
  // 13. ordering of for await vs ticker
  async function* g13() { yield 1; yield 2; }
  ticker("u", 8);
  for await (const v of g13()) log.push("f" + v);
  log.push("f done");
  await tick(10);
  // 14. errors
  const bad = async () => { try { for await (const x of 5) {} } catch (e) { log.push(e.constructor.name + ": " + e.message); } };
  await bad();
  try { await (async function* () {}).prototype; } catch {}
  const AG = Object.getPrototypeOf(async function* () {});
  log.push(Object.prototype.toString.call(AG) + " " + Object.prototype.toString.call(AG.prototype) + " " + AG.prototype[Symbol.toStringTag]);
  try { await AG.prototype.next.call({}); } catch (e) { log.push(e.constructor.name + ": " + e.message); }
  try { const g = (function* () {})(); await AG.prototype.next.call(g); } catch (e) { log.push(e.constructor.name + ": " + e.message); }
  try { (function* () {}).prototype.next.call((async function* () {})()); } catch (e) { log.push(e.constructor.name + ": " + e.message); }
  log.push(typeof (async function* () {}).prototype + " " + (Object.getPrototypeOf((async function* () {})()) === undefined));
  log.push(String(Object.getPrototypeOf(AG.prototype) === Object.getPrototypeOf(Object.getPrototypeOf((async function* () {})()[Symbol.asyncIterator]))));
  // 15. yield* with non-object results / missing throw
  async function* d() { yield* { [Symbol.asyncIterator]() { return { next() { return 5; } }; } }; }
  try { await d().next(); } catch (e) { log.push(e.constructor.name + ": " + e.message); }
  async function* d2() { yield* { [Symbol.asyncIterator]() { return { next() { return { value: 1, done: false }; }, return() { log.push("d2 return"); return {}; } }; } }; }
  const id2 = d2(); await id2.next();
  try { await id2.throw(new Error("x")); } catch (e) { log.push(e.constructor.name + ": " + e.message); }
  // 16. await in parameters? default params throw synchronously
  async function* g16(a = (() => { throw new Error("param"); })()) {}
  try { g16(); } catch (e) { log.push("sync " + e.message); }
}
main().then(() => {}, (e) => log.push("FAIL " + e + " " + (e && e.stack)));
module.exports = log;
