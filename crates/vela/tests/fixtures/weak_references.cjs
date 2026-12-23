// Run with --expose-gc. What dies is read in functions of their own, so that no frame
// holds it, and callbacks of one collection are sorted: Node's order varies.
const { inspect } = require('util');
const log = (...values) => console.log(...values);
const turn = () => new Promise((resolve) => setImmediate(resolve));
const collected = async () => { await turn(); gc(); await turn(); await turn(); };
const alive = (ref) => ref.deref() !== undefined;
const refs = (n, make) => Array.from({ length: n }, (_, i) => new WeakRef(make(i)));
const count = (list) => list.reduce((n, ref) => n + (alive(ref) ? 1 : 0), 0);
// Calls `make` in a frame that is gone afterwards.
const apart = (make) => [1].map(() => { make(); })[1];
const calls = [];
const flush = (label) => { log(label, calls.sort().join(' ')); calls.length = 0; };

const tests = {
  async refs() {
    const strong = [{}, [], () => tests, function f() { return strong; }, new Map(), new Uint8Array(4), Buffer.alloc(3), /x/, Promise.resolve(1)];
    const held = strong.map((value) => new WeakRef(value));
    const lost = [refs(50, (i) => ({ i })), refs(50, (i) => [i]), refs(50, (i) => () => i), refs(50, () => new Map([[1, {}]])),
      refs(50, (i) => new Uint8Array(i)), refs(50, (i) => (async () => i)())];
    await collected();
    log('held', count(held), strong.length, held[0].deref() === strong[0]);
    log('lost', lost.map((list) => count(list) < 5));
  },
  async jobs() {
    const ref = (() => new WeakRef({}))();
    gc();
    log('same job', alive(ref));
    await null;
    gc();
    log('after a microtask', alive(ref));
    process.nextTick(() => gc());
    await null;
    log('still', alive(ref));
  },
  async maps() {
    const map = new WeakMap(), set = new WeakSet(), key = {}, symbol = Symbol('key');
    const values = (() => { const value = { key }; map.set(key, value); return [new WeakRef(value)]; })();
    map.set(symbol, 1).set(tests, 'function table');
    set.add(key).add(symbol);
    const lost = refs(100, (i) => { const k = { i }; map.set(k, { k }); set.add(k); return k; });
    const lostValues = refs(100, (i) => { const v = { i }; map.set({}, v); return v; });
    await collected();
    log('value of a live key', count(values), map.get(key).key === key, map.get(symbol), map.get(tests), set.has(key), set.has(symbol));
    log('dead keys', count(lost) < 5, count(lostValues) < 5);
    map.set(key, 2);
    await collected();
    log('replaced value', count(values));
    log(inspect(set, { showHidden: true }).includes('{ }') || inspect(set, { showHidden: true }).includes('{}'));
  },
  async chains() {
    const map = new WeakMap(), other = new WeakMap(), box = { head: {} };
    const ends = (() => {
      let at = box.head;
      for (let i = 0; i < 2000; i++) { const next = { i }; (i % 2 ? map : other).set(at, next); at = next; }
      return [new WeakRef(at)];
    })();
    await collected();
    log('chain', count(ends), (() => { let at = box.head, n = 0; while (at !== undefined) { at = map.get(at) ?? other.get(at); n++; } return n; })());
    box.head = null;
    await collected();
    log('chain without its head', count(ends));
    // A map reachable only through its own key's value, and maps in maps.
    const outer = new WeakMap(), key = {};
    (() => { const inner = new WeakMap(); outer.set(key, inner); const k = {}; inner.set(key, k); inner.set(k, 'deep'); })();
    await collected();
    log('nested', (() => { const inner = outer.get(key); return inner.get(inner.get(key)); })());
  },
  async registries() {
    const registry = new FinalizationRegistry((held) => calls.push(held));
    const kept = { token: {}, target: {} };
    registry.register(kept.target, 'kept', kept.token);
    apart(() => { for (let i = 0; i < 40; i++) registry.register({ i }, 'r' + i % 10); });
    apart(() => { registry.register({}, 'unregistered', kept.token); });
    log('unregister', registry.unregister(kept.token), registry.unregister(kept.token));
    await collected();
    log('called', calls.length > 35, new Set(calls).size, calls.includes('unregistered'));
    calls.length = 0;
    kept.target = null;
    await collected();
    flush('unregistered');
    // One target twice, the target as its own token, and a held value that lives.
    const held = refs(1, () => { const value = {}; registry.register(kept, value); return value; });
    apart(() => { const target = {}; registry.register(target, 1, target); registry.register(target, 2, target); });
    await collected();
    flush('twice');
    log('held value', count(held));
    // Places are used again.
    for (let round = 0; round < 5; round++) {
      apart(() => { for (let i = 0; i < 20; i++) registry.register({}, i, kept.token); });
      await collected();
    }
    log('again', calls.length > 95, registry.unregister(kept.token));
    calls.length = 0;
  },
  async order() {
    const registry = new FinalizationRegistry((held) => {
      log('callback', held);
      queueMicrotask(() => log('microtask', held));
      process.nextTick(() => log('tick', held));
    });
    apart(() => registry.register({}, 'x'));
    await turn();
    gc();
    log('collected');
    await turn();
    await turn();
    const throws = new FinalizationRegistry((held) => { throw new Error('from ' + held); });
    process.once('uncaughtException', (error) => log('uncaught', error.message));
    apart(() => throws.register({}, 'a callback'));
    await collected();
  },
  async buffers() {
    // The pool's buffers are in a WeakSet of what cannot be transferred.
    const before = process.memoryUsage().rss;
    for (let i = 0; i < 40; i++) { for (let j = 0; j < 500; j++) Buffer.allocUnsafe(16384).fill(1); await turn(); }
    log('buffers freed', process.memoryUsage().rss - before < 150e6);
  },
  async signals() {
    const { EventEmitter } = require('events');
    const source = new AbortController();
    const made = refs(50, () => AbortSignal.any([source.signal]));
    const timed = refs(50, () => AbortSignal.timeout(1e6));
    await collected();
    log('signals', count(made) < 5, count(timed) < 5, new EventEmitter().listenerCount('x'));
    let heard = 0;
    (() => { AbortSignal.any([source.signal]).addEventListener('abort', () => heard++); })();
    await collected();
    source.abort();
    log('heard', heard);
  },
  async exits() {
    const registry = globalThis.registry = new FinalizationRegistry((held) => {
      log('at the end', held);
      setTimeout(() => log('a timer of it'), 1);
    });
    apart(() => registry.register({}, 'z'));
    process.on('beforeExit', () => log('beforeExit'));
    process.on('exit', () => log('exit'));
    setTimeout(() => { gc(); log('last'); }, 2);
  },
};
(async () => { for (const name in tests) { log('-- ' + name); await tests[name](); await turn(); } })();
