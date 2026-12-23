// Run with --expose-gc. What dies is made in functions of their own.
const addon = require('./life.node');
const log = (...values) => require('fs').writeSync(1, values.join(' ') + '\n');
const turn = () => new Promise((resolve) => setImmediate(resolve));
const apart = (make) => [1].map(() => { make(); })[1];
const collected = async () => { await turn(); gc(); await turn(); await turn(); };
const shown = (value) => (typeof value === 'object' && value !== null ? JSON.stringify(value) : String(value));
const how = process.argv[2];

const tests = {
  async counts() {
    const object = { name: 'kept' };
    const ref = addon.reference(object, 1);
    log(addon.ref(ref), addon.unref(ref), addon.unref(ref), addon.unref(ref), addon.ref(ref), addon.unref(ref));
    log(shown(addon.get(ref)), addon.get(ref) === object, addon.del(ref));
    for (const value of [1, 'text', true, null, undefined, 5n]) log(shown(value), addon.reference(value, 0), addon.reference(value, 1));
    const symbol = Symbol('s');
    const named = addon.reference(symbol, 0);
    log(addon.get(named) === symbol, addon.del(named));
  },
  async weak() {
    const refs = {};
    const kept = () => {};
    refs.function = addon.reference(kept, 0);
    apart(() => { refs.dead = addon.reference({}, 0); refs.strong = addon.reference({ strong: 1 }, 2); refs.array = addon.reference([], 0); });
    await collected();
    log('dead', addon.get(refs.dead), addon.ref(refs.dead), addon.unref(refs.dead), addon.get(refs.array));
    log('alive', addon.get(refs.function) === kept, apart(() => { log(shown(addon.get(refs.strong))); }) === undefined);
    addon.unref(refs.strong); addon.unref(refs.strong);
    await collected();
    log('let go', addon.get(refs.strong));
    const again = addon.reference(kept, 0);
    addon.ref(again);
    await collected();
    log('taken up', addon.get(again) === kept);
    for (const name in refs) addon.del(refs[name]);
    addon.del(again);
  },
  async finalizers() {
    const box = {};
    apart(() => { addon.wrap({}, 'plain', false); });
    await collected();
    apart(() => { addon.addFinalizer({}, 'added', false); });
    await collected();
    apart(() => { addon.external('ext'); });
    await collected();
    apart(() => { box.ref = addon.wrap({}, 'with a reference', true); });
    await collected();
    log(addon.get(box.ref), addon.del(box.ref));
    apart(() => { box.ref = addon.wrap({}, 'never: its reference is deleted', true); addon.del(box.ref); });
    apart(() => { box.ref = addon.addFinalizer({}, 'never either', true); addon.del(box.ref); });
    apart(() => { const o = {}; addon.wrap(o, 'removed', false); log(addon.removeWrap(o), addon.removeWrap(o)); });
    await collected();
    box.object = {};
    log(addon.wrap(box.object, 'one', false), addon.wrap(box.object, 'two', false), addon.wrap(1, 'three', false));
    box.object = null;
    await collected();
  },
  async when() {
    const order = (label) => { log('called with', label); process.nextTick(() => log('tick')); queueMicrotask(() => log('microtask')); };
    apart(() => { addon.wrap({}, 'calls JavaScript', false, order); });
    await turn();
    setImmediate(() => log('immediate'));
    gc();
    log('collected');
    queueMicrotask(() => log('earlier microtask'));
    await turn();
    await turn();
    process.once('uncaughtException', (error) => log('uncaught', error.message));
    apart(() => { addon.wrap({}, 'throws', false, (label) => { throw new Error('from ' + label); }); });
    await collected();
  },
  async end() {
    globalThis.kept = [{}, {}, {}];
    addon.hook('first');
    addon.wrap(kept[0], 'kept one', false);
    addon.instance('replaced');
    addon.instance('state');
    addon.addFinalizer(kept[1], 'kept two', false, () => log('JavaScript at the end'));
    addon.hook('second');
    globalThis.external = addon.external('kept three');
    process.on('exit', (code) => log('exit', code));
    if (how === 'exit') process.exit(3);
    if (how === 'throw') throw new Error('the end');
  },
};
(async () => { for (const name in tests) { if (how && name !== 'end') continue; log('-- ' + name); await tests[name](); await turn(); } })();
