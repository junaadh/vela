// Private fields through caches: every shape, holder and failure an access can meet.
'use strict';
const out = [];
const attempt = (name, f) => { try { out.push(name + ': ' + String(f())); } catch (e) { out.push(name + ': ' + e.name + ': ' + e.message.replace(/^(Receiver must be|Cannot (read|write) private member).*/, 'not declared').replace(/^.* is not a function$/, 'not a function').replace(/'A'/, "'#member'").replace(/#<\w+>/, 'object').replace(/(read|sett)ing '#\w+'/, 'member').replace(/^Cannot (read|set) properties of/, 'nullish')); } };
class A {
  #x = 1; y = 2; #m() { return 'm' + this.#x; } get #g() { return this.#x * 10; } set #s(v) { this.#x = v; }
  get x() { return this.#x; } set x(v) { this.#x = v; }
  static read(o) { return o.#x; } static write(o, v) { o.#x = v; return o.#x; } static bump(o) { o.#x++; o.#x += 2; return o.#x; }
  static has(o) { return #x in o; } static call(o) { return o.#m(); } static setM(o) { o.#m = 1; } static got(o) { return o.#g; }
  static setG(o) { o.#g = 1; } static put(o, v) { o.#s = v; return o.#x; } static getS(o) { return o.#s; } static maybe(o) { return o?.#x; }
  static nope(o) { return o.#x(); }
}
const twice = (name, f) => { attempt(name + ' 1', f); attempt(name + ' 2', f); };
const a = new A(), b = new A(); b.extra = 1;
const child = Object.create(a), proxy = new Proxy(a, {});
const frozen = Object.freeze(new A());
for (const [name, o] of [['plain', a], ['other shape', b], ['child', child], ['proxy', proxy], ['frozen', frozen], ['array', []], ['function', () => 1], ['number', 1], ['null', null], ['undefined', undefined]]) {
  twice(name + ' read', () => A.read(o)); twice(name + ' write', () => A.write(o, 5)); twice(name + ' bump', () => A.bump(o));
  twice(name + ' has', () => A.has(o)); twice(name + ' call', () => A.call(o)); twice(name + ' set method', () => A.setM(o));
  twice(name + ' getter', () => A.got(o)); twice(name + ' set getter', () => A.setG(o)); twice(name + ' setter', () => A.put(o, 7));
  twice(name + ' get setter', () => A.getS(o)); twice(name + ' maybe', () => A.maybe(o)); twice(name + ' call field', () => A.nope(o));
}
// The same class text evaluated twice has two private names.
const make = () => class { #v = 1; static read(o) { return o.#v; } };
const P = make(), Q = make(), p = new P(), q = new Q();
for (let i = 0; i < 3; i++) { attempt('own ' + i, () => P.read(p) + Q.read(q)); attempt('crossed ' + i, () => P.read(q)); }
// Added to what a parent's constructor returns: twice is an error, and so is a primitive's.
class Give { constructor(o) { return o; } }
class Tag extends Give { #t; #u = 'u'; constructor(o, t) { super(o); this.#t = t; } static t(o) { return o.#t + o.#u; } static has(o) { return #t in o; } }
for (const o of [{}, { a: 1 }, [], () => 1, Object.freeze({}), Object.preventExtensions([1]), new Proxy({}, {}), new Map()]) {
  attempt('before', () => Tag.has(o)); attempt('tag', () => { new Tag(o, 1); return Tag.t(o); });
  attempt('again', () => new Tag(o, 2)); attempt('kept', () => Tag.t(o)); attempt('hidden', () => Reflect.ownKeys(o).length);
}
// Adding follows no setter and no prototype.
class Up { #z = 3; z() { return this.#z; } } const up = new Up(), under = Object.create(up);
attempt('under', () => under.z());
// Setters found by a cache, then changed.
const log = [];
class S { set v(x) { log.push('S' + x); } get w() { return 1; } } class T extends S {}
const store = (o, x) => { o.v = x; };
const t = new T();
store(t, 1); store(t, 2);
Object.defineProperty(T.prototype, 'v', { set(x) { log.push('T' + x); }, configurable: true }); store(t, 3); store(t, 4);
delete T.prototype.v; store(t, 5);
Object.defineProperty(t, 'v', { value: 0, writable: true, configurable: true }); store(t, 6); log.push('own ' + t.v);
delete t.v; store(t, 7);
Object.defineProperty(S.prototype, 'v', { get() { return 9; }, set: undefined, configurable: true });
attempt('no setter', () => store(t, 8)); attempt('no setter 2', () => store(t, 8));
Object.defineProperty(S.prototype, 'v', { set: function (...all) { log.push(all.length, this === t, new.target === undefined); }, configurable: true }); store(t, 9); store(t, 9);
Object.defineProperty(S.prototype, 'v', { set: Map.prototype.clear, configurable: true }); attempt('native setter', () => store(t, 1)); attempt('native setter 2', () => store(t, 1));
Object.defineProperty(S.prototype, 'v', { set(x) { throw new RangeError('no ' + x); }, configurable: true });
attempt('throws', () => store(t, 1)); attempt('throws 2', () => store(t, 2));
function F() {} Object.defineProperty(F, 'v', { set(x) { log.push('F' + x + (this === F)); } }); store(F, 1); store(F, 2);
Object.defineProperty(Number.prototype, 'v', { set(x) { 'use strict'; log.push(typeof this + x); }, configurable: true }); store(5, 1); store(5, 2);
class Rest { #r = 0; set v(x) { this.#r = x; return 99; } get v() { return this.#r; } }
const r = new Rest(); let last; for (let i = 0; i < 4; i++) last = (r.v = i); log.push('value ' + last + r.v);
class Deep { set v(n) { if (n > 0) this.v = n - 1; else log.push('deep'); } } store(new Deep(), 50); store(new Deep(), 50);
out.push(log.join());
class St { #at() { throw new Error('at'); } set go(v) { this.#at(); } }
for (let i = 0; i < 2; i++) try { new St().go = 1; } catch (e) { out.push(e.stack.split('\n').slice(0, 4).map((l) => l.replace(/\(.*[\\/]/, '(')).join(' | ')); }
// A proxy above takes every write, not only the first.
const seen = []; const Trap = function (a) { this.a = a; }; Trap.prototype = new Proxy({}, { set(t, k, v) { seen.push(k + v); return true; } });
for (let i = 0; i < 4; i++) { new Trap(i); const o = Object.create(Trap.prototype); store(o, i); } out.push(seen.join());
module.exports = out.join('\n');
