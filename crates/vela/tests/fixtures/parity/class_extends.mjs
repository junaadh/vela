// Classes extending functions, expressions, built-ins and null.
const out = [];
const log = (...a) => out.push(a.join(" "));
{ const console = { log }; function F(x){ this.x = x; } F.prototype.hi = function(){ return "hi" + this.x; }; class G extends F { constructor(){ super(3); } } console.log(new G().hi(), new G() instanceof F); }
{ const console = { log }; const base = () => class { b() { return "b"; } }; class X extends base() {} console.log(new X().b()); }
{ const console = { log }; class Arr extends Array {} const a = new Arr(); a.push(1, 2); console.log(a.length, Array.isArray(a), a instanceof Arr, a.map(x=>x*2) instanceof Arr); }
{ const console = { log }; class M extends Map { get2(){ return this.get(1); } } const m = new M([[1, 2]]); console.log(m.get2(), m.size, m instanceof Map); }
{ const console = { log }; try { class Z extends 3 {} } catch (e) { console.log(e.constructor.name, e.message); } try { function Q(){}; Q.prototype = 3; class Z extends Q {} } catch (e) { console.log(e.constructor.name, e.message); } }
{ const console = { log }; class Arr extends Array { sum(){ return this.reduce((a,b)=>a+b,0); } } const a = Arr.from ? new Arr() : null; a.push(1,2,3); const m = a.map(x=>x*2); console.log(m instanceof Arr, m.sum(), a.filter(x=>x>1).length, a.concat([4]) instanceof Arr, [1,2].map(x=>x) instanceof Arr, a.length, JSON.stringify(a), Array.isArray(m), Object.keys(a).join());
class Arr2 extends Array { static get [Symbol.species]() { return Array; } } const b = new Arr2(); b.push(1); console.log(b.map(x=>x) instanceof Arr2, b instanceof Arr2);
class Arr3 extends Array { push(x){ return super.push(x * 10); } } const c = new Arr3(); c.push(2); console.log(c[0], c.length); }
{ const console = { log }; const N = class extends null { constructor() { return Object.create(N.prototype); } }; const n = new N(); console.log(String(Object.getPrototypeOf(N.prototype)), typeof n, Object.getPrototypeOf(N) === Function.prototype); }
out.join(" | ");
