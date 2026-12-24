// What a bound function says of itself, looked at in every way before anything else is.
const { inspect, types } = require('node:util');
const show = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, e.constructor.name, e.message); }
};
function three(a, b, c) { return [this?.id, a, b, c]; }
class Base { constructor(a) { this.a = a; this.target = new.target === Base; } method(a) { return [this, a]; } static own() { return this; } }
const makers = {
  function: () => three.bind({ id: 1 }),
  args: () => three.bind({ id: 1 }, 'x', 'y'),
  many: () => three.bind({ id: 1 }, 1, 2, 3, 4, 5),
  arrow: () => ((a, b) => [a, b]).bind(null, 1),
  method: () => Base.prototype.method.bind(7),
  class: () => Base.bind(null, 'given'),
  twice: () => three.bind({ id: 1 }, 'x').bind({ id: 2 }, 'y'),
  anonymous: () => (() => function () {})().bind(),
  wide: () => ({ näme中() {} }).näme中.bind(),
  native: () => Array.prototype.push.bind([]),
  async: () => (async function waits(a) { return a; }).bind(null, 5),
  generator: () => (function* gives(a) { yield a; }).bind(null, 5),
};
for (const [name, make] of Object.entries(makers)) {
  show(name + ' name', () => JSON.stringify(make().name));
  show(name + ' length', () => make().length);
  show(name + ' keys', () => Reflect.ownKeys(make()));
  show(name + ' descriptors', () => Object.getOwnPropertyDescriptors(make()));
  show(name + ' has', () => [Object.hasOwn(make(), 'name'), 'prototype' in make(), make().prototype]);
  show(name + ' proto', () => Object.getPrototypeOf(make()) === Function.prototype);
  show(name + ' text', () => make().toString());
  show(name + ' tag', () => Object.prototype.toString.call(make()));
  show(name + ' inspect', () => inspect(make()));
  show(name + ' json', () => JSON.stringify([make()]));
  show(name + ' async', () => types.isAsyncFunction(make()));
}
show('call', () => makers.args()('z', 'more'));
show('call twice', () => makers.twice()('z'));
show('apply', () => three.bind({ id: 3 }).apply({ id: 4 }, [1, 2]));
show('new', () => new (makers.class())('ignored'));
show('new target', () => Reflect.construct(makers.class(), [], Object) instanceof Base);
show('new arrow', () => new (makers.arrow())());
show('instanceof', () => [new Base(1) instanceof makers.class(), {} instanceof makers.class(), makers.class() instanceof Function]);
show('instanceof arrow', () => ({}) instanceof makers.arrow());
show('extends', () => { class D extends makers.class() {} return new D(); });

// The name and the length are those of the time it was bound.
function later(a, b) {}
const bound = later.bind();
Object.defineProperty(later, 'name', { value: 'changed' });
Object.defineProperty(later, 'length', { value: 9 });
show('kept', () => [bound.name, bound.length]);
show('renamed', () => [later.bind().name, later.bind(null, 1).length]);
Object.defineProperty(later, 'length', { value: -Infinity });
show('minus', () => later.bind().length);
Object.defineProperty(later, 'length', { value: Infinity });
show('endless', () => later.bind(null, 1).length);
delete later.name;
show('deleted', () => JSON.stringify(later.bind().name));
Object.defineProperty(later, 'name', { get() { return 'got'; } });
show('getter', () => later.bind().name);

// A bound function changed before anything read it.
show('written', () => { const f = makers.function(); f.extra = 1; f.name = 'no'; return [f.name, f.extra, Object.keys(f)]; });
show('deleted own', () => { const f = makers.function(); return [delete f.name, f.name === '', Reflect.ownKeys(f)]; });
show('frozen', () => { const f = Object.freeze(makers.function()); return [Object.isFrozen(f), f.name]; });
show('proto set', () => { const f = makers.function(); Object.setPrototypeOf(f, null); return [Object.getPrototypeOf(f), f.name, f.bind]; });
show('proto of target', () => { const f = () => {}; Object.setPrototypeOf(f, { mine: 1 }); return Function.prototype.bind.call(f).mine; });

// Kept through collections, with what they are bound to.
const kept = [];
for (let i = 0; i < 300000; i++) {
  const f = three.bind({ id: i }, 'a' + i);
  if (i % 60000 === 0) kept.push(f);
}
show('kept calls', () => kept.map((f) => f('b')));
show('kept names', () => kept.map((f) => f.name + f.length));
