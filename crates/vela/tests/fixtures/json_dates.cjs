// JSON.stringify of dates, plain and changed, and of other objects with a prototype of their own.
const d=new Date(0),p=x=>{try{console.log(x())}catch(e){console.log(e.name,e.message)}};
p(()=>JSON.stringify(d));p(()=>JSON.stringify({a:d,b:[d,new Date(NaN)]}));class D extends Date{};p(()=>JSON.stringify([new D(5)]));
p(()=>JSON.stringify({a:Object.create(Date.prototype)}));p(()=>JSON.stringify([Object.create({x:1}),new Map([[1,2]]),new (class A{y=2})]));
const e=new Date(1);e.extra=1;p(()=>JSON.stringify([e]));const own=new Date(2);own.toJSON=()=>'own';p(()=>JSON.stringify({own}));
p(()=>JSON.stringify(Object.create(null)));p(()=>JSON.stringify([d],null,1));p(()=>JSON.stringify({a:d,c:1},['a']));
const t=Date.prototype.toISOString;Date.prototype.toISOString=()=>'patched';p(()=>JSON.stringify([d]));Date.prototype.toISOString=t;p(()=>JSON.stringify([d]));
Date.prototype.toJSON=()=>'json';p(()=>JSON.stringify({d}));const c={};c.c=c;p(()=>JSON.stringify(c).length);p(()=>JSON.stringify([1,'é',"\u{1F600}"]));
// toJSON of its own, inherited, a getter, not a function, and put on a prototype and taken away.
p(()=>JSON.stringify({toJSON(){return 'mine'},a:1}));p(()=>JSON.stringify({toJSON:1,a:1}));p(()=>JSON.stringify([{get toJSON(){return ()=>'got'}}]));
p(()=>JSON.stringify(Object.create({toJSON:()=>'inherited'})));const l=[1];l.toJSON=()=>'list';p(()=>JSON.stringify(l));p(()=>JSON.stringify([l]));
p(()=>JSON.stringify(new Proxy({a:1},{get:(t,k)=>k==='toJSON'?()=>'proxy':t[k]})));
for(const proto of [Array.prototype,Object.prototype]){proto.toJSON=function(){return 'all'};p(()=>JSON.stringify({a:1})+JSON.stringify([1]));delete proto.toJSON;p(()=>JSON.stringify({a:1})+JSON.stringify([1]))}
Object.setPrototypeOf(Array.prototype,{toJSON:()=>'above',__proto__:Object.prototype});p(()=>JSON.stringify([1])+JSON.stringify({a:[2]}));
