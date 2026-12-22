// new Promise: the resolving functions, what an executor may be and do, and its traces.
'use strict';
const log = []; const L = (...a) => log.push(a.map(String).join(' ')); const st = (e) => e.stack.split('\n').filter((l) => !l.includes('node:')).join('\n').replace(/\(?\/.*\//g, '');
process.on('unhandledRejection', (e) => L('unhandled', e && e.message || e));
let r1, r2; const p = new Promise((a, b) => { r1 = a; r2 = b; });
L(r1.length, r2.length, JSON.stringify(r1.name), r1 === r2, 'prototype' in r1, Object.getOwnPropertyNames(r1).join(), r1.toString()); try { new r1(); } catch (e) { L(e.name, e.message); }
L(r1(p), r2(1), r1(2)); p.catch((e) => L('self', e.name, e.message));
for (const bad of [undefined, 1, {}, 'x', null]) try { new Promise(bad); L('?'); } catch (e) { L(e.name, e.message); }
try { Promise(() => {}); } catch (e) { L(e.name, e.message); }
new Promise(() => { throw new Error('ex'); }).catch((e) => L(st(e)));
new Promise((a) => { a(1); throw new Error('late'); }).then((v) => L('kept', v));
new Promise((a, b) => { b('no'); a(1); }).then(L, (e) => L('rejected', e));
new Promise(function (...a) { L('this', this, a.length, arguments.length, new.target); });
new Promise((a) => a({ get then() { L('then read'); return (ok) => { L('then called'); ok('th'); ok('again'); }; } })).then((v) => L(v));
new Promise((a) => a({ get then() { throw 'getter'; } })).catch((v) => L(v)); new Promise((a) => a(Promise.resolve('inner'))).then((v) => L(v));
class S extends Promise { constructor(f) { super(f); this.tag = 1; } } const s = new S((a) => a(5)); L(s instanceof S, s.tag, Object.getPrototypeOf(s) === S.prototype); s.then((v) => L('sub', v));
const T = function () {}; T.prototype = { t: 1 }; const rc = Reflect.construct(Promise, [(a) => a(6)], T); L(rc.t, rc instanceof Promise); Promise.prototype.then.call(rc, (v) => L('rc', v), 0);
new Promise(((a) => a('bound')).bind(null)).then(L); new Promise(async (a) => { await null; a('async'); }).then(L); new Promise(new Proxy((a) => a('proxy'), {})).then(L); new Promise(...[(a) => a('spread')]).then(L);
try { new Promise(class { }); } catch (e) { L(e.name); } new Promise(class { }).catch((e) => L('class', e.name, e.message));
function* g() { const v = yield new Promise((a) => a('gen')); L('gen', v); } const it = g(); it.next().value.then((v) => it.next(v));
const deep = (n) => new Promise((a) => a(n ? deep(n - 1) : 'deep')); deep(200).then((v) => L(v));
const junk = []; for (let i = 0; i < 60000; i++) { junk[i % 100] = new Promise((a, b) => { if (i % 2) a({ i }); else b(i); }); junk[i % 100].catch(() => {}); } 
let sum = 0; for (let i = 0; i < 3000; i++) new Promise((a) => setImmediate(a, i)).then((v) => { sum += v; });
new Promise((a, b) => b(new Error('lost'))); const o = {}; new Promise(function named() { Error.captureStackTrace(o); L(st(o)); }); const o2 = {}; new Promise(function named() { Error.captureStackTrace(o2, Promise); L(st(o2)); });
(async () => { try { await new Promise((a, b) => { throw new Error('in async'); }); } catch (e) { L(st(e)); } const v = await new Promise((a) => setTimeout(a, 5, 'timer')); L(v); await new Promise((a) => setTimeout(a, 30)); L(sum); console.log(log.join('\n')); })();
