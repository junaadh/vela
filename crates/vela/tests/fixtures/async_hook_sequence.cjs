// Everything async_hooks is told of the promises of each program below, in order, and what
// executionAsyncId and triggerAsyncId are at points inside it.
const { createHook, executionAsyncId, triggerAsyncId } = require('node:async_hooks');

const log = [];
const names = new Map();
const name = (id) => names.get(id) ?? 'outer';
const hook = createHook({
  init(id, type, trigger) {
    if (type !== 'PROMISE') return;
    names.set(id, 'p' + names.size);
    log.push('init ' + name(id) + '<' + name(trigger));
  },
  before(id) {
    if (names.has(id)) {
      log.push('before ' + name(id) + (executionAsyncId() === id ? '' : ' in ' + name(executionAsyncId())));
    }
  },
  after(id) { if (names.has(id)) log.push('after ' + name(id)); },
  promiseResolve(id) { if (names.has(id)) log.push('resolve ' + name(id)); },
});
const at = (point) => log.push('[' + point + ' ' + name(executionAsyncId()) + '/' + name(triggerAsyncId()) + ']');
const thenable = (value) => ({ then(resolve) { at('then'); resolve(value); } });
const failing = { then(resolve, reject) { reject(new Error('no')); } };

async function value() { at('body'); return 1; }
async function nothing() {}
async function throws() { throw new Error('no'); }
async function awaits(x) { at('before await'); const got = await x; at('after await'); return got; }
async function* numbers() { at('in generator'); yield 1; at('resumed'); yield 2; }

const cases = {
  'await a value': () => awaits(1),
  'await a resolved promise': () => awaits(Promise.resolve(1)),
  'await a pending promise': () => {
    let settle;
    const done = awaits(new Promise((resolve) => { settle = resolve; }));
    settle(1);
    return done;
  },
  'await a rejected promise': async () => { try { await Promise.reject(new Error('no')); } catch { at('caught'); } },
  'await a thenable': () => awaits(thenable(1)),
  'await a failing thenable': async () => { try { await failing; } catch { at('caught'); } },
  'await an async function': () => awaits(value()),
  'two awaits': async () => { await 1; at('between'); await 2; at('end'); },
  'return a value': () => value(),
  'return nothing': () => nothing(),
  'return a promise': async () => Promise.resolve(1),
  'return a pending promise': async () => new Promise((resolve) => setImmediate(resolve)),
  'return a thenable': async () => thenable(1),
  'return an async call': async () => value(),
  'return after await': () => awaits(Promise.resolve(2)),
  'return await': async () => await value(),
  'throw': () => throws().catch(() => at('catch')),
  'throw after await': () => (async () => { await 1; throw new Error('no'); })().catch(() => at('catch')),
  'nested': async () => { await (async () => { await (async () => { await null; })(); })(); at('out'); },
  'then': () => Promise.resolve(1).then(() => at('first')).then(() => at('second')),
  'then of no handlers': () => Promise.resolve(1).then().then(null, null),
  'then returning a promise': () => Promise.resolve(1).then(() => Promise.resolve(2)),
  'then returning a thenable': () => Promise.resolve(1).then(() => thenable(2)),
  'then throwing': () => Promise.resolve(1).then(() => { throw new Error('no'); }).catch(() => at('catch')),
  'catch': () => Promise.reject(new Error('no')).catch(() => at('catch')),
  'finally': () => Promise.resolve(1).finally(() => at('finally')),
  'finally returning a promise': () => Promise.reject(new Error('no')).finally(() => Promise.resolve(2)).catch(() => {}),
  'new Promise resolved with a promise': () => new Promise((resolve) => resolve(Promise.resolve(1))),
  'new Promise resolved with a thenable': () => new Promise((resolve) => resolve(thenable(1))),
  'Promise.resolve of a thenable': () => Promise.resolve(thenable(1)),
  'all': () => Promise.all([1, Promise.resolve(2), value()]),
  'allSettled': () => Promise.allSettled([1, throws()]),
  'race': () => Promise.race([value(), 2]),
  'any': () => Promise.any([throws(), value()]),
  'for await of an array': async () => { for await (const x of [1, Promise.resolve(2)]) at('item ' + x); },
  'for await of a generator': async () => { for await (const x of numbers()) at('item ' + x); },
  'for await left early': async () => { for await (const x of numbers()) { at('item ' + x); break; } },
  'generator by hand': async () => {
    const it = numbers();
    at('made');
    await it.next();
    await it.next();
    await it.next();
    await it.next();
  },
  'generator nexts at once': () => { const it = numbers(); return Promise.all([it.next(), it.next(), it.next()]); },
  'generator yields a promise': async () => {
    async function* g() { yield Promise.resolve(1); yield thenable(2); }
    for await (const x of g()) at('item ' + x);
  },
  'generator returns': async () => {
    async function* plain() { return 1; }
    async function* promised() { return Promise.resolve(2); }
    async function* empty() {}
    await plain().next();
    await promised().next();
    await empty().next();
  },
  'generator awaits and throws': async () => {
    async function* g() { await 1; at('awaited'); throw new Error('no'); }
    try { await g().next(); } catch { at('caught'); }
  },
  'generator return and throw': async () => {
    const a = numbers();
    await a.return(1);
    const b = numbers();
    await b.next();
    await b.return(Promise.resolve(2));
    const c = numbers();
    await c.next();
    try { await c.throw(new Error('no')); } catch { at('caught'); }
    await c.next();
  },
  'subclass then': () => {
    class Mine extends Promise {}
    return Mine.resolve(1).then(() => at('first')).finally(() => at('second'));
  },
  'subclass await': () => {
    class Mine extends Promise {}
    return awaits(Mine.resolve(1));
  },
  'try and withResolvers': () => {
    const { promise, resolve } = Promise.withResolvers();
    Promise.try(() => promise).then(() => at('then'));
    resolve(1);
  },
  'async methods and arrows': async () => {
    const o = { async one() { at('one'); await null; at('one after'); return 2; } };
    class C { async two() { return await o.one(); } }
    await new C().two();
    at('end');
  },
  'await in a loop with try': async () => {
    for (let i = 0; i < 3; i++) {
      try { await (i % 2 ? Promise.reject(i) : i); } catch { at('caught'); } finally { await null; }
    }
  },
  'generator over a sync iterator that rejects': async () => {
    try { for await (const x of [Promise.reject(new Error('no'))]) at('item'); } catch { at('caught'); }
  },
  'async dispose': async () => { const it = numbers(); await it.next(); await it[Symbol.asyncDispose](); },
  'yield star': async () => {
    async function* g() { yield* numbers(); yield* [3]; }
    for await (const x of g()) at('item ' + x);
  },
};

const run = Object.entries(cases);
function step(i) {
  if (i === run.length) return;
  const [title, program] = run[i];
  names.clear();
  log.length = 0;
  hook.enable();
  at('start');
  program();
  at('started');
  setImmediate(() => setImmediate(() => {
    hook.disable();
    console.log('== ' + title);
    console.log(log.join('\n'));
    step(i + 1);
  }));
}
setImmediate(step, 0);
