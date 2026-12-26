// What only a check of the whole program finds: each case's message and where its caret is.
const vm = require('vm');
const u = String.fromCharCode(92) + 'u';
const cases = [
  'let a; let a;', '{ let a; var a; }', '{ function f() {} let f; }', 'function f(a) { let a; }', '(a) => { let a; }',
  'try {} catch (e) { let e; }', 'try {} catch ([e]) { var e; }', 'try {} catch (e) { var e; }', 'switch (0) { case 1: let a; case 2: let a; }',
  'switch (0) { case 1: let a; default: var a; }', 'for (let a of []) { var a; }', 'for (let a;;) { var a; }', 'for (let a, a;;) ;', 'for (let let of []) ;',
  '"use strict"; { function f() {} function f() {} }', '{ function f() {} function f() {} }', '{ async function f() {} function f() {} }',
  'l: l: ;', 'l: { l: ; }', '"use strict"; l: function f() {}', 'while (0) function f() {}',
  'class A { constructor() {} constructor() {} }', 'class A { get constructor() {} }', 'class A { static prototype() {} }', 'class A { static prototype; }',
  'class A { constructor; }',
  'class A { static { await; } }', 'class A { static { return; } }', 'class A { static { let a; var a; } }',
  `v${u}0061r a;`, `({ g${u}0065t a() {} })`, `class A { st${u}0061tic m() {} }`, `({ sup${u}0065r: 1 })`, `class A { sup${u}0065r() {} #cl${u}0061ss; }`,
  '({ async\nm() {} })', 'for (let a = 0\n;) ;', '"use strict"; eval = 1', '"use strict"; (arguments) => 1', '"use strict"; 010', '`\\8`', 'new.target', 'function f() { new.target = 1 }',
  '({ __proto__: 1, "__proto__": 2 })', '(a, a) => 1', 'function f(a, [a]) {}', 'break', 'continue', 'l: { continue l; }',
  '{ using [a] = b; }', '({ a: 1n, 2n: 3 })',
  '{ function f(){} async function f(){} }', '{ async function f(){} async function f(){} }', '{ function f(){} function* f(){} }', '{ let f; function f(){} }', '{ class f{} function f(){} }', '{ function f(){} class f{} }', '{ function f(){} var f; }',
  'switch(0){case 1: async function f(){} function f(){} }', 'try{}catch({e}){for(var e of []);}', 'try{}catch(e){for(var e of []);}', 'try{}catch([e]){{var e}}', 'try{}catch([e]){ {function e(){}} }', '(a)=>{function a(){}}', 'function g(){ let f; function f(){} }', 'function g(){ function f(){} function* f(){} }',
];
for (const code of cases) {
  try {
    new vm.Script(code, { filename: 'case.js' });
    console.log(JSON.stringify(code), 'fine');
  } catch (error) {
    const caret = error.stack.split('\n').find((line) => /^\s*\^+$/.test(line)) ?? '';
    console.log(JSON.stringify(code), error.name + ': ' + error.message, caret.search(/\S/), caret.trim().length);
  }
}
