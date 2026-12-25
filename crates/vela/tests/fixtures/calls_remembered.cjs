// Method calls and property reads at one place of the program, many times over, while what they
// find changes: the built-in method, the prototype, the kind of receiver.
const log = (...values) => console.log(...values);
const attempt = (f) => { try { return f(); } catch (error) { return `${error.name}: ${error.message}`; } };
const slice = (text, from, to) => text.slice(from, to);
const has = (set, value) => set.has(value);
const read = (object) => object.kind;

// Built-ins, replaced and put back.
const out = [];
const native = String.prototype.slice;
for (let i = 0; i < 40; i++) {
  if (i === 20) String.prototype.slice = function (a, b) { return `mine:${this.length}:${a}:${b}`; };
  if (i === 25) String.prototype.slice = native;
  if (i === 30) Object.defineProperty(String.prototype, 'slice', { get() { return () => 'from a getter'; }, configurable: true });
  if (i === 32) Object.defineProperty(String.prototype, 'slice', { value: native, writable: true, configurable: true });
  if (i === 35) delete String.prototype.slice;
  if (i === 37) String.prototype.slice = native;
  out.push(attempt(() => slice('abcdef', 1, 4)));
}
log(out.join());

// The same place with other receivers.
const receivers = ['a string', [1, 2, 3], new Uint8Array([4, 5, 6]), Buffer.from('bytes'), { slice: (a, b) => ['own', a, b] }, new String('boxed'), 5, null, undefined, { slice: 3 }, new (class extends Array { slice() { return 'sub'; } })()];
for (let round = 0; round < 3; round++) log(receivers.map((value) => attempt(() => String(slice(value, 1, 3)))).join(' | '));

// Built-ins that fail, that call the program, and that are given too few or too many arguments.
const sets = [new Set([1]), new Map([[1, 2]]), new WeakSet(), { has: () => 'has' }, [1]];
for (let round = 0; round < 3; round++) log(sets.map((set) => attempt(() => has(set, 1))).join(' | '));
const convert = (text, at) => text.charAt(at);
let turns = 0;
for (let i = 0; i < 5; i++) log(convert('wxyz', { valueOf() { turns++; return i; } }), attempt(() => convert('wxyz', { valueOf() { throw new RangeError('no index'); } })), attempt(() => convert('wxyz', Symbol())));
log(turns, [3, 1, 2].map((n) => 'abc'.at(n, 'more', 'and more')), 'abc'.indexOf(), 'undefined'.indexOf());

// Prototypes that get, lose and hide a property.
class Base { get size() { return 'getter'; } } Base.prototype.kind = 'base';
class Derived extends Base {}
const one = new Derived(), many = Array.from({ length: 12 }, (_, i) => Object.assign(new Derived(), { ['p' + i]: i }));
const kinds = [];
for (let i = 0; i < 60; i++) {
  if (i === 20) Derived.prototype.kind = 'derived';
  if (i === 25) Base.prototype.kind = 'changed';
  if (i === 30) delete Derived.prototype.kind;
  if (i === 35) one.kind = 'own';
  if (i === 40) delete one.kind;
  if (i === 45) Object.defineProperty(Base.prototype, 'kind', { get() { return this === one ? 'got' : 'other'; }, configurable: true });
  if (i === 50) Object.setPrototypeOf(Derived.prototype, { kind: 'another' });
  if (i === 55) Object.setPrototypeOf(Derived.prototype, null);
  kinds.push(read(one), read(many[i % 12]));
}
log(kinds.join());
log([one, [], 'text', 5, () => 1, null, Object.create({ kind: 'made' })].map((value) => attempt(() => String(read(value)))).join());

// Chains of reads, through prototypes and through what is no object.
const deep = Object.create({ a: Object.create({ b: { c: 'end' } }) });
const chain = (object) => object.a.b.c;
const others = [deep, { a: { b: { c: 1 } } }, { a: 'x' }, { a: { b: 'y' } }, {}, { get a() { return { b: { c: 'by a getter' } }; } }, new Proxy({}, { get: (_, key) => ({ a: { b: { c: 'by a proxy' } } })[key] })];
for (let round = 0; round < 3; round++) log(others.map((value) => attempt(() => String(chain(value)))).join(' | '));

// Built-ins made anew, with collections between.
let wrong = 0;
for (let round = 0; round < 100; round++) {
  const own = { trim: () => round };
  String.prototype.trimmed = round % 2 ? String.prototype.trim : function () { return round; };
  const f = (text) => text.trimmed();
  for (let i = 0; i < 3; i++) if (f(' x ') !== (round % 2 ? 'x' : round)) wrong++;
  const garbage = []; for (let i = 0; i < 3000; i++) garbage.push(() => i, { i });
  if (f(' y ') !== (round % 2 ? 'y' : round) || own.trim() !== round) wrong++;
}
log(wrong);
