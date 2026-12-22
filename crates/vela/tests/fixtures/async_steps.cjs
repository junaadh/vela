// The order of async functions' steps, jobs and handlers among each other; what an `await`
// carries over (the context, `this`, `try`), and traces after one.
const log = []; const say = (...x) => log.push(x.join(' '));
const { AsyncLocalStorage, createHook } = require('async_hooks');
const als = new AsyncLocalStorage(); const where = (e) => e.stack.split('\n').slice(0, 6).map((l) => l.replace(/\(?\/.*\//, '').trim()).filter((l) => !/node:|^at Object|^at Module/.test(l)).join(' | ');
const id = async (x) => x; const later = (x, n = 1) => { let p = Promise.resolve(x); while (n--) p = p.then((v) => v); return p; };
async function worker(name, n) { for (let i = 0; i < n; i++) { say(name, i, als.getStore()); await i; } say(name, 'end'); return name; }
async function mixed(name) { say(name, 'a'); await null; say(name, 'b'); await later(1); say(name, 'c'); await id(1); say(name, 'd'); await { then(r) { say(name, 'then'); r(1); } }; say(name, 'e'); await { then: 5 }; say(name, 'f'); await [1]; say(name, 'g'); await function () { }; say(name, 'h'); }
async function thrower(d) { await 1; if (d === 0) throw new Error('deep'); await thrower(d - 1); }
async function fin() { try { await 1; return await id('r'); } finally { say('fin'); await 2; say('fin2'); } }
async function catches() { try { await Promise.reject(new Error('no')); } catch (e) { say('caught', e.message); await 0; } try { await thrower(2); } catch (e) { say(e.message); } }
async function getter() { try { await { get then() { throw new RangeError('get'); } }; } catch (e) { say(e.name); } const q = Promise.resolve(7); Object.defineProperty(q, 'constructor', { get() { say('ctor'); return Promise; } }); say(await q); }
async function selfish() { let me; me = (async () => { await 0; return me; })(); try { await me; } catch (e) { say(e.name, e.message); } }
async function ret(v) { return v; } async function* gen() { for (let i = 0; i < 3; i++) { say('gen', i); yield await i; } } async function forAwait() { for await (const x of gen()) say('fa', x); for await (const x of [id(1), 2]) say('fa2', x); }
class T { async m() { await 0; return this.v; } v = 3; static async s(...a) { await 0; return a.length + arguments.length; } }
function stackNow() { return where(new Error('now')); } async function outer() { await inner(); } async function inner() { await 0; say(stackNow()); await later(0, 3); say(stackNow()); }
async function deepRet(n) { if (n === 0) { await 0; return 0; } return 1 + await deepRet(n - 1); }
(async () => {
  als.run('A', () => worker('w1', 4)); als.run('B', () => worker('w2', 3)); Promise.resolve().then(() => say('t1')).then(() => say('t2')).then(() => say('t3')).then(() => say('t4'));
  queueMicrotask(() => say('mt')); process.nextTick(() => say('tick')); mixed('m1'); mixed('m2');
  await fin().then((v) => say('fin', v)); await catches(); await getter(); await selfish(); await forAwait(); say(await new T().m(), await T.s(1, 2)); await outer(); say(await deepRet(50)); say(await ret(later(5)), await ret({ then(r) { r('th'); } }));
  await new Promise((r) => setTimeout(r, 2)); say('timer', als.getStore()); als.enterWith('E'); await 0; say(als.getStore()); await id(0); say(als.getStore());
  // While a promise hook is on the prelude takes the steps, also of functions begun before.
  const hook = createHook({ init() {}, before() {}, after() {}, promiseResolve() {} });
  hook.enable(); const p2 = worker('mid', 3); hook.disable(); await p2; const p3 = worker('mid2', 3); hook.enable(); await p3; hook.disable(); await worker('after', 2);
})().then(() => console.log(log.join('\n')), (e) => console.log(log.join('\n'), 'FAILED', e));
