// TypeScript 5's decorators (the 2023-11 proposal), which Node does not run.
const out = [];
function logged(value, ctx) {
  out.push(ctx.kind + " " + ctx.name);
  if (ctx.kind === "method") return function (...a) { return "w:" + value.call(this, ...a); };
}
function double(_, ctx) { return (v) => v * 2; }
function ready(_, ctx) { ctx.addInitializer(function () { this.ready = true; }); }
function track(target) {
  return { get() { return target.get.call(this) + 1; }, set(v) { target.set.call(this, v * 10); } };
}
function subclass(cls) { return class extends cls { tag = "sub"; }; }
@logged class A { @logged m() { return 1; } @logged static s() { return 2; } }
class B { @double x = 3; @ready go() {} @track accessor n = 1; }
@subclass class D { base = 1; }
const b = new B();
const before = b.n;
b.n = 2;
out.push(new A().m(), A.s(), b.x, b.ready, before, b.n, new D().base, new D().tag);
out.join(" | ");
