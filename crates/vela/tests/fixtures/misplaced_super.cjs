// Where `super` can be: anywhere else it is an error of the whole text, before any of it runs.
const cases = {
 asMethodDefault: 'class A extends Object { m(a = super.x) {} }',
 setterParam: 'class A extends Object { constructor() { super(); ({ set m(a = super()) {} }); } }',
 methodKeyProp: 'class A { m() { return { [super.x]() {} }; } }',
 methodKeyTop: '({ [super.x]() {} })',
 heritageTop: 'class A extends super.x {}',
 privateField: 'class A extends Object { #x = super(); }',

 fnInCtor: 'class A extends Object { constructor() { super(); function f() { super(); } } }',
 fnExpr: 'class A extends Object { constructor() { super(); (function () { super(); }); } }',
 arrow: 'class A extends Object { constructor() { (() => super())(); } }',
 arrowInFn: 'class A extends Object { constructor() { super(); function f() { () => super(); } } }',
 fnParam: 'class A extends Object { constructor() { super(); function f(a = super()) {} } }',
 gen: 'class A extends Object { constructor() { super(); (function* () { super(); }); } }',
 asyncFn: 'class A extends Object { constructor() { super(); (async function () { super(); }); } }',
 objMethod: 'class A extends Object { constructor() { super(); ({ m() { super(); } }); } }',
 getter: 'class A extends Object { constructor() { super(); ({ get m() { super(); } }); } }',
 method: 'class A extends Object { m() { super(); } }',
 field: 'class A extends Object { x = super(); }',
 fieldInner: 'class A extends Object { constructor() { super(); class B { x = super(); } } }',
 fieldArrow: 'class A extends Object { constructor() { super(); class B { x = () => super(); } } }',
 staticBlock: 'class A extends Object { constructor() { super(); class B { static { super(); } } } }',
 computedKey: 'class A extends Object { constructor() { class B { [super()]() {} } } }',
 heritage: 'class A extends Object { constructor() { class B extends super() {} } }',
 innerBase: 'class A extends Object { constructor() { super(); class B { constructor() { super(); } } } }',
 innerDerived: 'class A extends Object { constructor() { super(); class B extends Object { constructor() { super(); } } } }',
 base: 'class A { constructor() { super(); } }',
 ctorParam: 'class A extends Object { constructor(a = super()) {} }',
 topFn: 'function f() { super(); }',
 top: 'super();',
 propInFn: 'class A extends Object { constructor() { super(); function f() { super.x; } } }',
 propInFnInMethod: 'class A { m() { function f() { return super.x; } } }',
 propSetInFn: 'class A { m() { function f() { super.x = 1; } } }',
 propCallInFn: 'class A { m() { (function () { super.x(); }); } }',
 propIndexInFn: 'class A { m() { (function () { super["x"]; }); } }',
 propInArrow: 'class A { m() { return () => super.x; } }',
 propInObjMethod: 'class A { m() { return { n() { return super.x; } }; } }',
 propInFnInObj: '({ m() { function f() { super.x; } } })',
 propInObjFnValue: '({ m: function () { super.x; } })',
 propInField: 'class A { x = super.y; }',
 propInFnInField: 'class A { x = function () { super.y; }; }',
 propInStatic: 'class A { static { function f() { super.y; } } }',
 propTop: 'super.x;',
};
const vm = require('node:vm');
for (const [name, text] of Object.entries(cases)) {
  const ways = { script: () => new vm.Script(text), sloppy: () => new Function(text), eval: () => (0, eval)('(function () {' + text + '})') };
  const said = Object.entries(ways).map(([way, run]) => { try { run(); return way + ' ok'; } catch (error) { return way + ' ' + error.name + ': ' + error.message; } });
  console.log(name, said.join(' | '));
}
