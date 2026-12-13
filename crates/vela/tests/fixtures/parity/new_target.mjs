// new.target, through super() and arrows.
const out = [];
function F() { out.push(new.target === F, typeof new.target); }
new F(); F();
function G() { if (!new.target) return new G(); this.ok = true; }
out.push(G().ok, new G().ok);
class A { constructor() { out.push(new.target.name); } }
class B extends A {}
class C extends A { constructor() { super(); out.push("C:" + new.target.name); } }
new A(); new B(); new C();
class Abstract { constructor() { if (new.target === Abstract) throw new TypeError("abstract"); } }
class Concrete extends Abstract {}
try { new Abstract(); } catch (e) { out.push(e.message); }
out.push(new Concrete() instanceof Abstract);
function H() { const arrow = () => new.target; return arrow(); }
out.push(new H() instanceof H, H() === undefined);
const obj = { m() { return new.target; } };
out.push(obj.m() === undefined);
function K() { this.inner = new F(); out.push(new.target === K); }
new K();
const made = new F(); function L() { return new.target; } out.push(L.call(made) === undefined);
class D extends A { constructor() { super(new F()); } }
new D();
out.join(" | ");
