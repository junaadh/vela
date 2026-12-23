// Calls between JavaScript and an addon, by every road the VM takes. calls.txt is what
// Node 26 prints.
'use strict';
const addon = require('./calls.node');
const { call, construct, attempt, sum, given, has, hasKey, text, edit, instance, target, nothing } = addon;

const show = (value) => {
  if (Array.isArray(value)) return `[${value.map(show).join(', ')}]`;
  if (typeof value === 'function') return `function ${value.name}`;
  if (value instanceof Error) return `${value.name}: ${value.message}`;
  if (typeof value === 'object' && value !== null) return `${value.constructor?.name}${JSON.stringify(value)}`;
  return typeof value === 'string' ? JSON.stringify(value) : String(value);
};
const log = (name, run) => {
  let line;
  try { line = show(run()); } catch (error) { line = `throws ${show(error)}`; }
  console.log(`${name}: ${line}`);
};

// What a call gets.
const self = { name: 'self' };
function sees() { return [this === self, arguments.length, ...arguments]; }
log('receiver and arguments', () => call(sees, self, 1, 'two', null));
log('no arguments', () => call(sees, self));
log('fewer than its parameters', () => call((a, b, c = 'default') => [a, b, c], self, 1));
log('rest', () => call((first, ...rest) => [first, rest], self, 1, 2, 3));
log('sloppy receiver', () => call(Function('return typeof this + (this === globalThis)'), undefined));
log('strict receiver', () => call(function () { return typeof this; }, 5));
log('closure', () => { let n = 0; const next = () => ++n; return [call(next, null), call(next, null), n]; });
log('bound', () => call(sees.bind(self, 'bound'), null, 1));
log('proxy', () => call(new Proxy(sees, { apply: (f, receiver, args) => ['trap', args.length] }), self, 1, 2));
log('built-in', () => call(Math.max, null, 3, 9, 4));
log('built-in calling back', () => call(Array.prototype.map, [1, 2, 3], (x) => call((y) => y * 2, null, x)));
log('generator', () => [...call(function* (n) { yield n; yield n + 1; }, null, 1)]);
log('native', () => call(given, self, 1, 2, 3, 4, 5));
log('native from native', () => call(call, null, given, self, 'a'));
log('class', () => call(class A {}, null));
log('not a function', () => call({}, null));

// What a native function gets.
log('given none', () => { const [n, a, b, c, receiver] = given(); return [n, a, b, c, receiver === globalThis]; });
log('given more', () => given.call(self, 1, 2, 3, 4, 5));
log('given spread', () => given.apply(self, [1, , 3]));
log('spread', () => given.call(self, ...[7, 8]));
log('method', () => ({ given, name: 'object' }).given(1));
log('as an accessor', () => Object.defineProperty({ name: 'it' }, 'x', { get: given }).x);
log('as a callback', () => [1, 2].map(given).map(([n, , index]) => [n, index]));
log('sort by it', () => [3, 1, 2].sort((a, b) => call((x, y) => x - y, null, a, b)));
log('returns nothing', () => nothing(1));
log('new.target', () => [target(), new target() !== undefined, Reflect.construct(target, [], Array)]);

