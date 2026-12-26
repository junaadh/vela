// Promise hooks and async_hooks, with one hook of a kind and with two: what each is told, once
// per promise, for promises made by then, the combinators and new Promise.
const v8 = require('node:v8');
const asyncHooks = require('node:async_hooks');

const log = [];
const names = new Map();
function name(promise) {
  if (promise === undefined) return '-';
  if (!names.has(promise)) names.set(promise, 'p' + names.size);
  return names.get(promise);
}
function show(title) {
  console.log(title, log.join(' '));
  log.length = 0;
  names.clear();
}
const tick = () => new Promise((done) => setImmediate(done));

function work() {
  const first = new Promise((resolve) => resolve(1));
  const second = first.then((x) => x + 1);
  const failed = second.then(() => { throw new Error('no'); });
  failed.catch(() => {});
  Promise.all([first, second]);
  Promise.race([second, failed]).catch(() => {});
  Promise.allSettled([failed]);
  new Promise(() => {}).then();
}

// Of a reaction, Node says `settled` inside before/after and Vela after it, so a hook here
// hears of the one or of the other.
function collect(tag, settled) {
  const hook = { init(promise, parent) { log.push(tag + 'i:' + name(promise) + '<' + name(parent)); } };
  if (settled) {
    hook.settled = (promise) => { log.push(tag + 's:' + name(promise)); };
  } else {
    hook.before = (promise) => { log.push(tag + 'b:' + name(promise)); };
    hook.after = (promise) => { log.push(tag + 'a:' + name(promise)); };
  }
  return hook;
}

function ids(tag, settled) {
  const known = new Map();
  const id = (asyncId) => {
    if (!known.has(asyncId)) known.set(asyncId, 'n' + known.size);
    return known.get(asyncId);
  };
  const hook = {
    init(asyncId, type, triggerAsyncId) {
      if (type === 'PROMISE') log.push(tag + 'i:' + id(asyncId) + '<' + (known.get(triggerAsyncId) ?? 'outer'));
    },
  };
  if (settled) {
    hook.promiseResolve = (asyncId) => { if (known.has(asyncId)) log.push(tag + 's:' + id(asyncId)); };
  } else {
    hook.before = (asyncId) => {
      if (known.has(asyncId)) {
        log.push(tag + 'b:' + id(asyncId) + (asyncHooks.executionAsyncId() === asyncId ? '' : '?') +
          ':' + (known.get(asyncHooks.triggerAsyncId()) ?? 'outer'));
      }
    };
    hook.after = (asyncId) => { if (known.has(asyncId)) log.push(tag + 'a:' + id(asyncId)); };
  }
  return asyncHooks.createHook(hook);
}

// What the hooks are told of the promises `work` makes, and of their reactions.
function run(title, then) {
  setImmediate(() => {
    log.length = 0;
    names.clear();
    work();
    setImmediate(() => {
      console.log(title, log.join(' '));
      then();
    });
  });
}

function round(settled, then) {
  const tag = settled ? 'settled, ' : '';
  const one = v8.promiseHooks.createHook(collect('', settled));
  run(tag + 'one v8 hook:', () => {
    const two = v8.promiseHooks.createHook(collect('2', settled));
    run(tag + 'two v8 hooks:', () => {
      one();
      two();
      const first = ids('', settled);
      first.enable();
      run(tag + 'one async hook:', () => {
        const second = ids('2', settled);
        second.enable();
        run(tag + 'two async hooks:', () => {
          first.disable();
          second.disable();
          then();
        });
      });
    });
  });
}

async function rest() {
  // A promise made before the hooks: nothing is said of it when it settles.
  let settle;
  const early = new Promise((resolve) => { settle = resolve; });
  const stop = v8.promiseHooks.createHook(collect('', true));
  log.length = 0;
  names.clear();
  settle(early === 0);
  stop();
  show('made before:');

  // A hook that throws is an uncaught exception, and the others are still told.
  process.on('uncaughtException', (error) => log.push('uncaught:' + error.message));
  const throwing = v8.promiseHooks.onInit(() => { throw new Error('alone'); });
  new Promise(() => {});
  throwing();
  await tick();
  show('throws alone:');
  const stops = [
    v8.promiseHooks.onSettled(() => { throw new Error('first'); }),
    v8.promiseHooks.onSettled(() => log.push('second')),
  ];
  new Promise((resolve) => resolve());
  for (const off of stops) off();
  await tick();
  show('throws first:');
}

round(false, () => round(true, () => rest()));
