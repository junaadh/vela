// `super()` missing, late or repeated, what a derived constructor returns, and patterns that
// read nothing: messages and positions.
const out = [];
const show = (...parts) => out.push(parts.map((part) => (typeof part === 'object' ? JSON.stringify(part) : String(part))).join(' '));
{
class A { constructor(x) { this.x = x; } }
const t = (n, f) => { try { const r = f(); show(n, 'ok', r); } catch (e) { show(n, e.name + ': ' + e.message); } };
let ran = 0; class C { constructor() { ran++; } }
class Twice extends C { constructor() { super(); super(); } }
t('twice', () => new Twice()); show('ran', ran);
class Never extends A { constructor() { } }
t('never', () => new Never());
class Before extends A { constructor() { this.y = 1; super(); } }
t('before', () => new Before());
class RetObj extends A { constructor() { return { own: 1 }; } }
t('retobj', () => new RetObj());
class RetUndef extends A { constructor() { return undefined; } }
t('retundef', () => new RetUndef());
class RetPrim extends A { constructor() { return 1; } }
t('retprim', () => new RetPrim());
class RetPrim2 extends A { constructor() { super(1); return 1; } }
t('retprim2', () => new RetPrim2());
class Arrow extends A { constructor() { const f = () => super(5); f(); this.z = 1; } }
t('arrow', () => new Arrow().x);
class ArrowTwice extends A { constructor() { const f = () => super(5); f(); f(); } }
t('arrowtwice', () => new ArrowTwice());
class ArrowThis extends A { constructor() { const f = () => this; f(); super(); } }
t('arrowthis', () => new ArrowThis());
class ArrowAfter extends A { constructor() { const f = () => this.x; super(8); this.v = f(); } }
t('arrowafter', () => new ArrowAfter().v);
class Cond extends A { constructor(c) { if (c) super(3); } }
t('cond1', () => new Cond(true).x); t('cond0', () => new Cond(false));
class Try extends A { constructor() { try { this.q; } catch (e) { super(e.name); } } }
t('try', () => new Try().x);
class SupProp extends A { constructor() { super.toString(); super(); } }
t('supprop', () => new SupProp());
class Arg extends A { constructor() { super(this); } }
t('arg', () => new Arg());
class Field extends A { f = this.x + 1; constructor() { super(1); } }
t('field', () => new Field().f);
class Null extends null { constructor() { } } t('null', () => new Null());
class Typeof extends A { constructor() { typeof this; super(); } } t('typeof', () => new Typeof());
t('constobj', () => { const {} = null; }); t('constobj2', () => { const {} = undefined; }); t('param', () => (({}) => 1)()); t('assign', () => { ({} = null); }); t('constok', () => { const {} = 5; return 1; });
}
{
const t = (n, f) => { try { const r = f(); show(n, 'ok', r); } catch (e) { show(n, e.stack.split('\n').slice(0, 2).join('|').replace(/\(?\/.*\//, '')); } };
class A { constructor(x) { this.x = x; } }
class Never extends A {
  constructor() {
    1;
  }
}
t('never', () => new Never());
class Twice extends A { constructor() { super(); super(2); } }
t('twice', () => new Twice());
class Ret extends A { constructor() { super(); return 1; } }
class Ret2 extends A { constructor() { return; } }
class Rnull extends A { constructor() { super(); return null; } }
class Early extends A { constructor() { this.y = 1; super(); } }
t('early', () => new Early());
class Sp extends A { constructor() { super.foo(); super(); } }
t('sp', () => new Sp());
class TryIn extends A { constructor() { try { super((() => { throw new Error('q'); })()); } catch (e) { this.y = 2; } } }
t('tryin', () => new TryIn());
for (let i = 0; i < 3; i++) t('tryin', () => new TryIn());
class RetFin extends A { constructor() { try { return 1; } finally { super(4); } } }
class F extends A { constructor() { super(9); return () => this.x; } }
t('fn', () => new F()());
class Base { constructor(o) { return o; } }
class Stamp extends Base { #p = 1; constructor(o) { super(o); } static has(o) { return #p in o; } }
t('stamp', () => { const o = {}; new Stamp(o); return Stamp.has(o); });
class Nest extends A { constructor() { super(1); class In extends A { constructor() { super(2); this.k = 1; } } this.i = new In(); } }
t('nest', () => new Nest());
class Ar extends A { constructor() { (() => { (() => super(7))(); })(); this.w = 1; } }
t('ar', () => new Ar());
class NT extends A { constructor() { const n = new.target; super(n === NT); } }
t('nt', () => new NT());
class Er extends TypeError { constructor(m) { const k = String(m); super(k); this.name = 'Er'; } }
t('er', () => { const e = new Er('m'); return [e instanceof Er, e instanceof TypeError, e.message]; });
class Arr extends Array { constructor() { super(3); this.t = this.length; } }
t('arr', () => new Arr().t);
t('d1', () => { const {} = null; });
t('d2', () => { const {...r} = null; });
t('d3', () => { const {...r} = undefined; });
t('d4', () => { let a; ({} = a); });
t('d6', () => { (({}) => 1)(); });
t('d7', () => { const o = {}; const {} = o.q; });
t('d9', () => { const {} = 0; const {} = ''; return 'fine'; });
t('d10', () => { const { [(() => { throw new Error('key'); })()]: a } = null; });
t('d11', () => { function f({}) { } f(null); });
t('d12', () => { let {} = f(); function f() { } });
}
{
const t = (n, f) => { try { f(); show(n, 'ok'); } catch (e) { show(n, e.stack.split('\n').slice(1, 2).join('|').replace(/\(?\/.*\//, '')); } };
class A { }
class N1 extends A { constructor() { } }
t('n1', () => new N1());
class N2 extends A {
  constructor() {
    t('x', () => {});
  }
}
t('n2', () => new N2());
class N3 extends A {
  constructor(c) {
    if (c) {
      super();
    }
  }
}
t('n3', () => new N3());
class N4 extends A {
  constructor(c) {
    const a = 1;
    let b = a + 1;
  }
}
}
{
const t = (n, f) => { try { show(n, 'ok', f()); } catch (e) { show(n, String(e)); } };
class A { constructor(x) { this.x = x; } }
class Late extends A { constructor() { try { throw null; } catch (e) { return; } finally { super(1); } } }
t('late', () => new Late());
class Caught extends A { constructor() { super(2); try { return 0; } catch (e) { return { caught: true }; } } }
t('caught', () => new Caught());
class Over extends A { constructor() { try { return 0; } finally { return { over: true }; } } }
t('over', () => new Over());
const closing = { [Symbol.iterator]() { return this; }, next() { return { done: false }; }, return() { throw new RangeError('closed'); } };
class Loop extends A { constructor() { super(3); for (const k of closing) { return 0; } } }
t('loop', () => new Loop());
}
module.exports = out.join('\n');
