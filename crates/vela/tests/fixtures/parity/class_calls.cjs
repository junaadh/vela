// Classes called without `new`: directly, as methods and callbacks, through `call`, `apply`
// and `bind`; and the built-in ones that allow it.
const out = [];
const console = { log: (...parts) => out.push(parts.map((part) => (typeof part === 'object' ? JSON.stringify(part) : String(part))).join(' ')) };
{
const t = (n, f) => { try { console.log(n, f()); } catch (e) { console.log(n, e.name + ': ' + e.message); } };
class A { constructor(x) { this.x = x; } static make() { return this.call({}, 1); } } class E extends A { } class C { }
t('A()', () => A()); t('A.call', () => A.call({}, 1)); t('A.apply', () => A.apply({}, [1])); t('E.call', () => E.call({}, 1)); t('refl', () => Reflect.apply(A, {}, [1]));
t('bind', () => A.bind({})(1)); t('map', () => [1].map(A)); t('spread', () => A(...[1])); t('make', () => A.make()); t('C.call', () => C.call({})); t('sort', () => [2, 1].sort(C)); t('then', () => { const o = { A }; return o.A(1); });
t('opt', () => A?.(1)); t('anon', () => (class { })()); t('tag', () => A`x`); t('Err.call', () => Error.call({}, 'm').message); t('Map.call', () => Map.call({})); t('Arr.call', () => Array.call({}, 3).length); t('Date', () => typeof Date.call({}));
t('replace', () => 'a'.replace(/a/, C)); t('newcall', () => new C.call()); t('cb', () => Array.from([1], C));
t('proto', () => A.prototype.constructor.call({}, 2)); t('fnproto', () => Function.prototype.call.call(A, {}, 1)); t('super', () => { class Z extends A { constructor() { super(1); A.call(this, 2); } } return new Z(); });
}
{
const t = (n, f) => { try { console.log(n, f()); } catch (e) { console.log(n, e.name + ': ' + e.message); } };
t('g', () => globalThis.Error('x').message); t('o', () => { const o = { Error, Array, Date, String, Symbol, Map, K: class K { }, get G() { return class G { }; } }; const r = [o.Error('m').message, o.Array(2).length, typeof o.Date(), o.String(1), typeof o.Symbol()]; try { o.K(); } catch (e) { r.push(e.message); } try { o.Map(); } catch (e) { r.push(e.message); } try { o.K(...[1]); } catch (e) { r.push(e.message); } return r.join('|'); });
class A { constructor(x) { this.x = x; } } const src = { get v() { new A(1); return 5; }, valueOf() { new A(2); return 6; } };
class B extends A { constructor() { super(src.v); } } t('getter arg', () => new B().x);
class C extends A { constructor() { super(+src); } } t('valueOf arg', () => new C().x);
class D extends A { constructor() { super(...[src.v]); } } t('spread arg', () => new D().x);
class E extends A { constructor() { super(new A(3)); } } t('new arg', () => new E().x.x);
class F extends A { constructor() { const mk = () => super(9); mk(); } } t('arrow', () => new F().x);
t('refl', () => Reflect.construct(B, [], A) instanceof A); t('reflnt', () => Reflect.construct(A, [src.v]).x);
const pa = new Proxy(A, {}); t('proxy', () => new pa(1).x); t('proxycall', () => pa(1)); class PA extends pa { constructor() { super(4); } } t('proxyext', () => new PA().x);
const ba = A.bind(null, 8); t('bound', () => new ba().x); t('boundspread', () => new ba(...[1]).x); class BA extends Object { constructor() { super(); this.q = 1; } } t('obj', () => new BA().q);
t('from', () => Array.from.call(A, [1, 2]).constructor.name); t('of', () => Array.of.call(A, 1, 2).x); t('species', () => { class M extends Array { } return [new M(1, 2, 3).map((x) => x * 2) instanceof M, M.from([1]).length]; });
t('promise', () => { class P extends Promise { } return P.resolve(1) instanceof P && P.resolve(1).then(() => 1) instanceof P; });
const { inherits } = require('util'); function Old() { A.call(this); } inherits(Old, A); t('inherits', () => new Old());
const EE = require('events'); function Em() { EE.call(this); } inherits(Em, EE); t('ee', () => new Em().listenerCount('x'));
const { Readable, Writable } = require('stream'); function Rd() { Readable.call(this); } inherits(Rd, Readable); t('stream', () => new Rd().readable);
}
{
const t = (n, f) => { try { console.log(n, f()); } catch (e) { console.log(n, e.name + ': ' + e.message); } };
t('gs', () => globalThis.Error(...['x', { cause: 2 }]).cause); t('te', () => { const n = { TypeError }; const e = n.TypeError('q'); return [e instanceof TypeError, e.message, e.stack.split('\n')[1].replace(/\(?\/.*\//, '')].join(); });
t('Err.call', () => Error.call({}, 'm').message); t('Date.call', () => typeof Date.call({})); t('Date.apply', () => typeof Date.apply(null, [])); t('Str.call', () => String.call({}, 5)); t('Num', () => Number.call(3, '4')); t('Obj', () => Object.call(1, 'a').length); t('Reg', () => RegExp.call({}, 'a').source); t('Fn', () => Function.call({}, 'return 4')()); t('Arr', () => Array.apply({}, [1, 2]).length);
t('named', () => { const X = class { }; X(); }); t('dflt', () => (class { })()); t('nm', () => [(class { }).name, new (class { })().constructor.name].join('|'));
}
module.exports = out.join('\n');
