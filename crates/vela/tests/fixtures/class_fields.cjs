// A class's fields are defined, not assigned: no setter, read-only property or `set` trap of what
// is there or inherited sees them, and what cannot be defined is told at the field's value.
const shown = (n, f) => {
  let r;
  try {
    r = f();
  } catch (e) {
    // Where it was thrown, without the file's place.
    r = e.name + ': ' + e.message + ' @' + e.stack.split('\n').find((l) => l.includes('class_fields.cjs')).replace(/.*class_fields.cjs:?/, '').replace(')', '');
  }
  console.log(n, '=>', r);
};
{
  const t = shown;
t('setter on own prototype',()=>{ let hit=0; class F{ i=9 } Object.defineProperty(F.prototype,'i',{set(v){hit++},get(){return 'got'},configurable:true}); const f=new F(); return [hit,f.i,Object.hasOwn(f,'i')].join() });
t('read-only on own prototype',()=>{ class F{ i=9 } Object.defineProperty(F.prototype,'i',{value:1,writable:false}); return new F().i });
t('accessor in the base',()=>{ let hit=0; class A{ set i(v){hit++} } class B extends A{ i=9 } const b=new B(); return [hit,b.i].join() });
t('base returns a frozen object',()=>{ class A{ constructor(){ return Object.freeze({}) } } class B extends A{ i=9 } return new B().i });
t('base returns a sealed object that has it',()=>{ class A{ constructor(){ return Object.seal({i:1}) } } class B extends A{ i=9 } return new B().i });
t('read-only own, configurable',()=>{ class A{ constructor(){ Object.defineProperty(this,'i',{value:1,configurable:true}) } } class B extends A{ i=9 } return JSON.stringify(Object.getOwnPropertyDescriptor(new B(),'i')) });
t('base returns a proxy',()=>{ const log=[]; class A{ constructor(){ return new Proxy({}, {defineProperty(t,k,d){log.push('define '+String(k)+' '+JSON.stringify(d));return Reflect.defineProperty(t,k,d)},set(t,k,v){log.push('set '+String(k));return Reflect.set(t,k,v)}}) } } class B extends A{ i=9; ['c'+1]=2; 'd e'=3 } new B(); return log.join(' | ') });
t('computed',()=>{ let hit=0; class F{ ['i']=9 } Object.defineProperty(F.prototype,'i',{set(v){hit++}}); const f=new F(); return [hit,f.i].join() });
t('no value',()=>{ let hit=0; class A{ set i(v){hit++} } class B extends A{ i } const b=new B(); return [hit,Object.hasOwn(b,'i')].join() });
t('__proto__ field',()=>{ class F{ ['__proto__']=9; } const f=new F(); return [Object.hasOwn(f,'__proto__'),f.__proto__].join() });
t('__proto__ plain field',()=>{ class F{ __proto__=9; } const f=new F(); return [Object.hasOwn(f,'__proto__'),f.__proto__].join() });
t('static with a setter in the base',()=>{ let hit=0; class A{ static set i(v){hit++} } class B extends A{ static i=9 } return [hit,B.i].join() });
t('static name',()=>{ class A{ static name=5; static length='x' } return [A.name,A.length].join() });
t('Object.prototype setter',()=>{ let hit=0; Object.defineProperty(Object.prototype,'zz',{set(v){hit++},configurable:true}); class F{ zz=1 } const f=new F(); const r=[hit,f.zz].join(); delete Object.prototype.zz; return r });
t('after many',()=>{ let hit=0; class F{ i=9 } for(let k=0;k<200;k++) new F(); Object.defineProperty(F.prototype,'i',{set(v){hit++}}); const f=new F(); return [hit,f.i].join() });

}
{
  const t = shown;
const own=(o,k)=>JSON.stringify(Object.getOwnPropertyDescriptor(o,k));
t('array index',()=>{ class A extends Array{ 0='x'; 2='z'; foo=1 } const a=new A(); return [a.length,a.join('-'),a.foo,Object.keys(a)].join('|') });
t('array length',()=>{ class A extends Array{ length=3 } const a=new A(); return a.length });
t('array computed',()=>{ let k=1; class A extends Array{ [k]='q' } const a=new A(5); return a.length+a.join() });
t('returns a function',()=>{ class A{ constructor(){ return function f(){} } } class B extends A{ name='n'; length=7; z=1 } const f=new B(); return [f.name,f.length,f.z,own(f,'name')].join() });
t('returns an arrow',()=>{ class A{ constructor(){ return ()=>1 } } class B extends A{ z=1; prototype=2 } const f=new B(); return [f.z,f.prototype].join() });
t('returns a class',()=>{ class Z{} class A{ constructor(){ return Z } } class B extends A{ prototype=2 } return new B().prototype });
t('trap refuses',()=>{ class A{ constructor(){ return new Proxy({}, {defineProperty(){return false}}) } } class B extends A{ i=9 } return new B() });
t('trap throws',()=>{ class A{ constructor(){ return new Proxy({}, {defineProperty(){throw new RangeError('no')}}) } } class B extends A{ i=9 } return new B() });
t('trap lies',()=>{ class A{ constructor(){ return new Proxy(Object.freeze({}), {defineProperty(){return true}}) } } class B extends A{ i=9 } return new B() });
t('proxy without trap',()=>{ const o={}; class A{ constructor(){ return new Proxy(o,{}) } } class B extends A{ i=9; [Symbol.for('s')]=1; 5='f' } new B(); return own(o,'i')+Object.keys(o)+Reflect.ownKeys(o).length });
t('proxy of a function',()=>{ function g(){} class A{ constructor(){ return new Proxy(g,{}) } } class B extends A{ i=9 } return new B().i });
t('nested proxy',()=>{ const log=[]; class A{ constructor(){ return new Proxy(new Proxy({}, {defineProperty(t,k,d){log.push(k);return Reflect.defineProperty(t,k,d)}}),{}) } } class B extends A{ i=9; j=this.i+1 } const b=new B(); return b.j+log.join() });
t('typed array',()=>{ class A extends Uint8Array{ 0=300; foo=2 } const a=new A(2); return [a[0],a.foo].join() });
t('names',()=>{ const s=Symbol('sy'); class F{ a=()=>1; ['b'+1]=function(){}; [s]=class{}; 'c d'=()=>1; 3=()=>1 } const f=new F(); return [f.a.name,f.b1.name,f[s].name,f['c d'].name,f[3].name].join() });
t('frozen on second field',()=>{ class F{ a=Object.preventExtensions(this);
   bcd = 5 } return new F() });
t('frozen computed',()=>{ class F{ a=Object.preventExtensions(this);
   ['x'+1] = 5 } return new F() });
t('sealed accessor',()=>{ class A{ constructor(){ Object.defineProperty(this,'q',{get(){return 1}}) } } class B extends A{ q=2 } return new B() });
t('accessor configurable',()=>{ class A{ constructor(){ Object.defineProperty(this,'q',{get(){return 1},configurable:true}) } } class B extends A{ q=2 } return own(new B(),'q') });
t('twice',()=>{ class F{ a=1; a=2; ['a']=3 } return own(new F(),'a') });
t('order',()=>{ class A{ x=1; y=2 } class B extends A{ y=3; z=4; x=5 } return JSON.stringify(new B()) });
t('not enumerable before',()=>{ class A{ constructor(){ Object.defineProperty(this,'q',{value:1,configurable:true,writable:true}) } } class B extends A{ q=2 } return own(new B(),'q') });
t('writable false, same',()=>{ class A{ constructor(){ Object.defineProperty(this,'q',{value:1}) } } class B extends A{ q=1 } return own(new B(),'q') });
t('module ns',()=>{ class A{ constructor(){ return globalThis } } class B extends A{ zzq=1 } new B(); const r=own(globalThis,'zzq')+(typeof zzq); delete globalThis.zzq; return r });

}
{
  const t = shown;
const g={h(){return 1},k:{m(){return 2}}}, fz=()=>Object.freeze({}), y=5;
class Z{ constructor(){ return Object.freeze({}) } }
t('lit',()=>{ class B extends Z{ abc = 1 } new B() });
t('none',()=>{ class B extends Z{ abc } new B() });
t('ident',()=>{ class B extends Z{ abc = y } new B() });
t('call',()=>{ class B extends Z{ abc = fz() } new B() });
t('method',()=>{ class B extends Z{ abc = g.h() } new B() });
t('method2',()=>{ class B extends Z{ abc = g.k.m() } new B() });
t('member',()=>{ class B extends Z{ abc = g.k } new B() });
t('index',()=>{ class B extends Z{ abc = g['k'] } new B() });
t('binary',()=>{ class B extends Z{ abc = y + 1 } new B() });
t('new',()=>{ class B extends Z{ abc = new Map() } new B() });
t('arrow',()=>{ class B extends Z{ abc = () => 1 } new B() });
t('fn',()=>{ class B extends Z{ abc = function(){} } new B() });
t('object',()=>{ class B extends Z{ abc = { q: 1 } } new B() });
t('array',()=>{ class B extends Z{ abc = [1] } new B() });
t('cond',()=>{ class B extends Z{ abc = y ? 1 : 2 } new B() });
t('and',()=>{ class B extends Z{ abc = y && 2 } new B() });
t('paren',()=>{ class B extends Z{ abc = (y) } new B() });
t('neg',()=>{ class B extends Z{ abc = -y } new B() });
t('assign',()=>{ let q; class B extends Z{ abc = q = 4 } new B() });
t('this',()=>{ class B extends Z{ abc = this } new B() });
t('computed key',()=>{ class B extends Z{ ['a'+y] = 1 } new B() });
t('string key',()=>{ class B extends Z{ 'x y' = 1 } new B() });
t('second',()=>{ class A{ constructor(){ return Object.seal({a:1}) } } class B extends Z{ a = 1; bb = 2 } new B() });
t('static',()=>{ class B { static a = Object.freeze(this); static bb = 22 } });
t('static none',()=>{ class B { static a = Object.freeze(this); static bb } });
t('class',()=>{ class B extends Z{ abc = class{} } new B() });
t('regexp',()=>{ class B extends Z{ abc = /x/ } new B() });
t('optional',()=>{ class B extends Z{ abc = g?.k?.m() } new B() });
t('optional member',()=>{ class B extends Z{ abc = g?.k } new B() });
t('optional method',()=>{ class B extends Z{ abc = g?.h() } new B() });
t('optional call',()=>{ class B extends Z{ abc = fz?.() } new B() });
t('optional index',()=>{ class B extends Z{ abc = g?.['k'] } new B() });
t('optional long',()=>{ class B extends Z{ abc = g?.k.m() } new B() });
t('optional last',()=>{ class B extends Z{ abc = g?.k?.m } new B() });

}
