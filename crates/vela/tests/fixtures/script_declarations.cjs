// Names that classic scripts of one global declare twice, or that are fixed on it.
const vm=require('vm');
const e=(f)=>{try{return String(f())}catch(x){return x.name+': '+x.message}};
const t=(...codes)=>{let r;for(const c of codes)r=e(()=>vm.runInThisContext(c));console.log(codes.join(' | '),'=>',r)};
const ev=(...codes)=>{let r;for(const [k,c] of codes)r=e(()=>k?(0,eval)(c):vm.runInThisContext(c));console.log('eval',JSON.stringify(codes),'=>',r)};
ev([0,'let e1=1'],[1,'var e1=2']);ev([0,'let e2=1'],[1,'function e2(){}']);ev([0,'let e3=1'],[1,'let e3=5; e3']);ev([1,'var e4=1'],[0,'let e4=2']);
ev([1,'function NaN(){}']);t('function NaN(){}');t('function undefined(){}','1');
Object.defineProperty(globalThis,'f1',{value:1});Object.defineProperty(globalThis,'f2',{value:1,writable:true,enumerable:true});
t('function f1(){}');ev([1,'function f1(){}']);t('function f2(){}; typeof f2');t('var f1; f1');
t('let {d1,x:[d2]}={d1:1,x:[2]}','let d2');t('let [d3]=[1]','d3');t('for(var k1=0;k1<1;k1++){var k2}','let k2');t('{function k3(){}}','let k3');
t('let z1=1,z2=2; let z3','let y1; var z3, z2','typeof y1');t('let b2=(()=>{throw new Error("x")})()','typeof b2');t('let b3=(()=>{throw new Error("x")})()','b3=1');
t('let r1=1; typeof r1','(function(){ return r1 })()');t('"a1b2".match(/(\\d)b/); let g1; RegExp.$1');
const c=vm.createContext({q:1});const tc=(...s)=>{let r;for(const x of s)r=e(()=>vm.runInContext(x,c));console.log('ctx',s.join(' | '),'=>',r)};
tc('let q=2; q','q');tc('let undefined');tc('var c1=1','let c1=2; c1');tc('let c2','let c2');tc('let c3','var c3');tc('function NaN(){}');tc('let c4=1','function c4(){}');
const d=vm.createContext(vm.constants.DONT_CONTEXTIFY);for(const s of ['let undefined','var h=1','let h','let i','let i'])console.log('dc',s,e(()=>vm.runInContext(s,d)));
const s=new vm.Script('let once=1');console.log(e(()=>s.runInThisContext()),e(()=>s.runInThisContext()));
t('let a1=1','let a1=2');t('let a2=1','var a2=2');t('let a3=1','function a3(){}');t('const a4=1','a4=2');
t('var a5=1','let a5=2');t('function a6(){}','let a6');t('globalThis.a7=1','let a7=2; a7+globalThis.a7');t('class A8{}','class A8{}');
t('let undefined');t('let a9; var z9=1','let q9=5; let a9','typeof q9');t('var a10=1','var a10; a10');
t('Object.defineProperty(globalThis,"a11",{value:1})','let a11');t('Object.defineProperty(globalThis,"a12",{value:1})','function a12(){}');
t('let b1=(()=>{throw new Error("x")})()','b1');t('let b2=(()=>{throw new Error("x")})()','let b2=1');
{const c=vm.createContext({});for(const s of ['let a=1','let a=2','var a'])try{console.log(s,vm.runInContext(s,c))}catch(e){console.log(s,e.name,e.message)}}
for (const code of ['function g(){return 1} function g(){return 2} g()', '"use strict"; function x3(){return 1} function x3(){return 2} x3()', '5; function x6(){} function x6(){}', 'var x1=5; function x1(){} function x1(){} typeof x1']) {
  console.log(code, '=>', e(() => vm.runInThisContext(code)), e(() => (0, eval)(code)));
}
