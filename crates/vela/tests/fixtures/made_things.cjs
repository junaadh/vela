// What `new`, `bind`, `+` and `slice` make, each asked for often enough to take its short way.
const vm = require('node:vm');
const attempt = (f) => { try { return f(); } catch (error) { return error.name + ': ' + error.message; } };
const twice = (f) => { f(); f(); return f(); };

// new
class Target { constructor(a) { this.target = new.target === Target ? 'Target' : new.target && new.target.name; this.a = a; this.list = [a]; } }
class Below extends Target { constructor(a, b) { super(a); this.b = b; } }
class Passes extends Target {}
class Gives { constructor(what) { this.own = 1; return what; } }
class Rest { constructor(first, ...others) { this.first = first; this.others = others; } }
class Fails { constructor() { this.a = 1; throw new RangeError('no'); } }
class Nested { constructor(n) { this.inner = n ? new Nested(n - 1) : null; this.target = new.target.name; } }
class Fields { x = 1; #y = 2; constructor(z) { this.z = z; } get y() { return this.#y; } }
function Old(a, b) { if (!new.target) return 'called'; this.a = a; this.b = b; this.count = arguments.length; }
console.log(twice(() => new Target(1)), twice(() => new Below(1, 2)), twice(() => new Passes(3)));
console.log(twice(() => new Gives({ other: 1 })), twice(() => new Gives(5)), twice(() => new Gives(null)), typeof twice(() => new Gives(() => 1)));
console.log(twice(() => new Rest(1, 2, 3)), twice(() => new Rest()), attempt(() => new Fails()), attempt(() => new Fails()));
console.log(JSON.stringify(twice(() => new Nested(2))), twice(() => new Fields(3)), new Fields(1).y);
console.log(twice(() => new Old(1)), twice(() => Old(1)), twice(() => new Old(1, 2, 3)));
console.log(attempt(() => Target(1)), attempt(() => new (() => 1)()), attempt(() => new Old.missing()));
console.log(Reflect.construct(Target, [1], Below).target, twice(() => Reflect.construct(Old, [1], Array)) instanceof Array);
const Other = vm.runInNewContext('(class Other { constructor(a) { this.a = a; this.array = [a] instanceof Array; } })');
console.log(twice(() => new Other(4)).a, new Other(4).array, new Other(4).constructor.name);
function deep(n) { this.n = n; this.next = new deep(n + 1); }
console.log(attempt(() => new deep(0)).split(':')[0], twice(() => new Target(9)).target);
const where = () => { class Traced { constructor() { this.stack = new Error('x').stack.split('\n').slice(1, 3).map((line) => line.trim().replace(/ \(.*/, '').replace(/\/.*\//, '')); } } return twice(() => new Traced()).stack; };
console.log(where());

// bind
const self = { x: 10 };
function add(a, b, c) { 'use strict'; return [this === undefined ? 'none' : this.x, a, b, c, arguments.length].join(); }
const shapes = [add.bind(self), add.bind(self, 1), add.bind(self, 1, 2), add.bind(self, 1, 2, 3, 4), add.bind(undefined, 5)];
for (const bound of shapes) console.log(bound.name, bound.length, twice(() => bound()), twice(() => bound('a')), twice(() => bound('a', 'b', 'c')));
const bound = (a, ...rest) => rest.length + a;
const more = [bound.bind(null, 1), add.bind(self, 1).bind({ x: 2 }, 2), Math.max.bind(null, 5), [].push.bind([1], 2), ((a = 7, { b } = { b: 8 }) => a + b).bind(null)];
for (const f of more) console.log(f.name, f.length, twice(() => f(3)), twice(() => f()));
const plain = ((a, b) => a + '-' + b), join = plain.bind(null, 'one'), all = plain.bind(null, 'one', 'two', 'three');
console.log(twice(() => join('two')), twice(() => join()), twice(() => join('two', 'three')), twice(() => all('four')), twice(() => all()));
const holder = { x: 'holder', f: add.bind(self, 1), g: add.bind(undefined) };
console.log(twice(() => holder.f(2)), twice(() => holder.g(2)), 'prototype' in holder.f, holder.f instanceof Function);
const BoundTarget = Target.bind(null, 'bound'), BoundOld = Old.bind(self, 1);
console.log(twice(() => new BoundTarget('no')), twice(() => new BoundOld(2)), twice(() => BoundOld(2)), new BoundOld() instanceof Old, attempt(() => BoundTarget()));
const thrower = ((what) => { throw new TypeError(what); }).bind(null, 'thrown');
console.log(attempt(thrower), attempt(thrower), attempt(() => [1].map(thrower)));
const names = [function () {}, () => {}, { ['k' + 1]() {} }.k1, { [Symbol('s')]() {} }, function été() {}, function 名前() {}, class Named {}, { ['n'.repeat(100)]() {} }['n'.repeat(100)]];
for (const f of names) if (typeof f === 'function') console.log(JSON.stringify(f.bind().name), JSON.stringify(f.bind(1, 2).bind().name));
const odd = Object.defineProperties(function () {}, { name: { value: 5 }, length: { value: 2.7 } });
const long = Object.defineProperties(function () {}, { name: { value: 'z'.repeat(120) }, length: { value: Infinity } });
console.log([odd.bind().name, odd.bind().length, odd.bind(1, 2, 3).length, long.bind().name.length, long.bind(1).length]);
console.log(Object.getOwnPropertyDescriptors(add.bind(self)), Object.getOwnPropertyNames(add.bind()), add.bind().toString());
let sum = 0;
const kept = [];
for (let i = 0; i < 40000; i++) { const f = ((a, b) => a + b).bind(null, i); if (i % 4000 === 0) kept.push(f); sum += f(1); }
console.log(sum, kept.map((f) => f(5)).join(), kept[9].name);

// +
const pieces = ['', 'a', 'four', 'fives', 'sixsix', 'a text of more than thirty-two units in all', 'é', '一', 1, -0, 2.5, -17, 1e21, NaN, null, undefined, true, 10n, [1, [2]], {}];
console.log(pieces.map((a) => pieces.map((b) => (typeof a === 'string' || typeof b === 'string' ? a + b : '-')).join('|')).join('\n'));
for (const n of [3, 5, 6, 7, 8, 9, 15, 16, 17, 31, 32, 33, 47, 48, 49, 95, 96, 97, 200]) {
  const digits = '0123456789'.repeat(20), a = digits.slice(0, n), b = digits.slice(200 - n);
  const both = a + b;
  if (both.length !== 2 * n || both.slice(0, n) !== a || both.slice(n) !== b || (n + b) !== String(n).concat(b)) console.log('wrong at', n);
}
let base = 'base-' + 'text', one = base + '1', two = base + '2', three = one + 'x' + one;
base += '!'; one += '?';
console.log(base, one, two, three);

// slice
const text = 'The quick brown fox jumps', wide = 'wide 一 and narrow after it';
const at = [0, 3, 10, 25, 26, 99, -1, -3, -25, -99, 2147483647, -2147483648, 1.9, -1.9, NaN, Infinity, -Infinity, undefined, null, '4', true];
for (const from of at) console.log(String(from), JSON.stringify(at.map((to) => [text.slice(from, to), wide.slice(from, to), text.substring(from, to)].join('/'))));
console.log([1, 2, 3, 4].slice(-2), [1, 2, 3, 4].slice(1, -1), [1, 2, 3].slice(5), [1, 2, 3].indexOf(1, -3), 'abcabc'.indexOf('a', 1));
