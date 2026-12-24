// for...of over generators, whose steps the VM takes without result objects, and what
// making generators shares between calls.
const log = (...args) => console.log(...args);
function* none() {}
function* one() { yield 1; }
function* three() { yield "a"; yield "b"; return "c"; }

{
  const seen = [];
  for (const v of none()) seen.push(v);
  for (const v of one()) seen.push(v);
  for (const v of three()) seen.push(v);
  log(seen);
}
// yield* hands on the inner iterator's own results, which may read as they like.
{
  const inner = {
    n: 0,
    [Symbol.iterator]() { return this; },
    next() {
      const n = this.n++;
      return { get done() { log("done", n); return n === 2; }, get value() { log("value", n); return n; } };
    },
  };
  function* outer() { yield "before"; const r = yield* inner; yield ["after", r]; yield* three(); }
  for (const v of outer()) log(v);
}
// break, return and throw end the generator, its finally run.
{
  function* closing() { try { yield 1; yield 2; } finally { log("closed"); } }
  for (const v of closing()) { log(v); break; }
  log((() => { for (const v of closing()) return v; })());
  try { for (const v of closing()) throw new Error("body " + v); } catch (e) { log(e.message); }
  function* late() { try { yield 1; return 5; } finally { yield "from finally"; } }
  for (const v of late()) log(v);
  function* failing() { yield 1; throw new TypeError("inside"); }
  const it = failing();
  try { for (const v of it) log(v); } catch (e) { log(e.name, e.message); }
  log(it.next());
}
// The same generator in two loops, by hand in between, and while it runs.
{
  function* count() { for (let i = 0; i < 6; i++) log("sent", yield i); }
  const it = count();
  for (const v of it) { log(v, it.next("hand")); if (v === 2) { log([...it]); } }
  let self;
  function* again() { yield 1; for (const v of self) log(v); }
  self = again();
  try { for (const v of self) log(v); } catch (e) { log(e.name, e.message); }
  log(self.next());
}
// Nested, and a generator that loops over itself deeper.
{
  function* walk(tree) { if (!Array.isArray(tree)) { yield tree; return; } for (const t of tree) for (const v of walk(t)) yield v; }
  log([...walk([1, [2, [3, [4]], 5], [[[6]]]])]);
  let sum = 0;
  for (const a of three()) for (const b of three()) for (const c of walk([1, [2]])) sum += c;
  log(sum);
}
// Setters on Object.prototype see nothing; a patched next does.
{
  const heard = [];
  const descriptor = (name) => ({ __proto__: null, configurable: true, set(v) { heard.push([name, v]); } });
  for (const name of ["value", "done"]) Object.defineProperty(Object.prototype, name, descriptor(name));
  const it = three();
  const steps = [it.next(), it.next(), it.next(), it.next()];
  for (const v of three()) heard.push(v);
  delete Object.prototype.value;
  delete Object.prototype.done;
  log(steps, heard);

  const own = three();
  own.next = function () { return { value: "own", done: (this.count = (this.count ?? 0) + 1) > 2 }; };
  for (const v of own) log(v);
  const shared = Object.getPrototypeOf(three.prototype);
  const { next } = shared;
  let turns = 0;
  for (const v of three()) {
    log(v);
    if (turns++ === 0) shared.next = function () { const r = next.call(this); log("patched", r); return r; };
  }
  shared.next = next;
  for (const v of three()) log(v);
}
// `prototype` as each call finds it, and two functions made alike.
{
  function* p() { yield 1; }
  const first = p.prototype;
  const proto = { tag: "new" };
  log(Object.getPrototypeOf(p()) === first);
  p.prototype = proto;
  log(Object.getPrototypeOf(p()) === proto, p().tag);
  p.prototype = null;
  log(Object.getPrototypeOf(p()) === Object.getPrototypeOf(first));
  p.prototype = [7];
  log(p()[0]);
  const made = [1, 2].map((n) => function* () { yield n; });
  log(made.map((f) => Object.getPrototypeOf(f()) === f.prototype), made.map((f) => [...f()]));
  const named = made[1];
  named.extra = 1;
  log(Object.getPrototypeOf(named()) === named.prototype);
  function* defaults(a, b = a + 1, ...rest) { yield [a, b, rest]; }
  log([...defaults(1)], [...defaults(1, 5, 6, 7)]);
}
// What a trace shows of a generator a loop runs.
{
  const where = (e) => e.stack.split("\n").slice(0, 4).map((l) => l.replace(/\(?[^ (]*[\\/]/g, "("));
  function* thrower() { yield 1; throw new Error("at two"); }
  function looper() {
    for (const v of thrower()) {
      log(v);
    }
  }
  try { looper(); } catch (e) { log(where(e)); }
  function* delegating() { yield* thrower(); }
  try { for (const v of delegating()) log(v); } catch (e) { log(where(e).slice(0, 3)); }
}
// Many, with objects made in between: stacks are used again.
{
  function* pair(a, b) { const kept = { a, b }; yield kept.a; yield kept.b; }
  let sum = 0;
  const open = [];
  for (let i = 0; i < 200000; i++) {
    const it = pair(i, 1);
    if (i % 1000 === 0) { it.next(); open.push(it); }
    else if (i % 3 === 0) for (const v of it) { sum += v; break; }
    else for (const v of it) sum += v;
  }
  for (const it of open) for (const v of it) sum += v;
  log(sum);
}
