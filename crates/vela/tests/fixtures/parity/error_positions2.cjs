const out = []; const show = (...parts) => out.push(parts.join(" ")); const u = undefined, o = { a: undefined, f: 1, n: null };
const t = (n, f) => { try { f(); show(n, 'none'); } catch (e) { show(n, '|', e.message, '|', (e.stack.split('\n').find(l => l.includes('pos.js')) || '').replace(/.*pos\.js:/, '')); } };

class P { #p; #m() {} static r(z) { return z.#p; } static c(z) { return z.#p(); } static w(z) { z.#p = 1; } static u(z) { z.#p += 1; } }
const f = () => undefined, arr = [1], fz = Object.freeze({ q: 1 }), g = { get x() { return o.a.y; }, set x(v) { v.q.r; }, m() { return o.a.z; }, ['c' + 1]() { null.k; } };
class H { get a() { return null.k; } set a(v) { null.k; } static get b() { return null.k; } static s() { null.k; } i() { null.k; } fld = () => null.k; #pm() { null.k; } pp() { this.#pm(); } }
const T = (n, h) => { try { h(); show(n, 'none'); } catch (e) { show(n, '|', e.message, '|', e.stack.split('\n').filter(l => l.includes('error_positions2.cjs')).slice(0, 3).map(l => l.trim().replace(/\(?[^ (]*error_positions2\.cjs:/, '@').replace(')', '')).join(' < ')); } };

T('compound store', () => { 'use strict'; fz.q += 1; });
T('compound op', () => { let s = 1n; s += o.f; });


T('update store', () => { 'use strict'; fz.q++; });
T('update sym', () => { let s = Symbol(); s++; });


T('computed call', () => o['nope'](1));
T('computed call var', () => { const k = 'no'; o[k](1); });
T('call result', () => f()());
T('call result member', () => f().x);
T('paren call', () => (o.nope)());
T('iife', () => (() => { null.k; })());
T('fn iife', () => (function q() { null.k; })());
T('spread call', () => o.nope(...arr));
T('spread nonfn', () => u(...arr));

T('opt', () => o.nn?.x + o?.a.b);


T('priv read', () => P.r({}));
T('priv call', () => P.c({}));
T('priv write', () => P.w({}));

T('getter', () => g.x);
T('setter', () => { g.x = 1; });


T('cls getter', () => new H().a);
T('cls setter', () => { new H().a = 1; });
T('static getter', () => H.b);
T('static method', () => H.s());
T('method', () => new H().i());

T('private method', () => new H().pp());
T('neg sym', () => -Symbol());
T('plus sym', () => +Symbol());
T('binary sym', () => 1 + Symbol());
T('less sym', () => 1 < Symbol());


T('undeclared call', () => missing());
T('undeclared assign', () => { 'use strict'; missing2 = 1; });
T('undeclared only', () => missing);


T('for of undefined', () => { for (const a of u) ; });
T('nested destr', () => { const { a: { b } } = o; });

T('destr call', () => { const { x } = f(); });
T('destr assign', () => { let x; ({ x } = o.a); });
T('arr undef', () => { const [x] = u; });

T('obj param', () => (function w({ x, y }) { return x; })());
T('default param', () => ((x = o.a.b) => x)());
T('multi line', () => o
  .a
  .b);
T('throw new line', () => {
  const e = new Error('made here');
  throw e;
});
T('new class ctor throws', () => { class K { constructor() { null.k; } } new K(); });
T('new extends', () => { class K extends H { constructor() { super(); null.k; } } new K(); });
T('extends undefined', () => { class K extends u {} });
T('extends num', () => { class K extends o.f {} });
T('cb', () => arr.map((x) => x.y.z));
T('cb sort', () => [2, 1].sort((a, b) => a.q.w));
T('cb replace', () => 'a'.replace(/a/, () => null.k));
module.exports = out.join("\n");
