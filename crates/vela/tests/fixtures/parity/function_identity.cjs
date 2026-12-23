// Each evaluation of a function makes a new one, in a file loaded at run time too.
const named = (name) => { function f() {} if (name !== undefined) Object.defineProperty(f, "name", { value: name }); return f; };
const a = named("x"), b = named(); const mk = () => { function g() {} return g; }; const mk2 = () => () => 1; const mk3 = () => { const h = function () {}; return h; };
const T = {}; for (const n of ["q"]) { T.same = () => { const p = named(); return p === named(); }; }
const first = [a === b, a.name, b.name, mk() === mk(), mk2() === mk2(), mk3() === mk3(), T.same()].join(" ");
{
const outer = () => { const made = () => { function f() {} return f; }; return made() === made(); }; class A { m() { return function () {}; } static s = () => () => {}; } function decl() {} const readTwice = () => decl === decl; const self = function me() { return me; };
const hooks = (n) => { const f = () => {}; f.n = n; return f; }; const x = hooks(1), y = hooks(2); const a = new A(); const dyn = new Function('return function () {}'); const ev = (0, eval)('(() => () => 1)'); const set = new Set(); for (let i = 0; i < 3; i++) set.add(() => 1); const { factory } = { factory() { return () => {}; } }; const as = () => async () => {}; const g = () => function* () {}; const cl = () => class {};
module.exports = first + " | " + [outer(), a.m() === a.m(), A.s() === A.s(), readTwice(), self() === self(), x.n, y.n, x === y, dyn() === dyn(), ev() === ev(), set.size, factory() === factory(), as() === as(), g() === g(), cl() === cl(), dyn().prototype === dyn().prototype].join(' ');
}