// Constructing.
class Point { constructor(x, y) { this.x = x; this.y = y; } }
class Point3 extends Point { z = 3; constructor(x, y) { super(x, y); this.sum = x + y + this.z; } }
class List extends Array {}
class Kept { constructor() { return self; } }
class Primitive { constructor() { this.a = 1; return 7 && undefined; } }
function Old(a) { this.a = a; return 5; }
for (const round of ['first', 'again']) {
  log(`${round} class`, () => construct(Point, 1, 2));
  log(`${round} derived`, () => construct(Point3, 1, 2));
  log(`${round} extending a built-in`, () => { const list = construct(List, 1, 2, 3); return [list instanceof List, list.length, list[2]]; });
  log(`${round} returning an object`, () => construct(Kept) === self);
  log(`${round} returning undefined`, () => construct(Primitive));
  log(`${round} function`, () => construct(Old, 'a'));
}
function Target() { this.same = new.target === Target; }
log('its new.target', () => [construct(Target), construct(Target)]);
Target.prototype = { constructor: { name: 'Replaced' } };
log('a replaced prototype', () => construct(Target));
Target.prototype = 5;
log('a primitive prototype', () => Object.getPrototypeOf(construct(Target)) === Object.prototype);
log('a getter as prototype', () => {
  const seen = [];
  const bound = function () {}.bind();
  Object.defineProperty(bound, 'prototype', { get() { seen.push('read'); return Array.prototype; } });
  const made = Reflect.construct(Point, [1, 2], bound);
  return [seen, Array.isArray(made), made instanceof Array];
});
log('bound class', () => construct(Point.bind(null, 8), 9));
log('proxy class', () => construct(new Proxy(Point, { construct: (t, args) => ({ trapped: args.length }) }), 1, 2));
log('built-in class', () => [construct(Map, [[1, 2]]).get(1), construct(Date, 5).getTime(), construct(Error, 'made')]);
const refused = (run) => { try { return run(); } catch (error) { return error.name; } };
log('arrow', () => refused(() => construct(() => {})));
log('async function', () => refused(() => construct(async function f() {})));
log('construct no function', () => construct({}));
log('constructor that throws', () => construct(class { constructor() { throw new RangeError('no'); } }));
log('derived without super', () => { try { construct(class extends Point { constructor() {} }); } catch (error) { return error.name; } });
log('construct inside construct', () => construct(class Outer { constructor() { this.inner = construct(Point, 1, new.target === Outer); } }));
log('call inside construct', () => construct(class Outer { constructor() { call(() => {}, null); this.after = new.target === Outer; } }));

// Throwing through the addon, and going on after it.
log('throw through', () => call(() => { throw new TypeError('through'); }, null));
log('throw a value', () => { try { call(() => { throw 17; }, null); } catch (error) { return ['caught', error]; } });
log('attempt', () => [attempt(() => { throw 'x'; }), attempt(() => 'fine')]);
log('finally', () => { const seen = []; try { try { call(() => { throw 1; }, null); } finally { seen.push('finally'); } } catch { seen.push('catch'); } return seen; });
log('throw two deep', () => attempt(() => call(() => call(() => { throw new Error('deep'); }, null), null)));
log('after throws', () => { let n = 0; for (let i = 0; i < 100; i++) try { call(() => { throw i; }, null); } catch (value) { n += value; } return n; });
log('many calls', () => sum((i) => i * 2, 1000));
log('many that collect', () => sum((i) => ({ list: new Array(50).fill(i) }).list.length, 20000));
log('callback that fails late', () => sum((i) => { if (i === 500) throw new Error(`at ${i}`); return i; }, 1000));
log('inside a generator', () => { function* g() { yield call(() => 1, null); yield call((x) => x + 1, null, yield 'middle'); } const it = g(); return [it.next().value, it.next().value, it.next(4).value]; });
log('resuming a generator', () => { function* g() { yield 1; yield 2; } const it = g(); return [call(it.next, it).value, call(() => it.next().value, null), it.next().done]; });
log('recursion', () => { const down = (n) => (n === 0 ? 0 : 1 + call(down, null, n - 1)); return down(200); });
log('overflow', () => { const down = () => call(down, null); try { down(); } catch (error) { return error instanceof RangeError; } });
log('after the overflow', () => call((x) => x, null, 'fine'));

