// Generators and async functions whose steps are made in machine code. Each line is run often enough to be compiled.
const out = [];
const where = e => e.stack.split('\n').slice(1, 5).map(l => l.trim().replace(/(\(|at |async )[^ ]*[\\/]/, '$1')).join('|');
function run(name, f) { let last; for (let i = 0; i < 60; i++) { try { last = String(f(i)); } catch (e) { last = e.name + ': ' + e.message; } if (i === 0 || i === 59) out.push(name + ' ' + last); } }
function* range(n) { for (let i = 0; i < n; i++) yield i; }
const sum = it => { let s = 0; for (const x of it) s += x; return s; };
run('range', () => sum(range(50)));
run('empty', () => sum(range(0)));
function* log(t) { try { t.push('in'); for (let i = 0; i < 9; i++) yield i; } finally { t.push('out'); } }
run('break', () => { const t = []; for (const x of log(t)) { if (x === 4) break; t.push(x); } return t.join(); });
run('throw in loop', () => { const t = []; try { for (const x of log(t)) if (x === 3) throw new Error('x' + x); } catch (e) { t.push(e.message); } return t.join(); });
function* bad(n) { for (let i = 0; ; i++) { if (i === n) throw new RangeError('at ' + i); yield i; } }
run('throws', () => { let s = 0; try { for (const x of bad(7)) s += x; } catch (e) { return s + e.message + where(e); } });
run('throws next', () => { const g = bad(3); let s = 0; try { for (;;) s += g.next().value; } catch (e) { return s + e.message + where(e) + JSON.stringify(g.next()); } });
function* deep(n) { const f = k => k === 0 ? new Error('d').stack : f(k - 1); for (let i = 0; i < n; i++) yield where({ stack: f(2) }); }
run('trace', () => { let l; for (const x of deep(5)) l = x; return l; });
function* echo() { let got = yield 'first'; for (;;) got = yield [got, typeof got].join(); }
run('sent', i => { const g = echo(); const r = [g.next('lost').value]; for (const v of [1, 'a', undefined, null, 1.5, i]) r.push(g.next(v).value); return r.join('|'); });
run('throw into', () => { function* g() { let n = 0; for (;;) { try { yield n++; } catch (e) { yield 'caught ' + e; } } } const a = g(); return [a.next().value, a.next().value, a.throw('E').value, a.next().value, a.return(9).value, a.next().done].join(); });
run('running', () => { let g; function* self() { yield 1; yield g.next().value; } g = self(); const r = []; try { for (const x of g) r.push(x); } catch (e) { r.push(e.name, e.message); } return r.join(); });
function* tree(t) { if (t) { yield* tree(t[0]); yield t[1]; yield* tree(t[2]); } }
const grow = (a, b) => a > b ? null : [grow(a, (a + b >> 1) - 1), a + b >> 1, grow((a + b >> 1) + 1, b)];
run('tree', () => [...tree(grow(1, 31))].join());
function* inner(t) { if (t) { for (const x of inner(t[0])) yield x; yield t[1]; for (const x of inner(t[2])) yield x; } }
run('nested', () => { let s = ''; for (const x of inner(grow(1, 31))) s += x + ' '; return s; });
function* forever(n) { yield n; for (const x of forever(n + 1)) yield x; }
run('too deep', i => { if (i % 20) return 'skipped'; let n = 0; try { for (const x of forever(0)) n = x; } catch (e) { return e.name + ': ' + e.message + (n > 500); } });
run('results', () => { const g = range(2); return JSON.stringify([g.next(), g.next(), g.next(), g.next()]); });
run('returned', () => { function* g() { yield 1; return 2; } const a = g(); return JSON.stringify([a.next(), a.next(), a.next()]) + sum(g()); });
run('two at once', () => { const a = range(20), b = range(30); let s = ''; for (const x of a) { s += x + ':' + b.next().value + ' '; if (x === 9) for (const y of a) s += y; } return s; });
run('makes', () => { function* g(n) { for (let i = 0; i < n; i++) { const o = { i, t: 'k' + i, a: [i, i + 1] }; yield o; } } let s = 0; for (const { i, t, a } of g(300)) s += i + t.length + a[1]; return s; });
run('map', () => { const m = new Map([[1, 'a'], [2, 'b'], [3, 'c']]); let s = ''; for (const [k, v] of m) { s += k + v; if (k === 2) { m.delete(3); m.set(4, 'd'); } } for (const k of m.keys()) s += k; for (const v of m.values()) s += v; return s; });
run('set', () => { const m = new Set([1, 2, 3]); let s = ''; for (const k of m.values()) { s += k; if (k < 3) m.add(k + 10); } return s; });
run('own iterator', () => { const o = { [Symbol.iterator]() { let i = 0; return { next: () => i < 9 ? { value: i++, done: false } : { done: true } }; } }; return sum(o); });
run('no object', () => { const o = { [Symbol.iterator]: () => ({ next: () => 1 }) }; return sum(o); });
run('rest', i => [5 % 3, -5 % 5, 2147483648 % 7, -9007199254740991 % 10, 5.5 % 2, 1e300 % 7, 5 % 0, -0 % 3, Infinity % 2, 3 % Infinity, (i * 1e10 + 16807 * 2147483646) % 2147483647].map(x => Object.is(x, -0) ? '-0' : x).join());
class Bag { #a = [3, 1, 2]; *[Symbol.iterator]() { for (const x of this.#a) yield x * this.by; } by = 2; static *of(...a) { yield* a; } }
run('class', () => sum(new Bag()) + sum(Bag.of(1, 2, 3)));
run('args', () => { function* g() { for (let i = 0; i < arguments.length; i++) yield arguments[i]; } return sum(g(1, 2, 3, 4)); });
run('changed next', i => { const g = range(5); if (i > 30) Object.getPrototypeOf(range.prototype); let s = 0; for (const x of g) { s += x; if (x === 2 && i % 7 === 3) g.next = () => ({ done: true }); } return s; });
const wait = async (n, f) => { let s = 0; for (let i = 0; i < n; i++) s += await f(i); return s; };
async function fails(i) { await null; if (i === 40) throw new TypeError('no ' + i); return i; }
async function* ticks(n) { for (let i = 0; i < n; i++) { await 0; yield i; } }
(async () => {
  for (const [name, f] of [
    ['await', () => wait(100, i => i)], ['async call', () => wait(100, async i => i + 1)], ['promise', () => wait(50, i => new Promise(r => queueMicrotask(() => r(i))))],
    ['rejects', () => wait(100, fails)], ['thenable', () => wait(10, i => ({ then(r) { r(i); } }))],
    ['together', async () => (await Promise.all([wait(30, i => i), wait(40, fails), wait(20, async i => i)])).join()],
    ['async generator', async () => { let s = 0; for await (const x of ticks(40)) s += x; return s; }],
    ['for await of', async () => { let s = 0; for await (const x of [1, fails(2), 3]) s += x; return s; }],
    ['finally', async () => { const t = []; try { for (let i = 0; i < 60; i++) { try { await fails(i); } finally { if (i % 20 === 0) t.push(i); } } } catch (e) { t.push(e.message, where(e).split('|')[0]); } return t.join(); }],
    ['order', async () => { const t = []; const w = async (n, k) => { for (let i = 0; i < k; i++) { t.push(n + i); await 0; } }; await Promise.all([w('a', 3), w('b', 4)]); return t.join(); }],
  ]) for (let i = 0; i < 30; i++) { let last; try { last = String(await f()); } catch (e) { last = e.name + ': ' + e.message + ' ' + where(e); } if (i === 0 || i === 29) out.push(name + ' ' + last); }
  console.log(out.join('\n'));
})();
