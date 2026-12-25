// `module.stripTypeScriptTypes`: what is blanked, where a `;` goes, and what is refused.
const { stripTypeScriptTypes } = require('node:module');

const programs = [
  'let a: number = 1 as any, b = a!, c = <T,>(x: T) => x;',
  'function f(this: X, a?: number, ...b: any[]): asserts a is 1 {}',
  'function f(a: 1): void; function f(a) {}',
  'import type a from "a"; import { type b, c } from "b"; export { c, type d };',
  'interface A { a: 1 } declare let b; declare global {} namespace C { type D = 1 }',
  // Characters keep their length, in UTF-8 and in UTF-16.
  'let a: "\u{e9}\u{65e5}\u{1f600}\t" = 1',
  // A statement that ended by its types alone.
  'foo()\ntype A = 1\n(1)',
  'foo()\ntype A = 1;\ntype B = 1\n[1]',
  'foo();\ntype A = 1\n(1)',
  'foo()\ntype A = 1\n++b',
  'x as any\n(1)',
  'if (1) type A = 1; else interface B {}',
  // Class members.
  'class A { x\n private *y() {} readonly [z] = 1; public static in }',
  'class A { get: 1\n x?: 2; y!: 3; declare z: 4; [k: string]: any }',
  'abstract class A<T> extends B<T> implements C, D { abstract a(): 1; override b() {} private\n c }',
  '(class implements A {})',
  // A line break may not come before these.
  'let f = (x): \n T => 1',
  'let f = async <\n T>(x) => 1',
  // More than types.
  'enum A {}',
  'let a = 1;\n\n\tenum B {\n\t\tC,\n\t}\nfoo()',
  'class A { constructor(private x = 1) {} }',
  'namespace A { let x }',
  'enum A {}\nmodule B {}',
  'import a = b.c',
  'export = a',
  'let a = <any>b',
  // Not TypeScript.
  'let x\nlet x: = 1',
  'return 1',
  'with (a) {}',
  'let \u{65e5}: any = ;\r\nfoo()\r\n',
];
for (const program of programs) {
  console.log(JSON.stringify(program));
  try {
    console.log('  ', JSON.stringify(stripTypeScriptTypes(program)));
  } catch (error) {
    console.log('  ', error.name, error.code, Object.keys(error));
    console.log(error.stack.split('\n    at ')[0].replace(/^/gm, '   | '));
  }
}

const calls = [
  ['let a: 1', { sourceUrl: 'a.ts' }],
  ['let a: 1', { mode: 'strip', sourceMap: false }],
  ['enum A {}', { sourceUrl: 'a.ts' }],
  [1],
  ['', null],
  ['', { mode: 'transform' }],
  ['', { sourceMap: true }],
  ['', { sourceUrl: 1 }],
];
for (const call of calls) {
  try {
    console.log(JSON.stringify(stripTypeScriptTypes(...call)));
  } catch (error) {
    console.log(error.name, error.code, error.message, error.stack.split('\n')[0]);
  }
}
console.log(stripTypeScriptTypes.name, stripTypeScriptTypes.length);
