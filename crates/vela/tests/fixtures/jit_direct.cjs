// Calls that stay calls in compiled code go straight to the callee's code: each function here is
// called often enough to be compiled again, and then something it took for granted changes.
const out = [];
const log = (...all) => out.push(all.map((x) => (Object.is(x, -0) ? '-0' : String(x))).join(' '));
const N = 3000;

// A function that calls itself, then with other values.
function fib(n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }
for (let i = 0; i < 40; i++) fib(15);
log(fib(20), fib(12.5), fib('7'), fib(-0), fib(true), fib(null), fib([9]));
function sum(n, by) { return n > 0 ? by + sum(n - 1, by) : by; }
for (let i = 0; i < 100; i++) sum(40, 1);
log(sum(40, 1), sum(40, 2147483647), sum(40, -0), sum(3, 'a'), sum(3.5, 0.1));

// The name it calls itself by comes to mean another function, in the middle of the recursion.
let down = function (n) { if (n === 7) swap(); return n > 0 ? down(n - 1) + 1 : 0; };
const first = down;
let swapped = false;
function swap() { if (swapped) down = (n) => n * 100; }
for (let i = 0; i < 300; i++) down(20);
swapped = true;
log(first(20), down(20));

// A callee declared at the top, replaced while its caller has the code.
var twice = (x) => x * 2;
function calls(x) { return twice(x) + twice(x + 1); }
for (let i = 0; i < N; i++) calls(i);
log(calls(5));
twice = (x) => x + 'n';
log(calls(5));
twice = Math.abs;
log(calls(-5));
twice = 4;
try { calls(1); } catch (e) { log(e.constructor.name, e.message); }

// Closures of one function, with variables of their own.
function counter(step) { let at = 0; return function () { at += step; return at; }; }
function use(f, times) { let last; for (let i = 0; i < times; i++) last = f(); return last; }
const one = counter(1), ten = counter(10);
function viaOne() { return one(); }
for (let i = 0; i < N; i++) viaOne();
log(viaOne(), use(ten, 100), use(one, 100));

// Methods: of one structure, of others, replaced and taken away.
class Shape { constructor(s) { this.s = s; } area() { return this.s * this.s; } total(n) { return n > 0 ? this.area() + this.total(n - 1) : 0; } }
class Round extends Shape { area() { return 3 * this.s * this.s; } }
const shape = new Shape(2), round = new Round(2);
for (let i = 0; i < 300; i++) shape.total(20);
log(shape.total(20), round.total(20), shape.total(5));
Shape.prototype.area = function () { return -this.s; };
log(shape.total(20), round.total(5));
shape.area = () => 1;
log(shape.total(20));
delete shape.area;
delete Shape.prototype.area;
try { shape.total(2); } catch (e) { log(e.constructor.name, e.message); }

// Fewer arguments and more than it has names for, and what asks how many there were.
function three(a, b, c) { return String(a) + b + c + arguments.length; }
function lacking(a) { return three(a) + three(a, a, a, a, a); }
for (let i = 0; i < N; i++) lacking(i);
log(lacking(1), lacking('x'));
function defaults(a, b = a + 1) { return b; }
function asks(a) { return defaults(a) + defaults(a, 10) + defaults(a, undefined); }
for (let i = 0; i < N; i++) asks(i);
log(asks(2), asks('q'));

