// `using`, `await using`, DisposableStack, AsyncDisposableStack, SuppressedError.
const out = [];
const log = [];
const res = (name, fail) => ({ [Symbol.dispose]() { log.push("d" + name); if (fail) throw new Error(name); } });
{
  using a = res("a"), b = res("b");
  using nothing = null;
  log.push("body");
}
out.push(log.join(","));
log.length = 0;
try {
  using x = res("x", true);
  using y = res("y", true);
  throw new Error("body");
} catch (e) {
  out.push(e.constructor.name, e.error.message, e.suppressed.constructor.name, e.suppressed.error.message, e.suppressed.suppressed.message);
}
out.push(log.join(","));
try { using bad = 5; } catch (e) { out.push(e.constructor.name); }
try { using bad = {}; } catch (e) { out.push(e.constructor.name); }
function f() { using r = res("f"); return "ret"; }
log.length = 0; out.push(f(), log.join(","));
log.length = 0;
for (using r of [res("1"), res("2")]) { log.push("it"); }
out.push(log.join(","));
const stack = new DisposableStack();
log.length = 0;
stack.use(res("u")); stack.defer(() => log.push("defer")); stack.adopt(7, (v) => log.push("adopt" + v));
const moved = stack.move();
out.push(stack.disposed, moved.disposed);
moved.dispose(); moved.dispose();
out.push(log.join(","), moved.disposed, Object.prototype.toString.call(moved));
try { moved.use(res("z")); } catch (e) { out.push(e.constructor.name); }
const se = new SuppressedError(1, 2, "msg");
out.push(Object.getOwnPropertyNames(se).join(), se.error, se.suppressed, se.message, SuppressedError.length, se instanceof Error);
log.length = 0;
async function g() {
  await using a = { async [Symbol.asyncDispose]() { log.push("async a"); } };
  await using b = res("syncb");
  log.push("gbody");
}
await g();
out.push(log.join(","));
const as = new AsyncDisposableStack();
log.length = 0;
as.use(res("s")); as.defer(async () => log.push("deferA"));
await as.disposeAsync();
out.push(log.join(","), as.disposed, typeof Symbol.dispose);
out.join(" | ");
