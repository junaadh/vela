'use strict';
// Sorted: Vela lists the prototype's own names in another order than Node.
// What each method of Date.prototype says of a receiver that is no Date.
const names=Object.getOwnPropertyNames(Date.prototype).filter(n=>n!=='constructor').sort();
const recvs={obj:{},undef:undefined,nul:null,num:5,str:'s',bool:true,fn:function f(){},cls:new (class Foo{})(),arr:[1,2],sym:Symbol('q'),big:1n,proxy:new Proxy(new Date(0),{}),nullproto:Object.create(null),dateproto:Object.create(Date.prototype),re:/a/,date:Date.prototype,anon:()=>1,cls2:class K{},boxed:new Number(3),err:new Error('e'),map:new Map(), tag:{[Symbol.toStringTag]:'Zed'}};
for(const n of [...names, Symbol.toPrimitive]){const f=Date.prototype[n]; const out=[]; for(const [k,r] of Object.entries(recvs)){try{f.call(r, n===Symbol.toPrimitive?'number':1);out.push(k+':ok')}catch(e){out.push(k+':'+e.constructor.name+' '+e.message)}} console.log(String(n)+' | '+out.join(' | '))}
