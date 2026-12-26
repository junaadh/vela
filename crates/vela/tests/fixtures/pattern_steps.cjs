// Array patterns: when the iterator is closed, in which order targets, keys, values and defaults
// are evaluated, and what a name reads before it has a value.
{
const vm=require('vm');
const t=(s)=>{try{return String(vm.runInThisContext(s))}catch(e){return e.name+': '+e.message}};
var x=0;
console.log(t('var x=0;(function(x=x){return "ran"})()'), t('(function(x=y,y=1){return "ran"})()'), t('((x=x)=>"ran")()'), t('(function(a,x=x){return "ran"})(1)'),t('(function(x=x){return typeof x})(5)'));
console.log(t('let q="o"; var p; for (let q of (p=function(){return typeof q},[])); p()'));
console.log(t('for (let q2 of [q2]) ;'), t('for (let q3 in {q3}) ;'));
console.log(t('(function(){var [a=a]=[]; return a})()'), t('(function(){let [a=a]=[]; return a})()'),t('(function(){let {b=b}={}; return b})()'));

}
{
const o=[];
const t=(f)=>{try{return String(f())}catch(e){return e.name+': '+e.message}};
o.push(t(()=>(function(a=()=>b,b=1){return a()})()), t(()=>((f=()=>f)=>f()===f)()), t(()=>(function(a=()=>a,b=2){b=3;return typeof a()})()));
o.push(t(()=>new (class{constructor(a=()=>b,b=7){this.v=a()}})().v), t(()=>(function(a=()=>c,b=1){var c=5; return a()})()));
let g; g=()=>{}; o.push(g.name); let h; h??=class{}; o.push(h.name); let k={}; k.z=()=>{}; o.push(JSON.stringify(k.z.name)); let w; (w)=function(){}; o.push(JSON.stringify(w.name)); let q; q=(()=>{}); o.push(q.name); [q]=[()=>{}]; o.push(JSON.stringify(q.name)); [q=()=>{}]=[]; o.push(q.name); ({q=()=>{}}={}); o.push(q.name); ({z:q=function(){}}={}); o.push(q.name); q||=0; q=null; q??=function(){}; o.push(q.name);
let c; c=class{static name='own'}; o.push(c.name); c=class{static x=this.name}; o.push(c.x);
console.log(o.join(' | '));
}
{
const o=[];const mk=()=>{const l=[];return [l,{[Symbol.iterator](){l.push('iter');return {next(){l.push('next');return{done:false,value:undefined}},return(){l.push('return');return{}}}}}]};
const run=(n,f)=>{const [l,it]=mk();let r;try{r=f(it,l)}catch(e){r='threw '+(e&&e.message||e)}console.log(n,l.join(','),String(r))};
const boom=()=>{throw 'boom'};
run('decl default',it=>{let [a=boom()]=it});
run('param default',it=>{(([a=boom()])=>{})(it)});
run('assign default',it=>{let a;[a=boom()]=it});
run('assign target',it=>{[({})[boom()]]=it});
run('order',(it,l)=>{const t=()=>(l.push('t'),{set x(v){l.push('set')}});[t().x,t()[(l.push('k'),'x')]]=it});
run('setter throws',(it,l)=>{[{set x(v){throw 'set'}}.x]=it});
run('setter throws dflt',(it,l)=>{[{set x(v){throw 'set'}}.x=1]=it});
run('nested',(it,l)=>{let a;[[a]]=it});
run('nested decl',(it,l)=>{let [[a]]=it});
run('nested decl {}',(it,l)=>{let [{a}]=it});
run('rest target',(it,l)=>{let n=0;[...({})[boom()]]={[Symbol.iterator](){return{next(){l.push('n');return{done:n++>2}},return(){l.push('return')}}}}});
run('gen decl',(it,l)=>{function*g(){let [a=yield]=it} const i=g();i.next();return JSON.stringify(i.return(7))});
run('gen assign',(it,l)=>{function*g(){let a;[a=yield]=it} const i=g();i.next();return JSON.stringify(i.return(7))});
run('gen throw',(it,l)=>{function*g(){let a;[a=yield]=it} const i=g();i.next();return JSON.stringify(i.throw('T'))});
run('for of assign',(it,l)=>{for([({})[boom()]] of [it]);});
run('plain',(it,l)=>{let a,b;[a,b]=it});
run('plain decl',(it,l)=>{let [a,b]=it});
run('const tdz',(it,l)=>{[c]=it; const c=1});
run('obj order',(it,l)=>{const s={get a(){l.push('get a')}}; const t=()=>(l.push('t'),{set x(v){l.push('set')}});({a:t()[(l.push('k'),'x')]}=s)});

}
