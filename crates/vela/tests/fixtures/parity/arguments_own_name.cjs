// A function declared by a parameter's name: inside it, the name is the parameter, which others may write.
function reads(a) { function a() { return typeof a; } const f = a; a = 5; return [f(), typeof a, typeof arguments[0]]; }
function writes(a) { function a() { a = 7; return typeof a; } const f = a; return [f(), typeof a, typeof arguments[0]]; }
function readsD(a, b = 1) { function a() { return typeof a; } const f = a; a = 5; return [f(), typeof a]; }
function writesD(a, b = 1) { function a() { a = 7; return typeof a; } const f = a; return [f(), typeof a]; }
function rest(a, ...r) { function a() { a = 7; } const f = a; f(); return [typeof a]; }
function pattern({ x }, a) { function a() { return typeof a; } const f = a; a = null; return [f()]; }
function plain(a) { function a() { return typeof a; } const f = a; a = 5; return [f(), typeof a]; }
function twice(a) { function a() { return 1; } function a() { return typeof a + 2; } const f = a; a = 'x'; return [f(), a]; }
function gen(a, b = 2) { function* a() { yield typeof a; } const g = a; a = 1; return [...g()]; }
const out = [reads, writes, readsD, writesD, rest, plain, twice, gen].map((f) => f.name + ' ' + JSON.stringify(f(1, 2)));
out.push('pattern ' + JSON.stringify(pattern({ x: 1 }, 2)));
module.exports = out.join('\n');
