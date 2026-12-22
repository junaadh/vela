// Every way an array becomes a primitive, plain and patched.
const lines = [];
const print = (...a) => { lines.push(a.map(String).join(" ")); };
const glue = Array.prototype.join;
const out = [];
const log = (...a) => out.push(glue.call(a.map(x => String(x)), ' | '));
const err = f => { try { log(f()); } catch (e) { log('threw ' + e.constructor.name + (e.message === 'bomb' ? ' bomb' : '')); } };
// Every way an array becomes a primitive, on one value of each kind.
const all = a => {
  err(() => String(a)); err(() => `<${a}>`); err(() => a + ''); err(() => '' + a); err(() => a + 1); err(() => 1 + a);
  err(() => a + a); err(() => a.toString()); err(() => a == '1,2'); err(() => '1,2' == a); err(() => a == 1); err(() => a != 'x');
  err(() => a <= '1,2'); err(() => a >= 1); err(() => a > '0'); err(() => [a == a, a == null, a == undefined, a == [1, 2], a == {}]);
};
const run = label => {
  log('## ' + label);
  for (let i = 0; i < 2; i++) { all([1, 2]); all([1]); all([]); all([[1, [2, null, undefined]], 'é', true, 1n, -0, 1.5]); }
};
run('plain');
log(true == [1], 0 == [], '' == [null], 1n == [1], Symbol.iterator == [1]);
// Patched on the instance.
const t = [1, 2]; t.toString = () => 'T'; all(t);
const j = [1, 2]; j.join = () => 'J'; all(j);
const v = [1, 2]; v.valueOf = () => 7; all(v);
const p = [1, 2]; p[Symbol.toPrimitive] = hint => 'P-' + hint; all(p);
const named = [1, 2]; named.extra = true; all(named);
all([t]); all([j]); all([v]); all([p]); all([[p]]);
// Subclasses.
class A extends Array {} all(A.of(1, 2)); all([A.of(3)]);
class B extends Array { toString() { return 'B'; } } all(B.of(1, 2)); all([B.of(3)]);
class C extends Array { [Symbol.toPrimitive]() { return 'C'; } } all(C.of(1, 2)); all([C.of(3)]);
const q = [1, 2]; Object.setPrototypeOf(q, { __proto__: Array.prototype, toString: () => 'Q' }); all(q); all([q]);
// Cycles and holes.
const c = [1, 2]; c.push(c); all(c); const m = [1]; const n = [m, 2]; m.push(n); all(m); all(n);
all([1, , 2]); all([[, ,]]);
// Elements that throw or run code.
all([Symbol('s')]); all([1, [Symbol('s')]]);
all([{ toString() { throw new Error('bomb'); } }]);
const seen = []; const spy = x => ({ toString() { seen.push(x); return x; } });
all([spy('a'), [spy('b')]]); log(seen.length, glue.call(seen.slice(0, 6), ''));
// Patched prototypes, set and restored, each time after plain conversions.
const patch = (owner, name, value) => {
  const had = Object.getOwnPropertyDescriptor(owner, name);
  all([1, 2]);
  Object.defineProperty(owner, name, { configurable: true, writable: true, value });
  run('patched ' + String(name) + ' on ' + (owner === Array.prototype ? 'Array.prototype' : 'Object.prototype'));
  if (had) Object.defineProperty(owner, name, had); else delete owner[name];
  run('restored ' + String(name));
};
patch(Array.prototype, 'join', function () { return 'AJ'; });
patch(Array.prototype, 'toString', function () { return 'AT'; });
patch(Array.prototype, 'valueOf', function () { return 'AV'; });
patch(Object.prototype, 'valueOf', function () { return 'OV'; });
patch(Array.prototype, Symbol.toPrimitive, function (h) { return 'AP-' + h; });
patch(Object.prototype, Symbol.toPrimitive, function (h) { return Array.isArray(this) ? 'OP-' + h : String(Object.prototype.toString.call(this)); });
// Assigned, not defined: the shape stays the same.
const realJoin = Array.prototype.join, realToString = Array.prototype.toString, realValueOf = Object.prototype.valueOf;
all([1, 2]);
Array.prototype.join = function () { return 'aj'; }; run('assigned join'); Array.prototype.join = realJoin;
Array.prototype.toString = function () { return 'at'; }; run('assigned toString'); Array.prototype.toString = realToString;
Object.prototype.valueOf = function () { return 'ov'; }; run('assigned valueOf'); Object.prototype.valueOf = realValueOf;
run('assigned back');
// The prototype chain of Array.prototype, and getters.
let reads = 0;
Object.defineProperty(Array.prototype, 'join', { configurable: true, get() { reads++; return realJoin; } });
all([1, 2]); log(reads);
Object.defineProperty(Array.prototype, 'join', { configurable: true, writable: true, value: realJoin });
Object.setPrototypeOf(Array.prototype, { __proto__: Object.prototype, valueOf: () => 'chain' }); run('new chain');
Object.setPrototypeOf(Array.prototype, Object.prototype); run('old chain');
Array.prototype[1] = 'filled'; all([1, , 2]); all([[1, , 2]]); delete Array.prototype[1];
print(glue.call(out, '\n'));

module.exports = lines.join("\n").trimEnd();
