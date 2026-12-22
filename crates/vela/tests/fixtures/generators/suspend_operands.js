// A suspension inside an expression whose operands were evaluated before it: each
// result is carried across the next one.
function* g() {
  const x = (yield 1) + (yield 2);
  const y = (yield* [5]) + (yield 6);
  return x + "," + y;
}
const it = g();
it.next();
it.next(3);
it.next(4);
it.next();
module.exports = it.next(10).value;
