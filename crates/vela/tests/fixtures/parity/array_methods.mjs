// Arrays that change while a method runs, proxies for arrays, and argument counts.
const out = [];
const t = (name, f) => {
  let shown;
  try {
    const value = f();
    shown = Object.is(value, -0) ? "-0" : typeof value === "string" || (typeof value === "object" && value !== null) ? JSON.stringify(value) : String(value);
  } catch (error) {
    shown = error.name;
  }
  out.push(name + " => " + shown);
};
t('lio -0',()=>[1].lastIndexOf(1,-0)); t('lio undef',()=>[1,2,1].lastIndexOf(1,undefined)); t('lio',()=>[1,2,1].lastIndexOf(1)); t('lio -5',()=>[1].lastIndexOf(1,-5)); t('lio empty',()=>[].lastIndexOf(1)); t('lio len',()=>[].lastIndexOf.length);
function F(n){ this.n=arguments.length+':'+n } t('of',()=>Array.of.call(F,1,2)); t('of inst',()=>Array.of.call(F,1) instanceof F); t('of nonctor',()=>Array.of.call({},1)); class Sub extends Array{} t('of sub',()=>Sub.of(1,2) instanceof Sub&&Sub.of(7).length);
for(const [n,f] of Object.entries({map:(a,c)=>a.map(c),filter:(a,c)=>a.filter(c),forEach:(a,c)=>a.forEach(c),some:(a,c)=>a.some(c),every:(a,c)=>a.every(c),find:(a,c)=>a.find(c),findIndex:(a,c)=>a.findIndex(c),findLast:(a,c)=>a.findLast(c),flatMap:(a,c)=>a.flatMap(c),reduce:(a,c)=>a.reduce((p,x)=>(c(x),p+1),0),reduceRight:(a,c)=>a.reduceRight((p,x)=>(c(x),p+1),0)})) {
 t(n+' grows',()=>{const a=[1,2];let k=0;const r=f(a,x=>{k++; if(k<50)a.push(9); return n==='every'});return [r,k,a.length]});
 t(n+' shrinks',()=>{const a=[1,2,3,4];let k=0;const r=f(a,x=>{k++; a.length=2; return n==='every'});return [r,k,r&&r.length]});
 t(n+' deletes',()=>{const a=[1,2,3];let k=0;const r=f(a,x=>{k++; delete a[1]; return n==='every'});return [r,k]}); }
t('flat species len',()=>{let l; const a=[1,[2]]; a.constructor={[Symbol.species]:function(...x){l=x; return []}}; a.flat(); return l});
t('concat frozen result',()=>{const a=[1]; a.constructor={[Symbol.species]:function(){return Object.freeze([])}}; return a.concat(1)});
t('map frozen result',()=>{const a=[1]; a.constructor={[Symbol.species]:function(){return Object.freeze([])}}; return a.map(x=>x)});
t('species order',()=>{const l=[]; const a=[1]; a.constructor={get [Symbol.species](){l.push('s');return Array}}; a.map(x=>l.push('cb')); return l});
t('proxy map',()=>{const l=[]; const p=new Proxy([1,2],{get(t,k){l.push('get '+String(k));return t[k]},has(t,k){l.push('has '+String(k));return k in t}}); const r=p.map(x=>x*2); return [l,r]});
for(const [n,f] of Object.entries({slice:p=>p.slice(1),push:p=>[p.push(5),p.length],pop:p=>p.pop(),indexOf:p=>p.indexOf(2),includes:p=>p.includes(2),join:p=>p.join(),concat:p=>p.concat([3]),splice:p=>[p.splice(0,1),p.length],filter:p=>p.filter(x=>x>1),sort:p=>p.sort((a,b)=>b-a),reverse:p=>p.reverse(),shift:p=>[p.shift(),p.length],unshift:p=>[p.unshift(0),p.length],flat:p=>p.flat(),spread:p=>[...p],from:p=>Array.from(p),lastIndexOf:p=>p.lastIndexOf(2),at:p=>p.at(-1),fill:p=>p.fill(0),copyWithin:p=>p.copyWithin(0,1),toSorted:p=>p.toSorted(),json:p=>JSON.stringify(p),outer:p=>[0].concat(p)})) t('proxy '+n,()=>f(new Proxy([1,2],{})));
t('splice undef',()=>[1,2].splice(0,undefined)); t('splice none',()=>[1,2].splice()); t('splice one',()=>[1,2].splice(0)); t('toSpliced undef',()=>[1,2].toSpliced(0,undefined)); t('toSpliced none',()=>[1,2].toSpliced()); t('toSpliced one',()=>[1,2].toSpliced(0));
t('sort species',()=>{const a=[2,1]; a.constructor={get [Symbol.species](){throw 1}}; a.slice=()=>{throw 2}; a.sort(); a.copyWithin(0,1); a.unshift(3); return [...a]});
class AB extends ArrayBuffer{}; t('ab species',()=>new AB(4).slice(1) instanceof AB); t('ab ctor',()=>{const b=new ArrayBuffer(4); b.constructor={[Symbol.species]:ArrayBuffer}; return b.slice(1).byteLength}); t('ab same',()=>{const b=new ArrayBuffer(4); b.constructor={[Symbol.species]:function(){return b}}; return b.slice(1)}); t('ab small',()=>{const b=new ArrayBuffer(4); b.constructor={[Symbol.species]:function(){return new ArrayBuffer(1)}}; return b.slice(1)});
for(const k of Object.getOwnPropertyNames(Array.prototype).sort()) if(typeof Array.prototype[k]==='function'&&k!=='constructor'&&k!=='toLocaleString') t('length '+k,()=>Array.prototype[k].length);

const P=()=>{const a=[1,2];return [new Proxy(a,{}),a]};
t('set0',()=>{const [p,a]=P();p[0]=5;return a});t('set2',()=>{const [p,a]=P();p[2]=5;return a});t('len0',()=>{const [p,a]=P();p.length=1;return a});t('lenup',()=>{const [p,a]=P();p.length=4;return a});t('del',()=>{const [p,a]=P();delete p[0];return a});t('named',()=>{const [p,a]=P();p.x=4;return a.x});
t('spread',()=>[...P()[0]]);t('spreadcall',()=>Math.max(...P()[0]));t('destr',()=>{const [x,y]=P()[0];return [x,y]});t('forof',()=>{const r=[];for(const x of P()[0])r.push(x);return r});t('iter',()=>[...P()[0][Symbol.iterator]()]);t('values',()=>[...P()[0].values()]);t('keys',()=>Object.keys(P()[0]));t('in',()=>2 in P()[0]);t('Reflect.set',()=>{const [p,a]=P();return [Reflect.set(p,0,9),a]});t('obj',()=>{const o={};const p=new Proxy(o,{});p.a=1;p.a=2;return o});t('nested',()=>{const [p,a]=P();const q=new Proxy(p,{});q[0]=7;q.length=1;return a});t('log',()=>{const l=[];const p=new Proxy([1],{set(t,k,v,r){l.push(['set',k,v]);return Reflect.set(t,k,v,r)},defineProperty(t,k,d){l.push(['def',k,d]);return Reflect.defineProperty(t,k,d)},getOwnPropertyDescriptor(t,k){l.push(['gopd',k]);return Reflect.getOwnPropertyDescriptor(t,k)}});p.push(4);return l});
t('map.set',()=>new Map(new Proxy([[1,2]],{})).size);t('Set',()=>new Set(P()[0]).size);t('apply',()=>Math.max.apply(null,P()[0]));t('entries',()=>Object.entries(P()[0]));t('tostr',()=>String(P()[0]));
out.join("\n");
