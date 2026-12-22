// Await's tick counts against plain promise chains: a value, a native promise, a
// thenable, a promise subclass, and an already-rejected promise.
const out = [];
const tick = (name, n) => {
  let p = Promise.resolve();
  for (let i = 1; i <= n; i++) {
    const at = i;
    p = p.then(() => out.push(name + at));
  }
};
tick("t", 6);
(async () => { await 1; out.push("value"); })();
(async () => { await Promise.resolve(); out.push("native"); })();
(async () => { await { then(r) { r(); } }; out.push("thenable"); })();
class Sub extends Promise {}
(async () => { await Sub.resolve(); out.push("subclass"); })();
(async () => { try { await Promise.reject(1); } catch (e) { out.push("rejected " + e); } })();
(async () => { await undefined; await null; await 0; out.push("three"); })();
module.exports = out;
