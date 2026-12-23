// Reflect.construct: the order it reads in, and new.target.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.map(String).join(' ')) };
const t = (n, f) => { try { console.log(n, JSON.stringify(f())); } catch (e) { console.log(n, e.name, e.message); } }; class K { constructor(...a) { this.a = a; this.nt = new.target && new.target.name; } } class N {} function F(...a) { return { a, nt: new.target && new.target.name }; }
t('order', () => { const seen = []; const args = { get length() { seen.push('len'); return 2; }, get 0() { seen.push('0'); return F(1).nt === undefined; }, get 1() { seen.push('1'); return 1; } }; class P {} const nt = new Proxy(P, { get(o, k) { seen.push('nt ' + String(k)); return Reflect.get(o, k); } }); const r = Reflect.construct(K, args, nt); return [seen, r.a]; });
t('getter calls', () => Reflect.construct(F, { length: 1, get 0() { return F(2).nt === undefined; } }));
t('same', () => [Reflect.construct(K, [1, 2]), Reflect.construct(K, [1], K), Reflect.construct(K, [1], N) instanceof N, Reflect.construct(K, [1], N).nt]);
t('holes', () => Reflect.construct(K, [1, , 3]).a.map((x) => x === undefined));
t('builtin', () => [Reflect.construct(Array, [3]).length, Reflect.construct(Date, [0]).getTime(), Reflect.construct(Map, [[[1, 2]]]).size, Reflect.construct(Array, [], N) instanceof N, Array.isArray(Reflect.construct(Array, [], N)), Reflect.construct(String, ['ab']).length, Reflect.construct(Promise, [() => {}]) instanceof Promise]);
t('returns prim', () => { function G() { this.x = 1; return 5; } return Reflect.construct(G, []); });
t('no proto', () => { function G() {} G.prototype = 5; return Object.getPrototypeOf(Reflect.construct(G, [])) === Object.prototype; });
for (const [n, a] of [['not ctor', [() => {}, []]], ['not nt', [K, [], () => {}]], ['num', [5, []]], ['async', [async () => {}, []]]]) t(n, () => Reflect.construct(...a));
t('proxy', () => Reflect.construct(new Proxy(K, { construct(o, a, nt) { return { a, same: nt === o }; } }), [1, 2]));
t('abstract nt', () => { class A { constructor() { this.n = new.target.name; } } class B extends A {} return [Reflect.construct(B, []), Reflect.construct(A, [], B), Reflect.construct(B, [], N)]; });
}
module.exports = lines.join('\n').trimEnd();
