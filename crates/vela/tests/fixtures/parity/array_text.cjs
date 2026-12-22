// How arrays turn into text: `join` calls the elements' own methods, at any depth.
const lines = [];
const print = (...a) => { lines.push(a.map(String).join(" ")); };
const out = [];
const glue = Array.prototype.join;
const log = (...a) => out.push(glue.call(a.map(x => String(x)), ' | '));
const err = f => { try { log(f()); } catch (e) { log('threw ' + e.constructor.name + ' ' + (e instanceof RangeError || e instanceof TypeError ? '' : e.message)); } };
const o = { toString: () => 'o' };
const a = [5]; a.toString = () => '1';
// Nested join.
log([a].join(), [[1, o]] + '', String([1, [2, [3, o]]]), [1, [2, [3, null, undefined]], []].join('-'));
log([[1, 2], [3]].join(';'), String([[[]]]), [[a]].join(), [1, [a, 2]].toString());
const own = [7, 8]; own.join = () => 'own-join';
log([own].join(), [[own]] + '');
const named = [9]; named.extra = 1; log([named].join(), [[1, 2].concat()].join());
// Separator and order.
const seen = [];
const spy = n => ({ toString() { seen.push(n); return n; } });
log([spy('a'), [spy('b'), [spy('c')]], spy('d')].join(spy('sep')), seen.join(''));
err(() => [[1, Symbol('s')]].join());
err(() => [[o, Symbol('s')]].join());
// Cycles.
const c = [1, o]; c.push(c); log(String(c), c.join('+'));
const plain = [1, 2]; plain.push(plain); log(String(plain), [plain, plain].join());
const inner = [o]; const outer = [inner, 3]; inner.push(outer); log(String(outer), String(inner));
const x = [o]; const y = [x]; x.push(y); log(String(x), String(y));
const deep = [1, [2]]; deep[1].push(deep); log(String(deep));
// The guard is released after a throw.
let fail = true;
const bomb = { toString() { if (fail) throw new Error('bomb'); return 'ok'; } };
const t = [bomb]; t.push(t);
err(() => String(t)); fail = false; log(String(t), String(t));
// Re-entrant join from a toString.
const r = [1]; const again = { toString: () => '[' + r.join() + ']' }; r.push(again); log(String(r), String(r));
// Patched prototype methods.
const realJoin = Array.prototype.join, realToString = Array.prototype.toString;
Array.prototype.toString = function () { return 'patched'; };
log(realJoin.call([1, [2]]), String([[3]].length));
Array.prototype.toString = realToString;
Array.prototype.join = function () { return 'J'; };
log(realJoin.call([1, [2]]), '' + [[1]]);
Array.prototype.join = realJoin;
log([1, [2]].join());
Object.defineProperty(Array.prototype, 'toString', { configurable: true, get() { return () => 'got'; } });
log(realJoin.call([[4]]));
Object.defineProperty(Array.prototype, 'toString', { configurable: true, writable: true, value: realToString });
log(realJoin.call([[4]]));
// Holes that the prototype fills.
Array.prototype[1] = 'proto'; log([[0, , 2]].join()); delete Array.prototype[1]; log([[0, , 2]].join());
// An index setter on the prototype does not reach join's own bookkeeping.
Object.defineProperty(Array.prototype, 0, { configurable: true, set() {}, get() { return 'idx'; } });
const held = glue.call([o, o], '-'); delete Array.prototype[0]; log(held);
// String methods with array arguments.
const s = 'x1y1';
log(s.indexOf(a), s.includes(a), s.lastIndexOf(a), s.split(a).join('/'), s.replace(a, 'R'), s.replaceAll(a, 'R'));
log(s.startsWith(a, 3), s.endsWith(a), 'x'.padStart(4, a), 'x'.padEnd(4, a), s.localeCompare(a) !== 0, '1'.localeCompare(a), s.concat(a, o, 2));
const v = [6]; v.valueOf = () => 'V'; v.toString = () => 'S';
log('aS'.indexOf(v), 'aS'.lastIndexOf(v), 'a'.concat(v), 'a'.padEnd(3, v), 'S'.localeCompare(v));
log('1,2'.indexOf([1, 2]), 'a1,2'.includes([[1], 2]), 'abc'.lastIndexOf([]));
err(() => 'a'.concat(Symbol('s'))); err(() => 'a'.lastIndexOf(Symbol('s'))); err(() => 'a'.padStart(5, Symbol('s')));
// Plain arrays stay as they were.
log([1.5, -0, 1e21, NaN, true, 2n, 'é', 'ё', '', null].join(), String([]), [undefined].join());
print(out.join('\n'));

module.exports = lines.join("\n").trimEnd();
