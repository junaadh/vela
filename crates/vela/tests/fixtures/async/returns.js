// return of a value, of a promise, and return await: the extra ticks a returned
// promise takes (it is followed like a thenable).
const out = [];
let p = Promise.resolve();
for (let i = 1; i <= 8; i++) {
  const at = i;
  p = p.then(() => out.push("t" + at));
}
async function value() { return 1; }
async function promise() { return Promise.resolve(2); }
async function awaited() { return await Promise.resolve(3); }
async function thenable() { return { then(r) { r(4); } }; }
async function nothing() {}
value().then((v) => out.push("value " + v));
promise().then((v) => out.push("promise " + v));
awaited().then((v) => out.push("awaited " + v));
thenable().then((v) => out.push("thenable " + v));
nothing().then((v) => out.push("nothing " + v));
module.exports = out;