// What is thrown goes through the calls, and the trace names each of them.
function low(x) { if (x === 'boom') { const e = new Error('at ' + x); log(e.stack.split('\n').slice(0, 5).map((line) => line.replace(/\(?[^ (]*jit_direct\.cjs:/, '(').trim()).join(' | ')); throw e; } return x; }
function mid(x) { let seen = 0; try { return low(x); } finally { seen++; } }
function high(x) { return mid(x); }
for (let i = 0; i < N; i++) high(i);
for (const x of [1, 'boom', 2, 'boom']) { try { log(high(x)); } catch (e) { log('caught', e.message); } }
function check(n) { if (n === 0) throw new TypeError('bottom'); return check(n - 1); }
for (let i = 0; i < 200; i++) { try { check(10); } catch {} }
try { check(500); } catch (e) { log(e.constructor.name, e.message); }

// Too deep is a RangeError, and the code goes on being right after it.
function deep(n) { return n === 0 ? 0 : deep(n - 1) + 1; }
for (let i = 0; i < 300; i++) deep(50);
try { deep(1e8); } catch (e) { log(e.constructor.name, e.message); }
log(deep(1000));

// Objects made on the way down stay while the calls above hold them.
function build(n) { if (n === 0) return null; const here = { n, text: 'item ' + n, list: [n] }; const below = build(n - 1); return { here, below }; }
function walk(node) { return node === null ? 0 : node.here.list[0] + node.here.text.length + walk(node.below); }
let all = 0;
for (let i = 0; i < 3000; i++) all += walk(build(40));
log(all);

// A callee whose own code is given up while its caller goes on calling it.
function add(a, b) { let s = 0; for (let i = 0; i < 1; i++) s = a + b; return s; }
function adds(a, b, n) { return n > 0 ? adds(a, b, n - 1) + add(a, b) : 0; }
for (let i = 0; i < 300; i++) adds(1, 2, 20);
log(adds(1, 2, 20), adds(1.5, 2, 20), adds('a', 'b', 3), adds(2147483647, 1, 4), adds(1, 2, 20));

// A class is not a function to call, wherever the call gets it.
class NotCalled { constructor() { this.x = 1; } }
function plain(x) { return x; }
function given(g, i) { return g(i); }
let refused = 0;
for (let i = 0; i < 3000; i++) { try { given(i > 2000 ? NotCalled : plain, i); } catch { refused++; } }
try { given(NotCalled, 0); } catch (e) { log(refused, e.constructor.name, e.message); }

// A closure called by hot code, then many closures and cells made and collected, then the same
// call: it reads and writes the variables it captured, which are where they were.
require('v8').setFlagsFromString('--expose-gc');
const gc = require('vm').runInNewContext('gc');
function tally(name) { let total = 0, times = 0, last = name; return function (x) { times += 1; total += x; last = name + times; return total + ':' + times + ':' + last; }; }
let kept = tally('kept'), other = null;
function bump(x) { return kept(x) + ' ' + (other === null ? '' : other(x)); }
for (let i = 0; i < N; i++) bump(1);
log(bump(1));
function churn() {
  let s = 0;
  for (let i = 0; i < 100000; i++) { const f = tally('t' + (i % 7)); s += f(i).length; }
  return s;
}
for (let round = 0; round < 4; round++) {
  log(churn()); gc();
  log(bump(2), bump(3));
  // The one called goes, and others are made: none may be taken for it.
  if (round === 1) { kept = null; gc(); const made = []; for (let i = 0; i < 5000; i++) made.push(tally('new' + i)); kept = made[17]; other = made[4999]; }
  if (round === 2) { for (let i = 0; i < 2000; i++) { kept = tally('fresh' + i); bump(i); if (i % 500 === 0) gc(); } }
  log(bump(5));
}
for (let i = 0; i < N; i++) bump(1);
churn(); gc();
log(bump(1));

// With as many arguments as parameters a call does the callee's frame itself: what it captured
// is there, what it has not written is not, and with other counts the callee does it as before.
function frames() {
  let base = 100, calls = 0;
  function late(x) {
    var seen;
    let r;
    try { r = x < 0 ? soon : x; } catch (e) { r = e.constructor.name; }
    if (x > 5) seen = x;
    let soon = x * 2 + base;
    calls++;
    return r + ':' + soon + ':' + seen + ':' + calls;
  }
  function given(a, b = a + base) { let c; if (a === 3) c = 'set'; return a + ',' + b + ',' + c; }
  function counts(a, b) { return a + b + '/' + arguments.length; }
  function near(x) { return late(x); }
  function both(x) { return given(x) + ' ' + given(x, 7) + ' ' + given(x, undefined) + ' ' + counts(x) + ' ' + counts(x, 1) + ' ' + counts(x, 1, 2); }
  for (let i = 0; i < N; i++) { near(i); both(i); }
  log(near(9), near(-1), near(2), near(-3));
  log(both(3));
  log(both(4));
  base = -1;
  log(near(-2), both(1));
  late = function (x, y) { return 'other ' + x + ' ' + y + ' ' + base; };
  counts = function () { return 'none ' + arguments.length; };
  given = (a) => { let d; return 'one ' + a + d; };
  log(near(6), both(2));
}
frames();

// A generator and an async function, called by name.
function* count(n) { for (let i = 0; i < n; i++) yield i; }
function made(n) { let s = 0; for (const x of count(n)) s += x; return s; }
for (let i = 0; i < 2000; i++) made(3);
log(made(100));
async function later(x) { await null; return x + 1; }
function ask(x) { return later(x); }
for (let i = 0; i < 2000; i++) ask(i);
ask(41).then((v) => { log('later', v); console.log(out.join('\n')); });
