// What `super()` runs after `Object.setPrototypeOf(C, other)`, and what it refuses.
const lines = [];
const t = (n, f) => { let r; try { r = f(); } catch (e) { r = '! ' + e.name; } lines.push(n + ' ' + String(r)); };
t('null arg', () => { class Q extends null { constructor(a) { super(a); } } return new Q(1); });
t('null none', () => { class Q extends null { constructor() { super(); } } return new Q(); });
t('null default', () => { class Q extends null {} return new Q(); });
for (const [n, bad] of Object.entries({ arrow: () => 1, method: { m() {} }.m, async: async function a() {}, gen: function* g() {}, builtin: Math.max, bound: (() => 1).bind(null), object: {}, fproto: Function.prototype })) {
  t('written ' + n, () => { class P {} class Q extends P { constructor(a) { super(a); } } Object.setPrototypeOf(Q, bad); return new Q(1); });
  t('spread ' + n, () => { class P {} class Q extends P { constructor(...a) { super(...a); } } Object.setPrototypeOf(Q, bad); return new Q(1); });
}
for (const [n, good] of Object.entries({ fn: function F() { this.f = 1; }, cls: class { constructor() { this.c = 1; } }, map: Map, arr: Array, boundOk: (function () { this.b = 1; }).bind(null), proxy: new Proxy(class { constructor() { this.p = 1; } }, {}), err: Error, promise: Promise.bind(null, (r) => r()) })) {
  t('good written ' + n, () => { class P {} class Q extends P { constructor(...a) { super(...a); } } Object.setPrototypeOf(Q, good); return JSON.stringify(new Q()) + (new Q() instanceof Q); });
  t('good default ' + n, () => { class P {} class Q extends P {} Object.setPrototypeOf(Q, good); return JSON.stringify(new Q()) + (new Q() instanceof Q); });
}
t('while loop', () => { const made = []; const bases = [class { v = 'a'; }, class { v = 'b'; }, class { v = 'c'; }]; let i = 0; while (i < 3) made.push(class extends bases[i++] { constructor() { super(); } }); Object.setPrototypeOf(made[1], class { v = 'z'; }); return made.map((C) => new C().v).join(); });
t('expression loop', () => { const made = []; for (var j = 0; j < 3; j++) made.push(class extends [class { v = 'a'; }, class { v = 'b'; }, class { v = 'c'; }][j] {}); Object.setPrototypeOf(made[0], class { v = 'z'; }); return made.map((C) => new C().v).join(); });
t('__proto__', () => { class P {} class Q extends P {} Q.__proto__ = class { v = 'proto'; }; return new Q().v; });
t('field', () => { class P {} class Q extends P { f = 1; } Object.setPrototypeOf(Q, class { v = 'new'; }); const q = new Q(); return q.v + q.f; });
t('base class', () => { class Q { v = 1; } Object.setPrototypeOf(Q, class { w = 2; }); return JSON.stringify(new Q()); });
t('through proxy', () => { class P {} class Q extends P {} Object.setPrototypeOf(new Proxy(Q, {}), class { v = 'viaproxy'; }); return new Q().v; });
t('refused', () => { class P { v = 1; } class Q extends P {} Object.preventExtensions(Q); const r = Reflect.setPrototypeOf(Q, class { v = 2; }); return r + ',' + new Q().v; });
t('construct', () => { class P { v = 1; } class Q extends P {} class T extends Q {} Object.setPrototypeOf(Q, class { v = 2; }); return Reflect.construct(Q, [], T).v + ',' + new T().v; });
module.exports = lines.join('\n');
