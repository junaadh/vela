// What structuredClone must still refuse now that class instances are walked natively.
// Synchronous; compare with clone_marks.node.txt (Node v26.12.1).
'use strict';
const { markAsUncloneable } = require('node:worker_threads');
const out = (label, f) => {
  try { console.log(label, JSON.stringify(f())); }
  catch (e) { console.log(label, 'throws', e.name, e.message); }
};
class P { a = 1; }
class Q { constructor() { this.a = 1; } }
out('message event', () => structuredClone([new MessageEvent('m')]));
out('close event', () => structuredClone([new CloseEvent('close')]));
out('disposable stack', () => structuredClone([new DisposableStack()]));
out('weakref', () => structuredClone([new WeakRef({})]));
out('unmarked before', () => structuredClone([new Q(), new P()]));
const m = new Q(); markAsUncloneable(m);
out('marked instance', () => structuredClone({ m }));
const p = { p: 1 }; markAsUncloneable(p);
out('marked plain', () => structuredClone([p]));
const a = [1]; markAsUncloneable(a);
out('marked array', () => structuredClone(a));
out('unmarked after', () => structuredClone([new Q()]));
