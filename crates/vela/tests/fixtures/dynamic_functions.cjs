'use strict';
// Functions of every kind made from source text, and what such text may not do.
{
const GF=Object.getPrototypeOf(function*(){}).constructor,AGF=Object.getPrototypeOf(async function*(){}).constructor,AF=Object.getPrototypeOf(async()=>{}).constructor;
const t = (n, f) => { try { console.log(n, f()); } catch (e) { console.log(n, e.name); } };
t('g',()=>[...new GF('a','b','yield a;yield b')(1,2)]);t('gs',()=>GF('a','yield a').toString());t('ags',()=>AGF('a','yield a').toString());t('afs',()=>AF('a','await a').toString());
t('name',()=>[GF().name,AGF().name,AF().name,GF().hasOwnProperty('prototype')]);
t('bad',()=>GF('yield','1'));t('bad2',()=>GF('){}, function*(','1'));t('bad3',()=>Function('/*','*/){'));t('bad4',()=>AF('await','1'));t('f',()=>Function('a,b','c','return a+b+c')(1,2,3));
t('new',()=>{class X extends GF{};const x=new X('yield 1');return [x instanceof X,[...x()]]});
t('newf',()=>{class X extends Function{};const x=new X('return 1');return [x instanceof X,x()]});
t('proto',()=>[Object.getPrototypeOf(GF)===Function,GF.length,GF.name,AGF.length,AF.length]);
t('super',()=>GF('super()'));t('strict',()=>Function('"use strict"; with(a){}'));t('nl',()=>Function('a //','return 1')(1));t('html',()=>Function('-->','')+'');
t('order',()=>{const l=[];try{new GF({toString(){l.push(1);return 'a'}},{toString(){l.push(2);return 'yield 1'}})}catch{}return l});t('sym',()=>GF(Symbol()));
}
{
const t=(n,f)=>{try{console.log(n,f())}catch(e){console.log(n,e.name)}};
t('re',()=>Function('return /}/.test("}")')());t('tpl',()=>Function('return `a}${"`"}`')());t('b1',()=>Function('}, function(){'));t('b2',()=>Function('}); console.log("ran"); (function(){'));t('p2',()=>Function('a){}); console.log("ran2"); (function(','')) ;t('c',()=>Function('/*','')) ;t('d',()=>Function('a=")"','b=`)`','return a+b')());t('u',()=>Function('é','return é')(3));t('e',()=>Function()+'');t('n',()=>Function('a','')+'');t('tr',()=>Function('// }')());t('--',()=>Function('a','}//')) ;t('cmt',()=>Function('/*}*/return 5')());
const {AsyncIteratorPrototype:x}={AsyncIteratorPrototype:Object.getPrototypeOf(Object.getPrototypeOf(Object.getPrototypeOf((async function*(){})())))};
(async()=>{const l=[];const f=x[Symbol.asyncDispose];console.log(f.name,f.length,await f.call({}));console.log(await f.call({return(...a){l.push(a.length);return Promise.resolve(4)}}),l);
for(const o of [{return(){throw 5}},{return(){return Promise.reject(6)}},{return:7},undefined])await Promise.resolve().then(()=>f.call(o)).catch(e=>console.log('rej',e instanceof Error?e.name:e));
{await using g=(async function*(){try{yield 1}finally{console.log('closed')}})();await g.next();}
t('rc',()=>Reflect.construct(TypeError,[],Object.assign(function(){}.bind(),{prototype:null})) instanceof TypeError);
})();}
for (const make of [() => Function('a){}); (function(', ''), () => Function('}, function(){'), () => Function('/*', '*/){'), () => Function('}); globalThis.ran = 1; (function(){')]) {
  try { make(); } catch (error) { console.log(error.name, globalThis.ran); }
}
