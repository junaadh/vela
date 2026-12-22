function* g(a, b = a * 2) {
  const x = yield a;
  const y = yield b + x;
  try {
    yield 100;
  } finally {
    log.push("finally");
  }
  return x + y;
}
var log = [];
const it = g(1);
const r = [];
let s = it.next("ignored");
r.push(s.value, s.done);
s = it.next(10);
r.push(s.value, s.done);
s = it.next(20);
r.push(s.value, s.done);
s = it.next();
r.push(s.value, s.done);
s = it.next();
r.push(s.value, s.done);
const it2 = g(5);
it2.next(); it2.next(1); it2.next(2);
s = it2.return(42);
r.push(s.value, s.done, log.join());
function* nums() { let i = 0; while (i < 3) yield i++; }
r.push([...nums()].join("-"));
for (const n of nums()) r.push(n);
function* outer() { yield* nums(); yield "after"; }
r.push([...outer()].join("-"));
const it3 = g(1);
try { it3.throw(new Error("boom")); } catch (e) { r.push(e.message); }
r.push(it3.next().done);
r.push(Object.prototype.toString.call(it3), typeof it3[Symbol.iterator], Object.getPrototypeOf(it3) === g.prototype);
module.exports = r.join(",");
