// finally passes on whatever the promise settled with, `true` as any other value: without
// promise hooks, then with them on; and the reactions after a timerified async function's.
const { createHook } = require('node:async_hooks');
const { performance } = require('node:perf_hooks');

const values = [true, false, undefined, null, 0, 'true', {}];

async function round(title) {
  for (const value of values) {
    const seen = [];
    await Promise.resolve(value).finally(() => seen.push('done')).then((got) => seen.push('then', got));
    await Promise.reject(value).finally(() => seen.push('done')).catch((got) => seen.push('catch', got));
    await (async () => value)().finally(() => Promise.resolve(true)).then((got) => seen.push('after', got));
    console.log(title, value, JSON.stringify(seen), seen.length);
  }
  const timerified = performance.timerify(async function yes() { await null; return true; });
  const result = timerified();
  console.log(title, result instanceof Promise);
  await result.then((got) => console.log(title, 'got', got)).then(() => console.log(title, 'and after'));
  console.log(title, await timerified().finally(() => {}));
}

(async () => {
  await round('plain');
  const hook = createHook({ init() {}, before() {}, after() {}, promiseResolve() {} }).enable();
  await round('hooked');
  hook.disable();
})();
