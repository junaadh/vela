// Names that a function's parameters read and its body declares; a function expression's own name.
const t=(n,f)=>{let r;try{r=f()}catch(e){r=e.name+': '+e.message}console.log(n,JSON.stringify(r))};
let z='o';
t('pat',()=>{function f({a}={a:z}){var z=5;return [a,z]}return f()});
t('patlet',()=>{function f({a}={a:z},b=()=>z){let z=5;return [a,z,b()]}return f()});
t('patfn',()=>{function f({a}={a:z},b=()=>z){function z(){};return [a,z.name,typeof z,b()]}return f()});
t('patarrow',()=>{const f=([a]=[z],b=()=>z)=>{var z=1;{let z=2;z++}const g=()=>z++;g();return [a,z,b(),{z}]};return f()});
t('args',()=>{function f(a=z){var z=5;return [a,z,arguments.length]}return f()});
t('same',()=>{function f({a}={a:1}){var a;return a}return f()});
t('ctor',()=>{class C{constructor({a}={a:z}){var z=1;this.r=[a,z]}}return new C().r});
t('evalbody',()=>{function f({a}={a:z}){var z=1;eval('z=2;'+'');return [a,z,eval('z'+'')]}return f()});
t('own',()=>(function g(){'use strict';g=1})());
t('own2',()=>(function g(){g++;g+=2;[g]=[1];return typeof g})());
t('own3',()=>{class K{static m(){K=1}}K.m()});
t('with',()=>{with({}){nofn(1)}});
t('with2',()=>{with({fa:1}){fa(1)}});
