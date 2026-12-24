// `fill` over holes: as elements are set, which a prototype with indices sees.
const show = (name, value) => console.log(name, value, Object.keys(value).join());
show('whole', new Array(4).fill(0));
show('from', new Array(4).fill(0, 2));
show('to', new Array(4).fill(0, 0, 1));
show('nothing', new Array(3).fill(0, 5));
show('holey', [1, , 3].fill('x', 1, 2));
show('negative', [, , , 4].fill(9, -4, -1));
show('objects', new Array(2).fill({ a: 1 }));
show('frozen', (() => { try { return Object.freeze(new Array(2)).fill(1); } catch (error) { return [error.name]; } })());
class More extends Array { }
show('subclass', new More(3).fill(1));
show('then', new Array(3).fill().map((_, i) => i * 2));
// Nothing is printed while the prototype is changed: that would go through it too.
const calls = [];
Object.defineProperty(Array.prototype, 1, { configurable: true, get() { return 'inherited'; }, set(value) { calls.push(value); } });
const seen = new Array(3).fill(7);
const keys = Object.keys(seen).join();
const one = seen[1];
delete Array.prototype[1];
console.log(calls, keys, one);
class Own extends Array { }
Object.defineProperty(Own.prototype, 0, { configurable: true, set(value) { calls.push('own ' + value); } });
console.log(Object.keys(new Own(2).fill(5)).join(), calls);
