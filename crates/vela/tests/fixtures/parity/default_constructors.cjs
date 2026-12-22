// Classes without a constructor: what their parents get, and where their frames show.
const { inspect } = { inspect: (value) => (typeof value === 'object' && value !== null ? `${value.constructor.name} ${JSON.stringify(value)}` : String(value)) };
const out = [];
const console = { log: (...parts) => out.push(parts.map(inspect).join(' ')) };
const show = (n, f) => { try { console.log(n, f()); } catch (e) { console.log(n, e.stack.split('\n').slice(0, 5).join('|').replace(/\(?\/[^|]*\//g, '')); } };
class A { constructor(x) { this.x = x; this.n = arguments.length; this.t = new.target.name; } }
class E extends A { }
class F extends E { }
class G extends F { constructor(...a) { super(...a); this.g = 1; } }
show('e', () => new E(1, 2, 3)); show('f', () => new F()); show('g', () => new G(1, 2));
class Bad { constructor() { null.x; } }
class B1 extends Bad { } class B2 extends B1 { }
show('trace', () => new B2());
class W extends A { constructor() { throw new Error('w'); } } class W1 extends W { f = 1; }
show('tracefield', () => new W1());
class N extends null { } show('null', () => new N());
class Er extends TypeError { } show('er', () => { const e = new Er('m', { cause: 1 }); return [e.name, e.message, e.cause, e instanceof Er, e.stack.split('\n')[1].replace(/\(?\/.*\//, '')]; });
class Ar extends Array { } show('ar', () => [new Ar(3).length, new Ar(1, 2).length, new Ar() instanceof Ar]);
class Mp extends Map { } show('mp', () => [new Mp([[1, 2]]).get(1), new Mp() instanceof Mp]);
class Pr extends Promise { } show('pr', () => new Pr(() => {}) instanceof Pr);
class Dt extends Date { } show('dt', () => new Dt(5).getTime());
function Old(x) { this.x = x; } class O1 extends Old { } show('old', () => new O1(4));
class Ret { constructor(o) { return o; } } class R1 extends Ret { } show('ret', () => { const o = {}; return [new R1(o) === o, new R1(1) instanceof R1]; });
const bound = E.bind(null, 7); show('bound', () => new bound(8));
class P0 { constructor(a, b = 5, ...c) { this.a = a; this.b = b; this.c = c; } } class P1 extends P0 { } show('p', () => [new P1(1), new P1(1, 2, 3, 4)]);
class S0 { constructor() { this.me = new S2(); } } class S2 { } class S1 extends S0 { } show('nested', () => new S1());
const mix = (Base) => class extends Base { }; class M extends mix(mix(A)) { } show('mix', () => new M(1));
class Prox extends new Proxy(A, {}) { } show('prox', () => new Prox(1).x);
class Et extends (require('events')) { } show('et', () => new Et().listenerCount('q'));
class Acc { set x(v) { this.got = v; } constructor(x) { this.x = x; } } class Ac1 extends Acc { } show('acc', () => new Ac1(3).got);
class Deep extends Deep0() { } function Deep0() { return class { constructor(n) { if (n) this.c = new Deep(n - 1); } }; } show('deep', () => JSON.stringify(new Deep(3)));
for (let i = 0; i < 3; i++) show('loop', () => new E(i).x);
class Arrow extends A { f = () => this.x; } show('arrow', () => new Arrow(4).f());
class Many extends P0 { } show('many', () => { const list = Array.from({ length: 200 }, (_, i) => i); return new Many(...list).c.length; });
class Ctor extends Function { } show('ctor', () => new Ctor('a', 'return a')(3));
class Inner extends A { constructor() { super(); } } class Inner2 extends Inner { } show('inner', () => new Inner2(9));
module.exports = out.join('\n');
