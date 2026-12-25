'use strict';
// Operators over constants, and code no condition leads to.
const id = (x) => x, log = (...args) => console.log(...args);
log(60 * 60 * 24 + 1, 1 + 2 * 3 - 4 / 8, 7 % 3, -7 % 3, 0.1 + 0.2, 1 / 3, 2 ** 10, 9007199254740991 + 2);
log(-1, - -1, +5, ~5, ~~3.7, ~-1, -0, 0 * -1, -5 % 5, 1 / 0, -1 / 0, 0 / 0, 1e308 * 10, 5e-324 / 2);
log(Object.is(-0, 0), Object.is(0 * -1, 0), Object.is(-5 % 5, 0), 1 / (-0), 1 / (0 - 0));
log(1 << 3, 1 << 31, 1 << 32, 1 << 33, 1 << -1, -1 >> 28, -1 >>> 28, -1 >>> 0, 4294967296 | 0, 4294967297 | 0, -4294967297 | 0, 1e21 | 0, 1.9 | 0, -1.9 | 0, 2147483648 | 0, 0xff & 0x3c, 5 ^ 3, 1e300 & 255);
log(1 < 2, 2 <= 2, 3 > 4, 4 >= 5, 1 === 1, 1 !== 1, 1 == 1, 'a' === 'a', 'a' !== 'b', true === true, true == false, '' === '');
log(!0, !1, !'', !'a', !true, !!1, !(1 < 2), 1 < 2 < 3, 3 > 2 > 1, '1' == 1, 1 + true, '3' * '4', 'b' < 'a');
log('a' + 'b', 'a' + 1, 1 + 'a', 1 + 2 + 'a' + 1 + 2, 'n' + -0, 'n' + 1.5, 'n' + 1e21, 'n' + 1e15, 'n' + -7, 'n' + true, ('x' + 'y').length, 'a' + 'b' + id('c') + 'd' + 'e');
log(typeof 1 + 2, typeof (1 + 2), void 0 + 1, -id(3), 2 * id(4) + 1 * 2, (1 + 2) * id(3), 1 + id(2) + 3, 1n + 2n, -1n);
const NOT = !1, YES = !0;
log(NOT, YES, NOT || 'or', YES && 'and');

function dead(x) {
  if (false) { x = 'never'; missing(); var hoisted = 1; function inner() {} }
  if (1 > 2) x = 'never'; else x += '!';
  if (!0) x += '?';
  while (false) x = 'never';
  do { x += '.'; } while (false);
  for (; false; ) x = 'never';
  for (let i = 0; true; i++) if (i === 2) { x += i; break; }
  const f = true ? () => 'yes' : () => missing();
  return [x, hoisted, f(), false ? missing() : 'no', true || missing(), false && missing(), null ?? 'null'];
}
log(dead('x'));
function forever(n) { while (true) { try { if (n-- === 0) return 'out'; if (n === 3) continue; } finally { n = n > 5 ? 5 : n; } } }
log(forever(10));
function labelled() { let n = 0; outer: while (true) { while (!0) { if (++n > 3) break outer; if (n === 2) continue outer; } } return n; }
log(labelled());
function* gen() { while (true) { const x = yield 1 + 1; if (x) return x; if (false) yield 'never'; } }
const g = gen(); log(g.next().value, g.next().value, g.next('done'));
function thrower() { if (true) throw new Error('thrown'); return 'never'; }
try { thrower(); } catch (error) { log(error.message, error.stack.split('\n')[1].match(/:(\d+:\d+)\)?$/)[1]); }
function caught() { try { if (false) return 1; throw 2; } catch (e) { if (true) return e + 1; } finally { if (false) return 9; } }
log(caught());
function sum(n) { let s = 0; for (let i = 0; i < n; i++) { if (false) s = 'x'; s += i * (2 + 1); } return s; }
log(sum(10), sum('4'));
switch (1 + 1) { case 2: log('two'); break; default: log('other'); }
log({ [1 + 2]: 'key', ['a' + 'b']: 'text' }, [10, 20, 30][1 + 1], 'text'[0 + 1]);
// Mistakes in code that never runs are still mistakes.
for (const code of ['if (false) { let a; let a; }', 'if (false) { break; }', '"use strict"; if (false) { delete x; }', 'false ? #x : 1', 'if (false) { const c; }', 'if (true) {} else { 1 = 2; }']) {
  try { new Function(code); log('compiled', code); } catch (error) { log(error.name, code); }
}
log(eval('5; if (false) { 6; }'), eval('5; if (true) { 6; }'), eval('5; while (false) { 6; }'), eval('do { 7; } while (false)'), eval('1 + 1'));
(async () => { while (true) { if (await 1) break; } log('async', await (true ? 1 + 1 : missing())); })();
