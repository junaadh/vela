// clearTimeout by object, by the id `+timeout` handed out, and by that id as a string;
// clearImmediate; a timeout cleared by an earlier callback; Node's argument errors.
const out = [];
const a = setTimeout(() => out.push("never a"), 5);
clearTimeout(a);
const b = setTimeout(() => out.push("never b"), 5);
const id = +b;
out.push("id " + typeof id);
clearTimeout(id);
const c = setTimeout(() => out.push("never c"), 5);
clearTimeout(String(c[Symbol.toPrimitive]()));
const unknown = setTimeout(() => out.push("number not handed out still runs"), 5);
clearTimeout(1e9);
const d = setImmediate(() => out.push("never d"));
clearImmediate(d);
out.push("cleared hasRef " + d.hasRef());
let e;
setTimeout(() => clearTimeout(e), 10);
e = setTimeout(() => out.push("never e"), 10);
for (const bad of [1, "s", null]) {
  try {
    setTimeout(bad);
  } catch (error) {
    out.push(error.code + ": " + error.message);
  }
}
try {
  setImmediate({});
} catch (error) {
  out.push(error.message);
}
clearTimeout(undefined);
clearTimeout({});
clearImmediate(null);
unknown;
module.exports = out;
