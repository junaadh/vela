const CR = String.fromCharCode(13);
const t=(n,f)=>{try{console.log(n,String(f()))}catch(e){console.log(n,e.name+': '+e.message)}};
const it={[Symbol.iterator](){return{next(){return{done:false,value:undefined}}}}}, arr=[undefined], obj={};
t(1,()=>{let [{a}]=it}); t(2,()=>{let [{a}]=arr}); t(4,()=>{let {b:{a}}=obj}); t(7,()=>{(([{a}])=>{})(arr)}); t(8,()=>{(function([{a}]){})(it)}); t(9,()=>{for(const [{a}] of [arr]);}); t(11,()=>{let [[a]]=it}); t(12,()=>{let [[a,b],c]=[5]}); t(15,()=>{for(const [k,[a]] of new Map([[1,2]]));});
t('c1',()=>{c=1; const c=2}); t('c2',()=>{c++; const c=2}); t('c3',()=>{const c=2; c=3}); t('c4',()=>{c=(console.log('rhs'),1); const c=2}); t('c5',()=>{c+=1; const c=2}); t('c6',()=>{const f=()=>{c=5}; f(); const c=2});t('c7',()=>{const f=()=>{c=5}; const c=2; f()});
t('b',()=>JSON.stringify([{1n:2},{0x10n:3},Object.keys({12345678901234567890n:1})])); t('b2',()=>{let {1n:z}=[5,6];return z}); t('b3',()=>{class A{1n(){return 4} static 2n=7; get 3n(){return 9}} return [new A()[1](),A[2],new A()[3]]});t('b4',()=>{let {1n:z,...r}={1:2,3:4};return z+JSON.stringify(r)});

// `caller` and `arguments`: only an ordinary sloppy function lets them be read.
for (const [n, f] of [['sloppy', function () {}], ['strict', function () { 'use strict'; }], ['arrow', () => {}], ['class', class {}], ['generator', function* () {}], ['method', { m() {} }.m], ['async', async function () {}], ['bound', function () {}.bind()], ['prototype', Function.prototype], ['built in', Math.max]]) {
  t(n + ' caller', () => f.caller); t(n + ' arguments', () => f.arguments); t(n + ' write', () => { f.caller = 1; return f.caller; });
}
// `using` in a loop: a binding for each turn, at the top level too.
const made = []; const held = (k) => ({ k, [Symbol.dispose]() { made.push(k); } });
const readers = []; for (using x of [held(1), held(2)]) readers.push(function () { return x.k; });
t('using', () => readers.map((read) => read()) + ' ' + made);
t('using names', () => { using f = Object.assign(() => {}, { [Symbol.dispose]() {} }), g = null; return f.name; });
t('using in its head', () => { for (using x of [x]) ; });
// Defaults that name later parameters, and the count of what was given.
t('count', () => [((a = () => b, b = arguments.length) => [a(), b])(), (function (a = 1, b = () => b) { return arguments.length; })(1, 2, 3), (function (a = () => b, b = arguments.length) { return [a(), b]; })(undefined)]);
// Optional calls keep `this`.
const o = { b() { return this.v; }, v: 42 };
t('calls', () => [(o?.b)?.(), (o.b)?.(), o?.b?.(), (o?.b)()]);
class Base { m() { return this.v; } } class Derived extends Base { v = 7; m() { return super.m?.(); } }
t('super call', () => new Derived().m());
// A template's lines end in line feeds, whatever the file has.
t('lines', () => JSON.stringify((0, eval)('((s) => [s[0], s.raw[0]])`a' + CR + 'b' + CR + String.fromCharCode(10) + 'c`')));
t('lines plain', () => JSON.stringify((0, eval)('`a' + CR + 'b${1}' + CR + String.fromCharCode(10) + String.fromCharCode(92) + 'r' + String.fromCharCode(92) + 'x41' + CR + '`')));
t('escape', () => { const tag = (s) => [s[0], s.raw[0]]; return JSON.stringify([tag`\8`, tag`\01`]); });
t('chained tags', () => { const seen = []; const tag = (s) => (seen.push(s[0]), tag); tag`x``y``z`; return seen; });
{
  let x = 'outside', read; try { throw []; } catch ([_ = read = () => x]) { let x = 'inside'; } t('catch', () => read());
}
t('with', () => { const a = new Uint8Array(new ArrayBuffer(4, { maxByteLength: 8 })); return a.with(0, { valueOf() { a.buffer.resize(2); return 9; } }); });
t('with out', () => { const a = new Uint8Array(new ArrayBuffer(4, { maxByteLength: 8 })); return a.with(3, { valueOf() { a.buffer.resize(2); return 9; } }); });
for(const v of [1,'a',null,undefined,true,1n,[1],()=>{},new Map,new Proxy({},{})])t('p',()=>{const p=Object.getPrototypeOf({__proto__:v});return p===v||p===Object.prototype});
delete Object.prototype.__proto__; t('del',()=>{const q={a:1},o={__proto__:q,b:2};return [Object.getPrototypeOf(o)===q,Object.keys(o)]});
