// The `this` of indirect eval code, what is its own, and the value of a `with`.
const run = eval;
const text = (value) => (value === globalThis ? 'global' : String(value));
console.log(text(run('this')), text(run('"use strict"; this')), text(run('"use strict"; (() => this)()')), text(run('(function () { "use strict"; return this })()')));
console.log(run('var a1 = 1; let b1 = 2; typeof b1'), typeof a1, typeof b1);
console.log(run('"use strict"; var a2 = 1; function f2() {} typeof a2 + typeof f2'), typeof a2, typeof f2);
console.log(run('{ function g1() {} } typeof g1'), typeof g1);
const makes = 'let n = 0; () => ++n';
const [one, two] = [run(makes), run(makes)];
console.log(one(), one(), two());
for (const code of ['new.target', 'super.x', 'super()', 'let a1; var a1', 'let b1; b1 = 5']) {
  try { console.log(run(code)); } catch (error) { console.log(error.name, error.message); }
}
const [f, g] = [new Function('return this'), new Function('return this')];
console.log(f === g, f.name, f() === globalThis, new Function('a', 'b', 'return a + b')(1, 2));
for (const code of [
  '1; with ({}) { }', '2; with ({}) { 3 }', '4; with ({ x: 5 }) x', '6; do { 7; with ({}) { break } 8 } while (false)',
  '6; do { 7; with ({}) { 9; continue } 8 } while (false)', '1; with ({}) with ({}) ;', '1; with ({}) { var undefined }',
]) console.log(eval(code), run(code));
