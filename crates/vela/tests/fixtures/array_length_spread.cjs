'use strict';
// The constructor's short cut, and every way past it.
const show = (a) => [a.length, JSON.stringify(a), Object.keys(a).join(), Object.getPrototypeOf(a) === Array.prototype];
const tries = [[], [0], [-0], [3], [1024], [1025], [100000], [4294967295], [-1], [1.5], [NaN], [4294967296], ['3'], [null], [undefined], [1, 2], [3n]];
for (const args of tries) {
  try {
    const a = new Array(...[]);
    let b;
    if (args.length === 0) b = new Array();
    else if (args.length === 1) b = new Array(args[0]);
    else b = new Array(args[0], args[1]);
    console.log(String(args[0]), b.length, b.length < 20 ? show(b).join(' ') : Object.keys(b).length, 0 in b, a.length);
  } catch (error) {
    console.log(String(args[0]), error.name, error.message);
  }
}
class Mine extends Array {}
const mine = new Mine(3);
console.log(mine instanceof Mine, mine.length, 0 in mine);
function Other() {}
const other = Reflect.construct(Array, [2], Other);
console.log(Object.getPrototypeOf(other) === Other.prototype, other.length);
console.log(new Array(3).fill(7).join(), new Array(4).fill(1, 1, 3), new Array(2));
const sparse = new Array(3);
sparse[1] = 1;
console.log(sparse, sparse.map((x) => x + 1), Object.entries(sparse).length);
Object.defineProperty(Array.prototype, 1, { get: () => 'seen', set: (v) => console.log('set', v), configurable: true });
const holey = new Array(3);
console.log(holey[1], new Array(3).fill(5)[1], new Array(1, 2)[1]);
delete Array.prototype[1];
const vm = require('vm');
const far = vm.runInNewContext('new Array(3)');
console.log(Array.isArray(far), far.length);
console.log(vm.runInNewContext('new Array(2) instanceof Array'));

// Spreading a collection iterator: all of it, after a delete, and part way.
const map = new Map();
const set = new Set();
for (let i = 0; i < 20; i++) { map.set('k' + i, i * 2); set.add(i); }
console.log([...map.keys()].join(), [...map.values()].join());
console.log([...map.entries()].length, [...set].join());
map.delete('k3'); set.delete(3);
console.log([...map.keys()].join(), [...map.values()].join(), [...set].join());
map.delete('k4'); map.set('k4', 'back');
const keys = map.keys(); keys.next(); keys.next();
console.log([...keys].join(), keys.next().done, [...keys].length);
const values = map.values(); values.next();
map.set('more', 1);
console.log([...values].join());
const [a, b] = map.keys(); const [, ...rest] = map.values();
console.log(a, b, rest.length, rest.at(-1));
console.log([...new Map().keys()].length, [...new Map([[1, 2]]).values()]);
