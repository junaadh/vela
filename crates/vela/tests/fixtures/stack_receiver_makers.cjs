// What a stack trace names the receiver of a method, as V8 does.
const at = () => new Error('x').stack.split('\n')[2].trim().replace(/ \(.*/, '');
function F() {} F.prototype = { m() { return at(); } };
console.log(new F().m());
class A {} class B extends A {} const b = new B(); B.prototype.m = F.prototype.m; console.log(b.m()); b.constructor = A; console.log(b.m());
Object.setPrototypeOf(b, F.prototype); console.log(b.m());
const q = Object.create(b); console.log(q.m());
console.log(Object.setPrototypeOf({}, b).m(), Object.setPrototypeOf([], b).m(), Object.setPrototypeOf(new Map(), b).m(), Object.setPrototypeOf([], F.prototype).m(), Object.setPrototypeOf(new Set(), F.prototype).m());
const n = Object.create(null); n.m = F.prototype.m; console.log(n.m());
const t = new F(); t[Symbol.toStringTag] = 'Tag'; console.log(t.m());
const F2 = function () {}; F2.prototype = F.prototype; console.log(new F2().m());
function G() {} G.prototype.m = F.prototype.m; delete G.prototype.constructor; console.log(new G().m()); G.prototype.constructor = 5; console.log(new G().m());
class L extends Array {} L.prototype.m = F.prototype.m; console.log(new L().m(), L.of(1).m());
class M extends Map {} M.prototype.m = F.prototype.m; console.log(new M().m());
class C { m() { return at(); } } console.log(new C().m(), Object.setPrototypeOf(new C(), F.prototype).m());
const o = new Object(); o.m = F.prototype.m; console.log(o.m());
const literal = { m: F.prototype.m }; console.log(literal.m(), [F.prototype.m][0]());
// Where the constructor is looked for, and when `new` is forgotten.
{
  const m = function () { return at(); };
  const p = (label, o) => { o.m = m; console.log(label, o.m()); };
  class A2 {}
  p('A.prototype', A.prototype); p('B.prototype', B.prototype); p('F.prototype', F.prototype);
  p('create({constructor:A})', Object.create({ constructor: A }));
  p('create(A.prototype) own ctor F', Object.assign(Object.create(A.prototype), { constructor: F }));
  p('literal tag', { [Symbol.toStringTag]: 'Tag' });
  p('create(proto tag)', Object.create({ [Symbol.toStringTag]: 'Tag' }));
  p('literal proto ctor', { __proto__: { constructor: A } });
  p('null proto own ctor', Object.assign(Object.create(null), { constructor: A }));
  p('F tag', Object.assign(new F(), { [Symbol.toStringTag]: 'Tag' }));
  p('B tag', Object.assign(new B(), { [Symbol.toStringTag]: 'Tag' }));
  p('create(F.prototype)', Object.create(F.prototype));
  p('setProto({}, F.prototype)', Object.setPrototypeOf({}, F.prototype));
  p('function own ctor', Object.assign(function q() {}, { constructor: A }));
  p('array own ctor tag', Object.assign([], { [Symbol.toStringTag]: 'Tag' }));
  p('math', Math); p('json', JSON); p('new Object', new Object()); p('new Object tag', Object.assign(new Object(), { [Symbol.toStringTag]: 'Tag' }));
  p('map tag', new Map()); p('promise', Promise.resolve()); p('error', new Error('e'));
  p('F', new F()); let x = new F(); x.constructor = A; p('F own ctor', x);
  x = new F(); Object.setPrototypeOf(x, A.prototype); p('F then setProto A', x);
  x = new F(); Object.setPrototypeOf(x, {}); p('F then setProto {}', x);
  x = new F(); x.constructor = A; Object.setPrototypeOf(x, {}); p('F own ctor setProto {}', x);
  x = new B(); p('B', x); x = new B(); x.constructor = A; p('B own ctor', x);
  x = new B(); Object.setPrototypeOf(x, {}); p('B setProto {}', x);
  x = new B(); Object.setPrototypeOf(x, F.prototype); p('B setProto F', x);
  x = new B(); x.constructor = A; Object.setPrototypeOf(x, {}); p('B own ctor setProto {}', x);
  x = {}; x.constructor = A; p('literal own ctor', x);
  x = { constructor: A }; p('literal ctor', x);
  x = Object.create(new F()); p('create(F inst)', x);
  x = new F(); delete x.m; x[1] = 2; for (let i = 0; i < 2000; i++) x['k' + i] = i; p('F dictionary', x);
  x = []; x.constructor = A; p('array own ctor', x);
  x = new Map(); x.constructor = A; p('map own ctor', x);
}
