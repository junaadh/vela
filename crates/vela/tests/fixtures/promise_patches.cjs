// What Promise, its prototype and one promise answer after each is patched and restored.
const log = [];
const say = (x) => log.push(String(x));
const P = Promise.prototype;
const then = P.then, resolve = Promise.resolve, species = Object.getOwnPropertyDescriptor(Promise, Symbol.species);
const ctor = Object.getOwnPropertyDescriptor(P, "constructor");
const thenDesc = Object.getOwnPropertyDescriptor(P, "then");

// The same calls each time; each prints which hooks ran and how they ended.
async function use(tag, p) {
  say("-- " + tag);
  const q = p || resolve.call(Promise, tag);
  const show = (n, x) => say(n + " " + (x && x.constructor ? x.constructor.name : typeof x) + " " + (x instanceof Promise));
  try {
    show("then", q.then(() => {}));
    show("catch", q.catch(() => {}));
    show("finally", q.finally(() => {}));
    show("resolve", Promise.resolve(q));
    say("same " + (Promise.resolve(q) === q));
    show("all", Promise.all([q]));
    show("race", Promise.race([q]));
    show("allSettled", Promise.allSettled([q]));
    say("await " + (await q));
    say("adopt " + (await new Promise((r) => r(q))));
    say("finally value " + (await resolve.call(Promise, 1).finally(() => q)));
  } catch (e) {
    say("threw " + e.constructor.name + " " + e.message);
  }
  for (let i = 0; i < 6; i++) await 0;
}

function Other(executor) { say("Other constructed"); return new Promise(executor); }
const hookThen = function (a, b) { say("patched then"); return then.call(this, a, b); };

(async () => {
  await use("plain"); await use("plain again");
  P.then = hookThen; await use("then assigned"); P.then = then; await use("then restored");
  P.constructor = Other; await use("constructor assigned"); P.constructor = Promise; await use("constructor restored");
  P.constructor = undefined; await use("constructor undefined"); P.constructor = Promise;
  Promise.resolve = function (v) { say("patched resolve"); return resolve.call(this, v); }; await use("resolve assigned"); Promise.resolve = resolve; await use("resolve restored");

  Object.defineProperty(Promise, Symbol.species, { configurable: true, get() { say("species getter"); return this; } });
  await use("species redefined"); Object.defineProperty(Promise, Symbol.species, species); await use("species restored");
  Object.defineProperty(Promise, Symbol.species, { configurable: true, value: Other });
  await use("species data"); Object.defineProperty(Promise, Symbol.species, species);

  Object.defineProperty(P, "then", { configurable: true, get() { say("then getter"); return then; } });
  await use("then accessor"); Object.defineProperty(P, "then", thenDesc); await use("then data again");
  Object.defineProperty(P, "constructor", { configurable: true, get() { say("ctor getter"); return Promise; } });
  await use("ctor accessor"); Object.defineProperty(P, "constructor", ctor); await use("ctor data again");

  delete P.constructor; await use("ctor deleted"); Object.defineProperty(P, "constructor", ctor); await use("ctor re-added");
  delete P.then; P.extra = 1; Object.defineProperty(P, "then", thenDesc); delete P.extra; await use("then deleted and re-added");
  delete Promise.resolve; Promise.resolve = resolve; await use("resolve re-added");

  const own = resolve.call(Promise, "own"); await use("own before", own);
  own.then = hookThen; await use("own then", own); delete own.then; await use("own deleted", own);
  own.constructor = Other; await use("own constructor", own); delete own.constructor;
  own.x = 1; await use("own unrelated", own);
  const moved = resolve.call(Promise, "moved");
  Object.setPrototypeOf(moved, { __proto__: P, then: hookThen }); await use("setPrototypeOf promise", moved);
  Object.setPrototypeOf(moved, P); await use("prototype back", moved);
  const base = Object.getPrototypeOf(P);
  Object.setPrototypeOf(P, { __proto__: base, marker: 1 }); await use("proto of prototype"); Object.setPrototypeOf(P, base);
  Object.preventExtensions(resolve.call(Promise, 0)); const sealed = Object.freeze(resolve.call(Promise, "frozen")); await use("frozen promise", sealed);

  class Sub extends Promise {}
  await use("subclass", Sub.resolve("sub"));
  Sub.prototype.then = hookThen; await use("subclass then", Sub.resolve("sub2"));

  for (let i = 0; i < 20000; i++) { const o = { i }; resolve.call(Promise, o).then((v) => v); }
  await use("after garbage");
  P.then = hookThen; for (let i = 0; i < 2000; i++) ({ a: i }); await use("patched after garbage"); P.then = then;

  Object.freeze(P); Object.freeze(Promise); await use("frozen intrinsics");
  console.log(log.join("\n"));
})();
