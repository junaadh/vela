// What `constructor[Symbol.species]` makes array methods return (core-js checks it
// before it keeps the built-in `map` and `concat`).
const out=[]; const t=(n,f)=>{ let r; try{ r=f(); r=typeof r==='object'&&r? JSON.stringify(r): String(r);}catch(e){ r=e.name } out.push(n+': '+r) };
const make=C=>{ const a=[1,[2],3]; a.constructor=C; return a };
class Sub extends Array{}; const S=Symbol.species;
const calls={concat:a=>a.concat([4]),map:a=>a.map(x=>x),filter:a=>a.filter(Boolean),slice:a=>a.slice(0,2),splice:a=>a.splice(0,1),flat:a=>a.flat(),flatMap:a=>a.flatMap(x=>x),toSorted:a=>a.toSorted()};
for(const [n,f] of Object.entries(calls)){
  t(n+' species object',()=>f(make({[S]:function(len){ return {foo:1,len:arguments.length+':'+len} }})));
  t(n+' species null',()=>Array.isArray(f(make({[S]:null}))));
  t(n+' species undefined',()=>Array.isArray(f(make({[S]:undefined}))));
  t(n+' plain object',()=>Array.isArray(f(make({}))));
  t(n+' constructor undefined',()=>Array.isArray(f(make(undefined))));
  t(n+' constructor null',()=>f(make(null)));
  t(n+' constructor number',()=>f(make(1)));
  t(n+' species not constructor',()=>f(make({[S]:()=>[]})));
  t(n+' subclass',()=>f(Sub.from([1,2,3])) instanceof Sub);
  t(n+' Sub constructor on array',()=>f(make(Sub)) instanceof Sub);
  t(n+' getter order',()=>{ const log=[]; const a=[1]; Object.defineProperty(a,'constructor',{get(){log.push('c'); return {get [S](){log.push('s'); return Array}}}}); f(a); return log.join() });
}
t('prototype constructor changed',()=>{ const old=Array.prototype.constructor; Array.prototype.constructor={[S]:function(){return {p:1}}}; try { return [1].map(x=>x) } finally { Array.prototype.constructor=old } });
t('Array species changed',()=>{ const d=Object.getOwnPropertyDescriptor(Array,S); Object.defineProperty(Array,S,{configurable:true,get(){return function(){return {q:1}}}}); try { return [1].map(x=>x) } finally { Object.defineProperty(Array,S,d) } });
for(const C of [Array,Map,Set,Promise,RegExp,ArrayBuffer,Object.getPrototypeOf(Uint8Array)]) t(C.name+' species',()=>{ const d=Object.getOwnPropertyDescriptor(C,S); return [typeof d?.get,d?.get?.name,d?.set===undefined,d?.enumerable,d?.configurable,C[S]===C] });
out.join("\n");
