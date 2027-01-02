const out = [];
function z(a) { function a() {} return [typeof arguments[0], typeof a, arguments.length, a.name]; }
function later(a, b) { const first = arguments[0]; a = 3; function a() {} return [typeof first, arguments[0], typeof arguments[1], a, b]; }
function twice(a) { function a() { return 1; } function a() { return 2; } return [arguments[0] && arguments[0](), a()]; }
function past(a, b) { function b() {} return [typeof b, typeof arguments[1], arguments.length]; }
function gone(a) { function a() {} arguments[0] = 'new'; return a; }
function strict(a) { 'use strict'; function a() {} return [typeof arguments[0], typeof a]; }
function* gen(a) { function a() {} yield typeof arguments[0]; }
function read(a) { function a() {} return typeof arguments[0]; }
for (const f of [z, later, twice, past, gone, strict, read]) out.push(JSON.stringify(f(1)), JSON.stringify(f(1, 2)), JSON.stringify(f()));
out.push([...gen(1)].join());
for (let i = 0; i < 3000; i++) read(i);
out.push(read(0));
module.exports = out.join('\n');
