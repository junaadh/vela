// What Error.prototype.toString reads, and which objects are Errors to Object.prototype.toString.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.map(String).join(' ')) };
const run = (n, f) => { let r; try { r = f(); } catch (e) { r = e.name + ': ' + e.message; } console.log(n, r); }; const tag = (v) => Object.prototype.toString.call(v);
run('tags', () => [new Error('x'), new Proxy(new Error('x'), {}), Object.create(new Error('x')), Object.create(Error.prototype), Error.prototype, new Proxy([], {}), Object.create([]), new Proxy(new Date(), {}), Object.create(new Date()), new Proxy(/x/, {}), Object.create(/x/), Object.create(new Number(1)), new Number(1), new Proxy(new Number(1), {}), new Proxy(function () {}, {}), Object.create(function () {}), Date.prototype, RegExp.prototype, Number.prototype, Array.prototype, Function.prototype, String.prototype, Boolean.prototype, Symbol.prototype].map(tag).join());
class E2 extends Error {} run('sub', () => tag(new E2()) + tag(new Proxy(new E2(), {}))); run('capt', () => { const o = {}; Error.captureStackTrace(o); return tag(o); });
const log = []; const o = { get name() { log.push('name'); return this.n; }, get message() { log.push('message'); return this.m; } }; const S = (v) => ({ toString() { log.push('str ' + v); return v; } });
for (const [n, m] of [[undefined, undefined], ['', 'm'], ['n', ''], ['n', 'm'], ['', ''], [null, null], [1, 2], [S('a'), S('b')], [S(''), S('c')], [S('d'), S('')], [Symbol('q'), S('z')], [S('y'), Symbol('w')]]) { o.n = n; o.m = m; run('ts', () => JSON.stringify(Error.prototype.toString.call(o)) + log.splice(0)); log.length = 0; }
for (const v of [undefined, null, 1, 'a', true, Symbol('x'), 1n, [], () => 1, function f() {}, class Q {}, {}]) run('recv', () => Error.prototype.toString.call(v));
}
module.exports = lines.join('\n').trimEnd();
