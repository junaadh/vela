'use strict';
// What the interpreter's fast handlers leave to others: every kind of answer a callback
// gives, arrays that grow or change while a method walks them, typed arrays, generators
// that return, calls into other vm contexts, and loops and recursion long enough to need
// more steps than one helping.
const out = [];
const log = (...a) => out.push(require('util').format(...a));
const answers = [true, false, 1, 0, -0, 1.5, NaN, '', 'a', null, undefined, {}, [], () => 1, 0n, 2n, Symbol('s'), 1e300, 'longer than inline'];
const at = answers.map((_, i) => i);
log(at.filter(i => answers[i]).join());
log(at.some(i => answers[i + 5]), at.every(i => answers[i]), at.find(i => i > 3 && answers[i]), at.findIndex(i => i > 6 && answers[i]));
log(at.map(i => i * 2).reduce((p, q, i, all) => p + q * i + all.length, 0.5));
log(at.map((v, i, all) => [v === i, all === at].join()).every(s => s === 'true,true'));
const big = Array.from({ length: 5000 }, (_, i) => i);
log(big.filter(() => true).length, big.filter(x => x % 7 === 0).length, big.map(x => ({ x })).filter(o => o.x > 4990).map(o => o.x).join());
const shrinking = [1, 2, 3, 4, 5, 6], growing = [1, 2, 3];
log(shrinking.map(x => { if (x === 2) shrinking.length = 4; return x; }), growing.map(x => { growing.push(x); return x * 2; }), growing.length);
log([1, , 3].map(x => x * 2), [1, , 3].filter(() => true), [, 1].findIndex(x => x === undefined));
log([3, 4].map(function (x) { return this.k + x; }, { k: 10 }), [1, 2].map((...a) => a.length), [1, 2].map(function () { return arguments.length; }));
try { [1, 2, 3].forEach(x => { if (x === 2) throw new RangeError('two'); }); } catch (e) { log(e.name, e.message); }
const f64 = new Float64Array(4), u8 = new Uint8ClampedArray(3), b64 = new BigInt64Array(2);
for (let i = 0; i < 6; i++) { f64[i] = i / 2; u8[i] = i * 200; if (i < 3) b64[i] = BigInt(i) - 1n; }
log(f64, u8, b64, f64[9], u8[-1], f64[1.5]);
const plain = { 0: 'zero', 1: 'one' }; plain[2] = 'two'; log(plain[0], plain[1], plain[2], plain[3], 'str'[1], 'str'[5]);
function* g(n) { for (let i = 0; i < n; i++) yield i; return 'end'; }
const it = g(2); log(it.next(), it.next(), it.next(), it.next(), [...g(4)]);
const vm = require('vm');
const ctx = vm.createContext({ add: (a, b) => a + b });
const inner = vm.runInContext('(function (n) { let t = 0; for (let i = 0; i < n; i++) t = add(t, i); return [t, [] instanceof Array]; })', ctx);
log(inner(100)[0], inner(3)[1], vm.runInContext('[1,2,3].map(x => add(x, 1)).join()', ctx), [1, 2].map(vm.runInContext('(x) => x + 1', ctx)));
let steps = 0; for (let i = 0; i < 3e5; i++) { if (i & 1) continue; steps++; } log(steps);
const fib = n => n < 2 ? n : fib(n - 1) + fib(n - 2); log(fib(24));
const depth = n => { try { return depth(n + 1); } catch (e) { return e.name; } }; log(depth(0));
module.exports = out.join('\n');
