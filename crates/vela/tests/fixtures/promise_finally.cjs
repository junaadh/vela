// Promise.prototype.finally: order by microtask, patched promises, rejections, traces.
'use strict';
const log = []; const L = (...a) => log.push(a.map(String).join(' '));
const ticks = (name, p, n = 12) => { let i = 0; const step = () => { if (i++ < n) { L(name, i); return Promise.resolve().then(step); } }; let done = false; p.then((v) => L(name, 'ok', v), (e) => L(name, 'no', e)); return Promise.resolve().then(step); };
const th = { then(r) { L('then called'); r('t'); } };
class Sub extends Promise {}
process.on('unhandledRejection', (e) => L('unhandled', e));
(async () => {
  await ticks('value', Promise.resolve(1).finally(() => 5)); await ticks('undefined', Promise.resolve(1).finally(() => {}));
  await ticks('rejected', Promise.reject('r').finally(() => 5)); await ticks('throws', Promise.resolve(1).finally(() => { throw 'x'; }));
  await ticks('promise', Promise.resolve(1).finally(() => Promise.resolve(9))); await ticks('rej promise', Promise.resolve(1).finally(() => Promise.reject('q')));
  await ticks('pending', Promise.resolve(1).finally(() => new Promise((r) => setImmediate(r, 2)))); await ticks('thenable', Promise.resolve(1).finally(() => th));
  await ticks('sub result', Promise.resolve(1).finally(() => Sub.resolve(3))); await ticks('sub', Sub.resolve(1).finally(() => 3)); await ticks('object', Promise.resolve({ toString: () => 'obj' }).finally(() => ({ a: 1 })));
  await ticks('not callable', Promise.resolve(1).finally(7)); await ticks('late', new Promise((r) => setImmediate(r, 'l')).finally(() => 0));
  L((Sub.resolve(1).finally(() => {})) instanceof Sub, Promise.prototype.finally.length, Promise.prototype.finally.name);
  await new Promise((r) => Promise.resolve(1).finally(function (...a) { L('this', this, a.length, arguments.length); r(); }));
  Promise.reject('u1').finally(() => {}); Promise.resolve().finally(() => Promise.reject('u2')); Promise.resolve().finally(() => { throw 'u3'; });
  await new Promise((r) => setTimeout(r, 5));
  try { await Promise.resolve(1).finally(() => { throw new Error('deep'); }); } catch (e) { L(e.stack.replace(/\(?\/.*\//g, '')); }
  try { await Promise.reject(new Error('orig')).finally(() => {}); } catch (e) { L(e.message); }
  for (const bad of [undefined, 1, {}, null]) try { Promise.prototype.finally.call(bad, () => {}); L('?'); } catch (e) { L(e.name, e.message); }
  const { AsyncLocalStorage } = require('async_hooks'); const als = new AsyncLocalStorage();
  await als.run('ctx', () => Promise.resolve().finally(() => L('als', als.getStore())).then(() => L('als then', als.getStore())));
  const then0 = Promise.prototype.then; let n = 0; Promise.prototype.then = function (a, b) { n++; return then0.call(this, a, b); };
  const q = Promise.resolve(1).finally(() => 2); L('patched', n); Promise.prototype.then = then0; await q; L('after', n);
  const q2 = Promise.resolve(1).finally(() => { Promise.prototype.then = function (a, b) { n++; return then0.call(this, a, b); }; return 2; }); await null; await null; await null; Promise.prototype.then = then0; await q2; L('patched inside', n);
  const own = Promise.resolve(1); own.then = function (...a) { L('own then', a.length, typeof a[0]); return then0.apply(this, a); }; await own.finally(() => {});
  const ctor = Promise.resolve(1); Object.defineProperty(ctor, 'constructor', { get() { L('ctor read'); return Promise; } }); await ctor.finally(() => {});
  let resolved = Promise.resolve(3); Object.defineProperty(resolved, 'constructor', { get() { L('ctor read 2'); return Promise; } }); await Promise.resolve(1).finally(() => resolved);
  let same = Promise.resolve(1), many = same; for (let i = 0; i < 50; i++) many = many.finally(() => i); L(await many);
  console.log(log.join('\n'));
})();