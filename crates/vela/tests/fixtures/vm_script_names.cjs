// A script's top-level names are its context's: other scripts, functions made earlier and
// the program see each write, and a script may run in several contexts.
const vm = require('vm');
const { inspect } = require('util');
const t = (name, f) => {
  let r;
  try { r = f(); } catch (e) { r = 'THROWS ' + e.name + ': ' + e.message; }
  console.log(name + ':', typeof r === 'string' ? r : inspect(r));
};
const ctx = () => vm.createContext({});
t('var shared', () => { const c = ctx(); vm.runInContext('var x=1; function f(){return x}', c); vm.runInContext('x=2', c); return vm.runInContext('f()', c); });
t('var from outside', () => { const c = ctx(); vm.runInContext('var x=1; function f(){return x}', c); c.x = 5; return c.f(); });
t('let shared', () => { const c = ctx(); vm.runInContext('let x=1; function f(){return x}', c); vm.runInContext('x=2', c); return vm.runInContext('f()', c); });
t('let written by closure', () => { const c = ctx(); vm.runInContext('let x=1; function f(){x++; return x}', c); c.f(); return vm.runInContext('x', c); });
t('rerun two contexts', () => { const s = new vm.Script('let k = name; function g(){return k}; g'); const a = vm.createContext({name:'a'}), b = vm.createContext({name:'b'}); const ga = s.runInContext(a), gb = s.runInContext(b); return [ga(), gb(), a.g === ga, ga === gb]; });
t('rerun var state', () => { const s = new vm.Script('var i = (typeof i === "undefined" ? 0 : i) + 1; i'); const a = ctx(); s.runInContext(a); s.runInContext(a); return s.runInContext(a); });
t('rerun let', () => { const s = new vm.Script('let q = 1'); const a = ctx(); s.runInContext(a); return s.runInContext(a); });
t('delete var', () => { const c = ctx(); return [vm.runInContext('var x=1; delete x', c), 'x' in c, vm.runInContext('y=1; delete y', c), 'y' in c]; });
t('func redefined', () => { const c = ctx(); vm.runInContext('function f(){return 1} function g(){return f()}', c); vm.runInContext('function f(){return 2}', c); return c.g(); });
t('class', () => { const c = ctx(); vm.runInContext('class A{ static m(){return new A().k} k=3 }', c); return [vm.runInContext('A.m()', c), 'A' in c]; });
t('const assign', () => vm.runInContext('const z=1; z=2', ctx()));
t('tdz', () => vm.runInContext('w; let w=1', ctx()));
t('tdz fn', () => vm.runInContext('function h(){return w} h(); let w=1', ctx()));
t('typeof tdz', () => vm.runInContext('typeof w; let w=1', ctx()));
t('failed let', () => { const c = ctx(); try { vm.runInContext('let u = (()=>{throw 1})()', c); } catch {} return vm.runInContext('u', c); });
t('redeclare', () => { const c = ctx(); vm.runInContext('let u = 1', c); return vm.runInContext('var u = 2', c); });
t('this', () => vm.runInContext('this.a = 1; (function(){return this.a})() + [this].length + (() => this.a)()', ctx()));
t('this in arrow/obj/tpl', () => { const c = vm.createContext({a:7}); return vm.runInContext('({m: this.a, t: `${this.a}`, f: (() => this.a)(), g(){ return this === globalThis }}).t', c); });
t('strict this', () => vm.runInContext('"use strict"; (function(){return this})()', ctx()));
t('completion', () => [vm.runInThisContext('1; var a1 = 2'), vm.runInThisContext('if(1){3}'), vm.runInThisContext('for (var i1=0;i1<3;i1++) i1'), vm.runInThisContext('do { 4; break } while(0)'), vm.runInThisContext('')]);
t('fn toString', () => vm.runInContext('function ff( a ){ return a } ff.toString()', ctx()));
t('html comment', () => vm.runInThisContext('1 <!-- x'));
t('octal', () => vm.runInThisContext('010'));
t('hashbang', () => vm.runInThisContext('#!x\n5'));
t('enumerate', () => { const c = ctx(); vm.runInContext('var a=1; let b=2; function d(){}; e=3; globalThis.f=4', c); return c; });
t('global keys', () => vm.runInContext('var a=1; Object.keys(globalThis)', ctx()));
t('gopd', () => vm.runInContext('var a=1; Object.getOwnPropertyDescriptor(globalThis,"a")', ctx()));
t('globalThis tag', () => vm.runInContext('Object.prototype.toString.call(globalThis)', ctx()));
t('ext', () => { const e = {w:3}; const f = vm.compileFunction('w++; return w', [], {contextExtensions:[e]}); return [f(), e.w]; });
t('fn ctor', () => { const c = vm.createContext({k:9}); return vm.runInContext('new Function("return k")()', c); });
t('patterns', () => { const c = ctx(); vm.runInContext('let {a, b: [d = () => 1, ...e], ...r} = {a: 1, b: [undefined, 2, 3], z: 4}; var {length: n, m = class {}} = "abc"; const [k = function () {}] = []', c); return vm.runInContext('[a, d.name, e, r, n, m.name, k.name]', c); });
t('loops', () => { const c = ctx(); vm.runInContext('for (var i of [1, 2]) var j = i; for (var k in {x: 1}); for (var l = 0, o = 5; l < 3; l++);', c); return c; });
t('closures', () => { const c = ctx(); vm.runInContext('const fs = []; for (let i = 0; i < 3; i++) fs.push(() => i); { let q = 5; var g = () => q }', c); return vm.runInContext('[fs.map(f => f()), g(), typeof q]', c); });
t('hidden global', () => { const c = vm.createContext({ v: 1 }); const f = vm.runInContext('(function () { return v })', c); const before = [f(), f()]; vm.runInContext('let v = 2', c); return [before, f(), c.v]; });
t('main realm', () => { globalThis.hid = 1; const f = () => hid; f(); f(); vm.runInThisContext('let hid = 2; const fixed = 3; function made() { return hid++ }'); const r = [f(), globalThis.hid, made(), f(), vm.runInThisContext('hid + fixed')]; try { vm.runInThisContext('fixed = 1'); } catch (e) { r.push(e.message); } return r; });
t('strict', () => vm.runInContext('"use strict"; undeclared = 1', ctx()));
t('strict var', () => vm.runInContext('"use strict"; var s = 1; s = 2; s', ctx()));
t('repeated', () => vm.runInContext('var f = 1; function f() {} function f() { return 2 } typeof f', ctx()));
t('getter', () => { let n = 0; const c = vm.createContext({ get x() { return ++n; } }); return vm.runInContext('x; x; [x, typeof x]', c); });
t('timers', () => { const c = vm.createContext({ setTimeout, Promise, log: (...a) => console.log('later', ...a) }); vm.runInContext('var w = 1; setTimeout(() => log(w, typeof process), 1); Promise.resolve().then(() => { w = 2 }); (async () => { await 1; await 2; log("async", w, typeof process) })()', c); return c.w; });
t('deleted var', () => { const c = ctx(); return [vm.runInContext('var x = 1; x = 2; [delete x, x, typeof x, "x" in globalThis, globalThis.x]', c), 'x' in c, vm.runInContext('x', c)]; });
t('written once deleted', () => { const c = ctx(); return [vm.runInContext('var x = 1; delete x; x = 7; [x, delete x, x]', c), c.x]; });
t('deleted property', () => { const c = vm.createContext({ z: 1 }); return [vm.runInContext('y = 1; [delete y, typeof y, delete z, typeof z]', c), Object.keys(c)]; });
t('deleted function', () => { const c = ctx(); return [vm.runInContext('function q() {} [delete q, typeof q]', c), typeof c.q]; });
t('declared again', () => { const c = ctx(); return [vm.runInContext('var x = 1; delete x; x', c), vm.runInContext('var x; x', c), 'x' in c]; });
t('deleted through globalThis', () => vm.runInContext('var x = 1; [delete globalThis.x, typeof x, globalThis.x]', ctx()));
t('function conflict', () => { const c = ctx(); vm.runInContext('let taken', c); try { vm.runInContext('let fresh; function taken() {}', c); } catch (e) { console.log(e.message); } return vm.runInContext('typeof fresh', c); });

// A name `Object.prototype` has: the main context gets a property of its own.
{
  const { runInThisContext, runInContext, createContext } = require('vm');
  console.log(runInThisContext('var __proto__ = 2; __proto__'), Object.hasOwn(globalThis, '__proto__'));
  console.log(runInThisContext('var valueOf; typeof valueOf'), Object.hasOwn(globalThis, 'valueOf'));
  const context = createContext({});
  console.log(runInContext('var toString = 3; var valueOf; [toString, typeof valueOf]', context), Object.keys(context));
}
