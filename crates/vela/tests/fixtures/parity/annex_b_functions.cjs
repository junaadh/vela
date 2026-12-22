// Annex B.3.2 to B.3.4: in sloppy code a function declared in a block is also a `var`
// of the function or script around it, set when the declaration runs; an `if` branch may
// be a function. A classic script's `var`s and functions are global properties that
// cannot be deleted.
const vm = require('vm');
const out = [];

// B.3.3: a block function is also a var in the enclosing function.
function a() { var before = typeof f; { function f() { return 1; } } return [before, typeof f]; }
out.push(a());
function b() { if (true) { function g() { return 2; } } return g(); }
out.push(b());
function c() { if (false) { function h() {} } return typeof h; }
out.push(c());
// Not when a let would clash.
function d() { let k = 5; { function k() {} } return k; }
out.push(d());
// The var gets the value when the declaration is evaluated.
function e() { var r = []; r.push(typeof m); { r.push(typeof m); function m() {} } r.push(typeof m); return r; }
out.push(e());
// Inner assignments stay in the block.
function f2() { { function n() {} n = 3; } return typeof n; }
out.push(f2());
// switch cases.
function s() { switch (1) { case 1: function q() { return 'q'; } } return q(); }
out.push(s());
// Global code.
{ function globalBlock() { return 'gb'; } }
out.push(typeof globalBlock);
// if-statement function (B.3.4).
function i() { if (true) function p() { return 'p'; } return typeof p; }
out.push(i());


// The catch parameter keeps its value; the function's `var` gets the function.
function caught() { var seen; try { throw 1; } catch (f) { { function f() { return 3; } } seen = f; } return [seen, typeof f]; }
out.push(caught());
// A block function named `arguments` replaces the arguments object.
function args() { { function arguments() {} } return typeof arguments; }
out.push(args());
// Twice in one block: the last one.
function twice() { { function t() { return 1; } function t() { return 2; } } return t(); }
out.push(twice());
// A `let` around it keeps the function in its block.
function shadowed() { let s = 'let'; { function s() {} } return s; }
out.push(shadowed());
// Global code.
const descriptor = (name) => {
  const d = Object.getOwnPropertyDescriptor(globalThis, name);
  return d && [typeof d.value, d.writable, d.enumerable, d.configurable];
};
out.push(vm.runInThisContext('{ function annexBlock() { return 1; } } typeof annexBlock'));
out.push(descriptor('annexBlock'));
out.push(vm.runInThisContext('var annexVar = 1; function annexFn() {} { var annexInner = 2; } annexInner'));
out.push(descriptor('annexVar'), descriptor('annexFn'), descriptor('annexInner'));
out.push(vm.runInThisContext('function annexSame() { return 1; } var annexSame; typeof annexSame'));
(0, eval)('var annexEval = 1');
out.push(descriptor('annexEval'));
module.exports = JSON.stringify(out);
