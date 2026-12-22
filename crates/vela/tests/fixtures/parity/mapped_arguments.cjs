// A sloppy function with plain parameters: its `arguments` and its parameters are one
// (a mapped arguments object), until `delete` or `defineProperty` unmaps an element.
// `callee` is the function. Strict functions and other parameter lists map nothing.
const results = [];
{ const out = [];
function f(a, b) { arguments[0] = 9; b = 8; return [a, arguments[1], arguments.length]; }
out.push(f(1, 2));
function g(a) { a = 5; return arguments[0]; }
out.push(g(1), g());
function h(a) { 'use strict'; arguments[0] = 9; return a; }
out.push(h(1));
function k(a = 0) { arguments[0] = 9; return a; }
out.push(k(1));
function d(a) { delete arguments[0]; arguments[0] = 7; return a; }
out.push(d(1));
function p(a) { Object.defineProperty(arguments, '0', { value: 3 }); const r = a; Object.defineProperty(arguments, '0', { writable: false }); a = 4; return [r, arguments[0]]; }
out.push(p(1));
function q(a, a2) { const args = arguments; return () => { args[0] = 'x'; return a; }; }
out.push(q(1)());
function cal() { return typeof arguments.callee; }
out.push(cal());
results.push(JSON.stringify(out)); }
{ const out = [];
function f(a) { a = 2; return arguments[0]; }
out.push(f(1), f());
function g(a) { a += 5; a++; return [a, arguments[0], arguments.length]; }
out.push(g(1), g());
function h(a) { function inner() { a = 4; } inner(); return arguments[0]; }
out.push(h(1));
function k(a) { (() => { a = 3; })(); return arguments[0]; }
out.push(k(1));
function s(a) { let r = (a = 7); return [r, arguments[0]]; }
out.push(s(0));
function sh(a) { { let a = 9; a = 10; } return arguments[0]; }
out.push(sh(1));
function post(a) { const old = a++; return [old, a, arguments[0]]; }
out.push(post(5));
results.push(JSON.stringify(out)); }

function strictCallee() { 'use strict'; try { return arguments.callee; } catch (e) { return e.constructor.name; } }
function defaultsCallee(a = 1) { try { return arguments.callee; } catch (e) { return e.constructor.name; } }
results.push(strictCallee(), defaultsCallee());
module.exports = results.join('\n');
