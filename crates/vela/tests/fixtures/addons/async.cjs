// Async contexts, callback scopes, async work and thread-safe functions, as async_hooks and
// AsyncLocalStorage see them. async.txt is what Node 26 prints.
'use strict';
const { AsyncLocalStorage, AsyncResource, createHook, executionAsyncId, executionAsyncResource, triggerAsyncId } = require('node:async_hooks');
const { init, destroy, make, scoped, mismatch, work, threadsafe } = require('./async.node');

const lines = [];
const names = new Map([[0, 'none'], [1, 'main']]);
const nameOf = (id) => names.get(id) ?? 'other';
const storage = new AsyncLocalStorage();
const here = () => `${nameOf(executionAsyncId())} by ${nameOf(triggerAsyncId())} store=${storage.getStore()}`;
const attempt = (run) => {
  try { return run(); } catch (error) { return `throws ${error?.name ?? error}: ${error?.message}`; }
};
const log = (name, value) => lines.push(`${name}: ${value}`);

// Before any hook: ids move all the same.
const quiet = init(undefined, 'Quiet');
log('no hooks', make(quiet, {}, () => executionAsyncId() > 1 && triggerAsyncId() === 1));
log('after it', here());

const hook = createHook({
  init(id, type, trigger, resource) {
    if (!/^[A-Z][a-z]+\d?$/.test(type) || ['Immediate', 'Timeout'].includes(type)) return;
    names.set(id, type);
    log('init', `${type} by ${nameOf(trigger)} ${JSON.stringify(resource)}`);
  },
  before(id) { if (names.has(id)) log('before', nameOf(id)); },
  after(id) { if (names.has(id)) log('after', nameOf(id)); },
  destroy(id) { if (names.has(id)) log('destroy', nameOf(id)); },
}).enable();

// napi_make_callback.
const resource = { mine: true };
const first = storage.run('made in', () => init(resource, 'First'));
const receiver = { name: 'receiver' };
log('make', make(first, receiver, function (a, b) { return `${this.name} ${a} ${b} ${here()} ${executionAsyncResource() === resource}`; }, 1, 'two'));
log('back', here());
log('in a store', storage.run('outer', () => `${make(first, receiver, here)} then ${here()}`));
log('no context', storage.run('outer', () => `${make(-1, receiver, () => `${executionAsyncId()} ${triggerAsyncId()} ${storage.getStore()} ${executionAsyncResource() === receiver}`)} then ${here()}`));
log('primitive receiver', make(first, 5, function () { 'use strict'; return typeof this; }));
log('undefined receiver', attempt(() => make(first, undefined, () => 1)));
log('no function', make(first, receiver, {}));
log('throws', attempt(() => make(first, receiver, () => { throw new TypeError('inside'); })));
log('after the throw', here());
const second = make(first, receiver, () => init(undefined, 'Second'));
log('nested', make(first, receiver, () => `${make(second, receiver, here)} in ${here()}`));
log('enterWith inside', `${make(first, receiver, () => { storage.enterWith('entered'); return here(); })} then ${here()}`);
let order = [];
make(first, receiver, () => { process.nextTick(() => order.push('tick')); Promise.resolve().then(() => order.push('job')); });
log('ticks wait for the outermost', order.length);
log('resource converted', init('text', 'Third') >= 0);
log('name converted', init(undefined, { toString: () => 'Fourth' }) >= 0);
log('name refused', attempt(() => init(undefined, Symbol('no'))));
log('resource refused', attempt(() => init(null, 'Fifth')));

// Callback scopes.
log('close with none open', mismatch());
storage.run('outer', () => {
  log('scope', scoped(first, () => `${here()} ${executionAsyncResource() === resource}`));
  log('after the scope', here());
  log('scope in a scope', scoped(first, () => `${scoped(second, here)} in ${here()}`));
  log('scope that throws', attempt(() => scoped(first, () => { throw new RangeError('in the scope'); })));
  log('after it threw', here());
});
log('destroy', `${destroy(first)} ${destroy(second)}`);

// Async work and thread-safe functions, one after the other.
const next = (run) => new Promise((resolve) => setImmediate(() => { run(resolve); }));
(async () => {
  await next((done) => storage.run('worker', () => log('work', work({ job: 1 }, 'Worked', () => {
    log('complete', here());
    process.nextTick(() => log('tick after complete', storage.getStore()));
    setTimeout(done, 5);
  }))));
  await next((done) => storage.run('caller', () => log('thread-safe', threadsafe(undefined, 'Called', () => log('called', here()), () => {
    log('finalized', here());
    setTimeout(done, 5);
  }))));
  log('work with no name', attempt(() => work(undefined, Symbol('no'), () => {})));
  await next((done) => {
    process.once('uncaughtException', (error) => { log('uncaught', `${error.message} ${here()}`); setTimeout(done, 5); });
    work(undefined, 'Failing', () => { throw new Error('from complete'); });
  });
  await next((done) => {
    process.once('warning', (warning) => { log('warning', `${warning.name} ${warning.code} ${warning.message}`); setTimeout(done, 5); });
    let calls = 0;
    threadsafe(undefined, 'Warning', () => { if (++calls === 1) throw new Error('from a call'); }, () => {});
  });
  // The ids of a timer that threw are current for the listeners too.
  await next((done) => {
    let id;
    const start = () => { id = executionAsyncId(); throw new Error('from a timer'); };
    process.once('uncaughtException', (error) => { log('uncaught', `${error.message} ${id !== 0 && id === executionAsyncId()}`); setTimeout(done, 5); });
    setTimeout(start, 1);
  });
  hook.disable();
  console.log(lines.join('\n'));
})();
