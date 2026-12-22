// Methods and built-ins called on an object whose constructor is still running.
const out = [];
const console = { log: (...parts) => out.push(parts.map(String).join(' ')) };
const made = (name, f) => { try { console.log(name, f()); } catch (e) { console.log(name, 'threw', e.name, e.message); } };
class M extends Map { set(k, v) { return super.set(k + '!', v); } } made('map', () => [...new M([['a', 1]])].join());
class S extends Set { add(k) { return super.add(k * 2); } } made('set', () => [...new S([1, 2])].join());
class WM extends WeakMap { set(k, v) { this.n = (this.n || 0) + 1; return super.set(k, v); } } made('weak', () => new WM([[{}, 1], [{}, 2]]).n);
class A { constructor(f) { f && f(this); } name() { return 'A'; } } class B extends A { name() { return super.name() + 'B'; } } class C extends B { name() { return super.name() + 'C'; } constructor(...a) { super(...a); this.c = super.name(); } }
made('virtual', () => { let s = ''; new C((t) => { s = t.name(); }); return s; }); made('own', () => new C().c);
class V { constructor() { this.init(1, 2); } init(...a) { this.v = a; } } class W extends V { init(...a) { super.init(...a, 3); Reflect.apply(super.init, this, [this.v.length]); } } made('init', () => new W().v.join());
function Old() { this.run(); } Old.prototype.run = function () { this.ran = Object.prototype.toString.call(this) + Array.prototype.concat.call(this).length + String.prototype.trim.call(' x '); }; class N extends Old { run() { super.run(); } } made('function', () => new N().ran); made('new function', () => new Old().ran);
class E extends Error { constructor(m) { super(m); this.t = Error.prototype.toString.call(this); } } made('error', () => new E('m').t);
class P extends Promise { constructor(f) { super((a, b) => f(a, b)); this.p = super.then === Promise.prototype.then; } } made('promise', () => new P(() => {}).p);
class D extends A { constructor() { super((t) => { made('inside', () => A.call(t)); made('arrow', () => (() => t).call(t).name()); }); } } made('class call', () => new D().name());
Object.setPrototypeOf(D, () => {}); made('arrow parent', () => new D()); Object.setPrototypeOf(D, null); made('null parent', () => new D());
module.exports = out.join('\n');