// The stack names the functions on both sides.
const frames = (error) => error.stack.split('\n').slice(1).map((line) => /at (?:async )?(?:new )?([\w.]+) \(/.exec(line)?.[1] ?? '-');
const own = (names) => names.filter((name) => ['inner', 'middle', 'outer', 'Built'].includes(name));
function inner() { return own(frames(new Error('stack'))); }
function middle() { return call(inner, null); }
function outer() { return call(middle, null); }
log('stack', () => outer());
log('stack through a constructor', () => { class Built { constructor() { this.stack = call(inner, null); } } return construct(Built).stack; });
log('stack of a thrown error', () => { function outer() { call(function middle() { throw new Error('x'); }, null); } try { outer(); } catch (error) { return own(frames(error)); } });
log('stack position', () => {
  const error = call(() => new Error('here'), null);
  return error.stack.split('\n').slice(1, 3).map((line) => /calls\.cjs:(\d+:\d+)/.exec(line)?.[1]);
});

// Properties.
const symbol = Symbol('s');
const keyed = { key: 1, [symbol]: 2, 5: 3, none: undefined };
log('has', () => ['key', symbol, 5, '5', 'none', 'missing', 'toString'].map((key) => has(keyed, key)));
log('has in an array', () => [0, '1', 2, 'length', 'map'].map((key) => has([1, , 2], key)));
log('has of a function', () => [has(Point, 'prototype'), has(Point, 'key'), has(given, 'name')]);
log('has with a trap', () => [hasKey(new Proxy({}, { has: (t, key) => key === 'key' })), has(new Proxy({}, { has: () => false }), 'x')]);
log('has with a trap that throws', () => hasKey(new Proxy({}, { has() { throw new Error('trap'); } })));
log('has on a chain with a proxy', () => hasKey(Object.create(new Proxy({}, { has: () => true }))));
log('has calls no getter', () => hasKey({ get key() { throw new Error('getter'); } }));
log('has by object', () => has(keyed, { toString: () => 'key' }));
log('has of primitives', () => ['text', 5, true].map((value) => hasKey(value)));
log('has of undefined', () => hasKey(undefined));
log('has of null', () => has(null, 'x'));
log('edit a primitive', () => [edit('text', 'a', 1), edit(5, 'a', 1)]);
log('status and exception of undefined', () => { const [threw, error] = attempt(() => edit(undefined, 'a', 1)); return [threw, error?.name]; });
log('instanceof', () => [instance([], Array), instance(5, Number), instance({}, {}), instance({}, 5), instance({}, undefined)]);
log('receiver of a primitive', () => [given.call(5), given.call('s')].map((all) => [typeof all[4], all[4].constructor.name]));

// Text.
const [high, low] = [String.fromCharCode(0xd83d), String.fromCharCode(0xde00)];
for (const [string, size] of [['', 8], ['hello', 64], ['hello', 6], ['hello', 5], ['hello', 1], ['héé', 4], ['héé', 3], ['π≈3', 5], ['a😀b', 5], ['a😀b', 6],
  [high, 8], [`x${low}y`, 8], ['x'.repeat(20) + 'é', 22], [`${'ab'.repeat(5)}${'cd'.repeat(5)}`.slice(3, 12), 12]])
  log(`text ${JSON.stringify(string)} ${size}`, () => text(string, size));
log('text of a number', () => text(5, 8));

// What a program does to the globals changes nothing inside Node-API.
const { Reflect: reflect, Object: object, Array: array, Error: error } = globalThis;
const broken = () => { throw new TypeError('replaced'); };
globalThis.Reflect = { has: broken, get: broken, set: broken, ownKeys: broken, deleteProperty: broken, construct: broken, apply: broken };
globalThis.Object = globalThis.Array = globalThis.Error = broken;
const kept = [reflect.has, object.hasOwn, reflect.deleteProperty, reflect.ownKeys];
reflect.has = object.hasOwn = reflect.deleteProperty = reflect.ownKeys = broken;
let replaced;
try { replaced = [edit({ a: 1 }, 'b', 2), has({ x: 1 }, 'x'), hasKey({ key: 1 }), construct(Point, 1, 2)]; } catch (thrown) { replaced = thrown; }
[reflect.has, object.hasOwn, reflect.deleteProperty, reflect.ownKeys] = kept;
globalThis.Reflect = reflect;
globalThis.Object = object;
globalThis.Array = array;
globalThis.Error = error;
console.log(`replaced globals: ${show(replaced)}`);
