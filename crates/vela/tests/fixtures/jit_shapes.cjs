// Properties at places that see objects of several structures, and what comes to change them.
const out = [];
const run = (name, f, ...sets) => { for (let r = 0; r < 4000; r++) for (const a of sets) { let v; try { v = f(...a); } catch (e) { v = e.name + ': ' + e.message; } if (r === 0 || r === 3999) out.push(name + ' ' + String(v)); } };
// One place that sees several structures, and then what they find changes under it.
class P { constructor(x) { this.x = x; } who() { return 'P' + this.x; } }
class Q extends P { constructor(x) { super(x); this.y = x; } }
class R { constructor(x) { this.z = 0; this.x = x; } who() { return 'R' + this.x; } }
const many = [new P(1), new Q(2), new R(3), { a: 0, x: 4, who() { return 'o' + this.x; } }];
const read = o => o.x + ' ' + o.who() + ' ' + o.gone;
const write = (o, v) => { 'use strict'; try { o.x = v; o.more = v; } catch (e) { return e.name; } return o.x + ' ' + o.more + ' ' + Object.keys(o).join(); };
const turns = (name, f, n) => { for (let r = 0; r < 3000; r++) { const v = f(r); if (r % 997 < n) out.push(name + ' ' + v); } };
turns('polyread', r => read(many[r % 4]), 4);
turns('polywrite', r => write(many[r % 4], r), 4);
P.prototype.gone = 'up'; turns('protoadd', r => read(many[r % 4]), 4);
P.prototype.who = function () { return 'new' + this.x; }; turns('protochange', r => read(many[r % 4]), 4);
Object.defineProperty(many[0], 'x', { get() { return 'got'; }, set(v) { this.got = v; }, enumerable: true, configurable: true });
turns('accessor', r => read(many[r % 4]) + ' ' + write(many[r % 4], r), 4);
Object.freeze(many[1]); Object.defineProperty(many[2], 'x', { writable: false });
turns('frozen', r => write(many[r % 4], -r), 4);
const fresh = () => [{ a: 1 }, { b: 1 }, new R(0), Object.create(null)];
const grow = o => { try { o.n = 1; o.m = 2; } catch (e) { return e.name + e.message; } return Object.keys(o).join() + o.n + o.m + o.set; };
turns('adds', r => grow(fresh()[r % 4]), 4);
turns('setterlater', r => { if (r === 1500) Object.defineProperty(Object.prototype, 'n', { set(v) { this.set = (this.set || '') + 'setter' + v; }, get() { return 's'; }, configurable: true }); const t = grow(fresh()[r % 3]); if (r === 2999) delete Object.prototype.n; return t; }, 2);
turns('readonlylater', r => { if (r === 1500) Object.defineProperty(Object.prototype, 'm', { value: 'ro', writable: false, configurable: true }); const t = grow(fresh()[r % 3]); if (r === 2999) delete Object.prototype.m; return t; }, 2);
const mixed = [[1, 2], 'text', [3], { push: () => 'own', slice: () => 'mine' }, 'a longer string than fits in a value'];
const slice = v => String(v.slice(0, 1));
turns('mixed', r => slice(mixed[r % 5]), 5);
turns('arrayproto', r => { if (r === 1000) Array.prototype.extra = 'e'; if (r === 2000) delete Array.prototype.extra; return [[1], 'q', Object.assign([2], { extra: 'own' })][r % 3].extra; }, 3);
{
// Adding a property from compiled code, and what stops it: a setter or a read-only property that
// comes to the prototypes, a sealed object, an object that others inherit from, no room.
class Bare {}
const put = (o, v) => { o.b = v; return o; };
const show = o => JSON.stringify(o) + ' ' + o.b + ' ' + Object.keys(o).join();
const fresh = () => Object.assign(new Bare(), { a: 1 });
run('add', () => show(put(fresh(), 2)), []);
run('addfrozen', () => show(put(Object.freeze(fresh()), 2)), []);
run('addclosed', () => show(put(Object.preventExtensions(fresh()), 2)), []);
run('addmany', () => { const o = { a: 1, c: 2, d: 3, e: 4, f: 5 }; o.g = 6; return show(put(o, 7)) + o.g; }, []);
run('addseen', () => { const up = fresh(), down = Object.create(up), before = down.b; put(up, 3); return before + ' ' + down.b; }, []);
let took = 0;
Object.defineProperty(Bare.prototype, 'b', { set(v) { took += v; }, get() { return -1; }, configurable: true });
run('addsetter', () => show(put(fresh(), 2)) + ' ' + (took > 0), []);
Object.defineProperty(Bare.prototype, 'b', { value: 'fixed', writable: false, configurable: true });
run('addreadonly', () => show(put(fresh(), 2)), []);
delete Bare.prototype.b;
run('addagain', () => show(put(fresh(), 2)), []);
Object.defineProperty(Object.prototype, 'y', { set() { throw new Error('not for a literal'); }, configurable: true });
run('literal', v => JSON.stringify({ x: v, y: v, z: [v] }), [1], ['s']);
delete Object.prototype.y;
}
console.log(out.join('\n'));
