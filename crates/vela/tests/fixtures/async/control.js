// try/catch/finally around await, loops, recursion, and the order of the synchronous
// part against the rest.
const out = [];
async function steps(n) {
  let total = 0;
  for (let i = 0; i < n; i++) {
    total += await i;
  }
  return total;
}
steps(5).then((v) => out.push("steps " + v));
async function fail() {
  try {
    out.push("try");
    await null;
    throw new RangeError("inner");
  } catch (e) {
    out.push("catch " + e.name);
    await null;
    return "from catch";
  } finally {
    out.push("finally");
  }
}
fail().then((v) => out.push(v));
async function override() {
  try {
    return "lost";
  } finally {
    await null;
    out.push("override finally");
  }
}
override().then((v) => out.push("override " + v));
async function rethrow() {
  try {
    await Promise.reject(new Error("first"));
  } finally {
    out.push("rethrow finally");
  }
}
rethrow().catch((e) => out.push("rethrow " + e.message));
async function fib(n) {
  return n < 2 ? n : (await fib(n - 1)) + (await fib(n - 2));
}
fib(10).then((v) => out.push("fib " + v));
async function sync() { out.push("sync body"); return 1; }
const before = sync();
out.push("after sync call " + (before instanceof Promise));
async function args(a, b = a + 1) { await null; return a + b + arguments.length; }
args(1).then((v) => out.push("args " + v));
async function badDefault(a = (() => { throw new Error("default"); })()) { out.push("never"); }
const bad = badDefault();
out.push("bad default returned " + (bad instanceof Promise));
bad.catch((e) => out.push("bad " + e.message));
module.exports = out;
