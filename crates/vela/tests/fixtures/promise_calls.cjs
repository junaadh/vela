// Promise.all and its kin, `then`, `catch` and `resolve`: on plain promises and values, and where
// something a program changed must run.
const out = []; const say = (...x) => out.push(x.map((v) => typeof v === 'object' ? JSON.stringify(v) : String(v)).join(' '));
const later = (v, n, bad) => { let p = Promise.resolve(); while (n--) p = p.then(() => {}); return p.then(() => { if (bad) throw v; return v; }); };
const show = async (name, f) => { try { say(name, await f()); } catch (e) { say(name, 'threw', e instanceof Error ? e.name + ': ' + e.message : e, e && e.errors ? e.errors : ''); } };
const thenable = (v) => ({ then(r) { say('then', v); r(v); } });
const restore = (o, k, d, f) => { const old = Object.getOwnPropertyDescriptor(o, k); Object.defineProperty(o, k, { configurable: true, ...d }); try { return f(); } finally { if (old) Object.defineProperty(o, k, old); else delete o[k]; } };
const kinds = ['all', 'allSettled', 'race', 'any'];
(async () => {
  for (const k of kinds) {
    const P = (...a) => Promise[k](a);
    await show(k + ' empty', () => k === 'race' ? 'pending' : P());
    await show(k + ' values', () => P(1, 'a', null, undefined));
    await show(k + ' mixed', () => P(later(1, 3), 2, thenable(3), later(4, 1), {}, [5], () => 6));
    await show(k + ' reject', () => P(later(1, 3), later('bad', 2, true), later('worse', 4, true)));
    await show(k + ' rejects', () => P(later('x', 2, true), Promise.reject('y')));
    await show(k + ' same', () => { const p = later(7, 2); return P(p, p, p); });
    await show(k + ' iterables', () => Promise[k](new Set([1, 2]))); await show(k + ' string', () => Promise[k]('ab'));
    await show(k + ' generator', () => Promise[k]((function* () { yield 1; yield later(2, 1); })()));
    await show(k + ' holes', () => { const a = [1, , 3]; return Promise[k](a); });
    await show(k + ' none', () => Promise[k]()); await show(k + ' number', () => Promise[k](5)); await show(k + ' this', () => Promise[k].call(undefined, []));
    class Sub extends Promise { static resolve(v) { say('Sub.resolve', typeof v); return super.resolve(v); } } await show(k + ' sub', async () => { const r = Sub[k]([1, 2]); return [r instanceof Sub, await r]; });
    await show(k + ' subs in', () => P(Sub.resolve(1), 2));
    await show(k + ' patched resolve', () => restore(Promise, 'resolve', { value(v) { say('resolve', typeof v); return new Promise((r) => r(v)); }, writable: true }, () => P(1, 2)));
    await show(k + ' patched then', () => { const t = Promise.prototype.then; return restore(Promise.prototype, 'then', { value(...a) { say('then called', a.length); return t.apply(this, a); }, writable: true }, () => P(later, 2)); });
    await show(k + ' own then', () => { const p = Promise.resolve(1); p.then = function (a, b) { say('own then', typeof a, typeof b, a.length, a.name); return Promise.prototype.then.call(this, a, b); }; return P(p, 2); });
    await show(k + ' getter then', () => P({ get then() { throw new RangeError('g'); } }, 2));
    await show(k + ' constructor', () => { const p = Promise.resolve(1); p.constructor = Sub; return P(p); });
    await show(k + ' patched next', () => { const proto = Object.getPrototypeOf([][Symbol.iterator]()); const next = proto.next; return restore(proto, 'next', { value() { const r = next.call(this); if (!r.done) r.value = later(r.value * 2, 1); return r; }, writable: true }, () => P(1, 2)); });
    await show(k + ' patched iterator', () => restore(Array.prototype, Symbol.iterator, { value: function* () { yield 9; }, writable: true }, () => Promise[k]([1, 2])));
    await show(k + ' own iterator', () => { const a = [1, 2]; a[Symbol.iterator] = function* () { yield 8; }; return Promise[k](a); });
    await show(k + ' changed after', () => { const a = [1, later(2, 2)]; const r = Promise[k](a); a[0] = 5; a.push(6); return r; });
  }
  const order = []; const mark = (s) => () => order.push(s);
  Promise.all([1, 2]).then(mark('all')); Promise.race([1, 2]).then(mark('race')); Promise.allSettled([1]).then(mark('settled')); Promise.any([1]).then(mark('any')); Promise.resolve().then(mark('1')).then(mark('2')).then(mark('3')).then(mark('4')); Promise.all([]).then(mark('empty')); Promise.all([Promise.resolve(1), thenable(1)]).then(mark('thenable')); Promise.resolve().catch(mark('no')).then(mark('catch')); Promise.reject(1).catch(mark('caught')); Promise.reject(2).then(mark('no'), mark('second')); new Promise((r) => r(Promise.resolve())).then(mark('nested'));
  await later(0, 12); say(order.join());
  const thrower = async (n) => { await 1; throw new Error('t' + n); }; const at = (e) => e.stack.split('\n').slice(0, 4).map((l) => l.trim().replace(/\(?\/.*\//, '')).join(' | ');
  async function viaAll() { await Promise.all([later(1, 9), thrower(1)]); } async function viaRace() { await Promise.race([thrower(3)]); }
  await viaAll().catch((e) => say(at(e))); await viaRace().catch((e) => say(at(e)));
  say(await Promise.resolve(3).then()); say(await Promise.resolve(3).then(5, 6)); await show('rejected through', () => Promise.reject(4).then((x) => x)); const p = Promise.resolve(1); say(Promise.resolve(p) === p, p.then() === p, Promise.resolve.call(Promise, 1) instanceof Promise);
  await show('then on object', () => Promise.prototype.then.call({}, 1)); await show('resolve this', () => (0, Promise.resolve)(1)); await show('catch generic', () => Promise.prototype.catch.call({ then(a, b) { say(a, b); return 'generic'; } }, 'f'));
  await show('species', () => { class S extends Promise { } const q = Promise.resolve(1); q.constructor = { [Symbol.species]: S }; return [q.then() instanceof S]; });
  await show('species patched', () => restore(Promise, Symbol.species, { get() { say('species'); return Promise; } }, () => Promise.resolve(1).then((x) => x + 1)));
  await show('twice', () => new Promise((a, b) => { a(1); b(2); a(3); })); await show('reject twice', () => new Promise((a, b) => { b(1); a(2); })); await show('self', () => { let r; const q = new Promise((a) => { r = a; }); r(q); return q; }); await show('throw after', () => new Promise((a) => { a(1); throw 2; }));
  let rr, jj; new Promise((a, b) => { rr = a; jj = b; }); say(rr.name === '', rr.length, jj.length, typeof rr.prototype, rr === jj);
})().then(() => console.log(out.join('\n')), (e) => console.log(out.join('\n'), 'FAILED', e));
