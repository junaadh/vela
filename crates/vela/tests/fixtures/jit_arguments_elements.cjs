const out = [];
const log = (...a) => out.push(a.map(x => typeof x === 'function' ? 'fn:' + x.name : String(x)).join(' '));
function sloppy(a, b) { let r = []; for (let i = 0; i < arguments.length; i++) r.push(arguments[i]); return r.join(); }
function strict(a, b) { 'use strict'; let r = []; for (let i = 0; i < arguments.length; i++) r.push(arguments[i]); return r.join() + '|' + a + b; }
function odd(k) { return arguments[k]; }
function odds(k) { 'use strict'; return arguments[k]; }
function writes(a, b) { a = 9; return [arguments[0], a, arguments.length]; }
function writess(a) { 'use strict'; a = 9; return [arguments[0], a]; }
function dflt(a = arguments[1]) { return [a, arguments[0]]; }
function dfltLen(a = arguments.length) { return [a, arguments[0]]; }
function ev(a) { return [eval('arguments[0]'), arguments[0]]; }
function meth() { return arguments[0](); }
function del(a) { delete arguments[0]; return [arguments[0], a]; }
function upd(a) { arguments[0]++; return [arguments[0], a]; }
function arrow(a) { return [1, 2].map(i => arguments[i - 1]); }
function nested(a, b) { return arguments[arguments[0]]; }
function dup(a, a) { return [arguments[0], arguments[1], a]; }
function vararg(a) { var a; return [arguments[0], a]; }
function elem(type, config, children) { const n = arguments.length - 2; if (n === 1) return children; if (n > 1) { const c = Array(n); for (let i = 0; i < n; i++) c[i] = arguments[i + 2]; return c.join('+'); } return 'none'; }
Object.prototype[7] = 'proto7'; Object.prototype.zzz = 'zzz'; Array.prototype.qqq = 'array only';
for (let round = 0; round < 3000; round++) {
  const o = [sloppy(1, 2, 3), strict(1), elem(1, 2), elem(1, 2, 3), elem(1, 2, 3, 4), elem.apply(null, [1, 2, 3, 4, 5]), elem(...[1, 2, 'x', 'y'])];
  if (round % 1000 === 0) {
    log(o.join(';'));
    for (const k of [0, 1, -1, -0, 1.5, 7, 100, '0', 'length', 'zzz', 'qqq', 'push', 'constructor', NaN]) log('odd', String(k), odd(k, 'second'), odds(k, 'second'));
    log(odd('callee'), typeof odd(Symbol.iterator));
    try { odds('callee'); log('no'); } catch (e) { log(e.constructor.name); }
    log(writes(1, 2), writess(1), dflt(undefined, 4), dfltLen(undefined, 4), ev(3), del(1), upd(1), arrow(1, 2), nested(1, 'n'), dup(1, 2), vararg(3));
    log(meth(function () { return this === undefined ? 'u' : typeof this + ' ' + (this && this.length); }, 2));
    log(odd(), odd(undefined), odd(0), odd(3, 1));
  }
}
console.log(out.join('\n'));
