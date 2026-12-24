'use strict';
// The length, name, flags and prototype of what every program can reach.
const seen=new Map(),out=[];
const show=(v)=>typeof v==='function'?'fn':typeof v==='object'&&v?'obj':typeof v==='symbol'?String(v):typeof v+':'+String(v).slice(0,60);
function walk(o,path){if(seen.has(o))return;seen.set(o,path);
 
 out.push(path+' proto '+(Object.getPrototypeOf(o)===null?'null':seen.get(Object.getPrototypeOf(o))||'?')+' ext '+Object.isExtensible(o)+' tag '+Object.prototype.toString.call(o));
 for(const k of Reflect.ownKeys(o).sort((a,b)=>String(a)<String(b)?-1:1)){if(path==='global'&&(typeof k==='string'&&(/^(process|global|globalThis|navigator|localStorage|sessionStorage|crypto|performance)$/.test(k))))continue;
  let d=Object.getOwnPropertyDescriptor(o,k);const p=path==='global'?String(k):path+'.'+String(k);
  out.push(p+' '+(d.writable?'w':'-')+(d.enumerable?'e':'-')+(d.configurable?'c':'-')+(d.get?' get':'')+(d.set?' set':'')+('value' in d?' '+show(d.value):''));
  for(const [n,v] of [['',d.value],['<get>',d.get],['<set>',d.set]])if(v&&(typeof v==='object'||typeof v==='function'))walk(v,p+n);}}
walk(Object.prototype,'Object.prototype');walk(Function.prototype,'Function.prototype');
for(const k of ['AggregateError','Array','ArrayBuffer','AsyncDisposableStack','Atomics','BigInt','BigInt64Array','Boolean','DataView','Date','DisposableStack','Error','EvalError','FinalizationRegistry','Float64Array','Function','Iterator','JSON','Map','Math','Number','Object','Promise','Proxy','RangeError','Reflect','RegExp','Set','SharedArrayBuffer','String','SuppressedError','Symbol','TypeError','Uint8Array','WeakMap','WeakRef','WeakSet'])walk(globalThis[k],k);
const G=Object.getPrototypeOf;
walk(G(function*(){}).constructor,'GeneratorFunction');walk(G(async()=>{}).constructor,'AsyncFunction');walk(G(async function*(){}).constructor,'AsyncGeneratorFunction');
walk(G(G(async function*(){}).prototype),'AsyncGenProto');walk(G([][Symbol.iterator]()),'ArrayIterator');walk(G(new Map().entries()),'MapIterator');walk(G(new Set().entries()),'SetIterator');
walk(G(''[Symbol.iterator]()),'StringIterator');walk(G('a'.matchAll(/a/g)),'RegExpStringIterator');walk(G([].values().map(x=>x)),'IteratorHelper');walk(G(Iterator.from({next(){}})),'WrapForValid');walk(G(Int8Array),'TypedArray');
console.log(out.filter((line)=>!/^Error\.prepareStackTrace|^AsyncDisposableStack.*asyncDispose/.test(line)).join('\n'));
const o={[Symbol.toPrimitive](h){console.log('hint',h);return 1}};new Date(o);new Date({valueOf(){console.log('v');return 1},toString(){console.log('s');return '2'}});Date(o);new Date(o,1);
