// Promise.withResolvers: what it returns, on which class, and how its functions behave.
const vm = require('node:vm'), { createHook, executionAsyncId } = require('node:async_hooks');
const attempt = (f) => { try { return f(); } catch (error) { return error.name + ': ' + error.message; } };
const made = Promise.withResolvers();
console.log(made, Object.getOwnPropertyDescriptors(made), Object.getPrototypeOf(made) === Object.prototype);
console.log(made.resolve.name === '', made.resolve.length, made.reject.length, 'prototype' in made.resolve, attempt(() => new made.resolve()));
made.extra = 1;
console.log(Object.keys(made), Object.keys(Promise.withResolvers()));
class Mine extends Promise {}
const mine = Mine.withResolvers();
console.log(mine.promise instanceof Mine, mine.promise.constructor.name);
for (const target of [undefined, {}, 1, () => {}]) console.log(attempt(() => Promise.withResolvers.call(target)));
const calls = [];
function Other(executor) { calls.push(typeof executor); executor((v) => calls.push(v), () => {}); }
Promise.withResolvers.call(Other).resolve('other');
console.log(calls);

const inside = vm.runInNewContext('const r = Promise.withResolvers(); r.resolve(3); [r, r.promise instanceof Promise, r.resolve instanceof Function]');
console.log(inside[1], inside[2], Object.keys(inside[0]));

(async () => {
  const twice = Promise.withResolvers();
  console.log(twice.resolve(1), twice.resolve(2), twice.reject(new Error('late')), await twice.promise);
  const no = Promise.withResolvers();
  no.reject(new RangeError('no'));
  no.resolve(1);
  console.log(await no.promise.catch((error) => error.message));
  const self = Promise.withResolvers();
  self.resolve(self.promise);
  console.log(await self.promise.catch((error) => error.name + ': ' + error.message));
  const order = [];
  const then = Promise.withResolvers(), other = Promise.withResolvers();
  then.resolve({ then(done) { order.push('then'); done('thenable'); } });
  then.promise.then((v) => order.push(v));
  other.resolve(Promise.resolve('promise'));
  other.promise.then((v) => order.push(v));
  Promise.resolve().then(() => order.push('tick 1')).then(() => order.push('tick 2')).then(() => order.push('tick 3'));
  await new Promise((done) => setTimeout(done, 5));
  console.log(order);

  let inits = 0;
  const hook = createHook({ init(id, type) { if (type === 'PROMISE') inits++; } }).enable();
  const hooked = Promise.withResolvers();
  hooked.resolve('hooked');
  const seen = inits;
  hook.disable();
  console.log(seen, await hooked.promise);

  const { withResolvers } = Promise;
  let sum = 0;
  for (let i = 0; i < 50000; i++) {
    const { promise, resolve, reject } = withResolvers.call(Promise);
    (i % 7 ? resolve : reject)(i);
    if (i % 1000 === 0) sum += await promise.catch((v) => -v);
    else promise.catch(() => {});
  }
  console.log(sum);
  process.on('unhandledRejection', (reason, promise) => console.log('unhandled', reason.message, promise === last.promise));
  const last = Promise.withResolvers();
  last.reject(new Error('last'));
})();
