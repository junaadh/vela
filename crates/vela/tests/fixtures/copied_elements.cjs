// Arrays the engine copies from a Map, a Set or an array: spreads, Array.from and slices.
const show = (name, value) => console.log(name, JSON.stringify(value, (_, v) => (v === undefined ? 'undefined' : v)), Array.isArray(value) ? value.length : '');
const set = new Set([1, 'two', null, undefined, 3.5]);
const map = new Map([['a', 1], ['b', { c: 2 }], [NaN, undefined]]);
show('set', [...set]);
show('map', [...map]);
show('keys', [...map.keys()]);
show('values', [...map.values()]);
show('set entries', [...set.entries()]);
show('empty', [...new Set(), ...new Map()]);
set.delete('two');
map.delete('a');
set.add('two');
show('after a delete', [...set]);
show('after a delete', [...map]);
const pairs = [...map];
pairs[0][1] = 'changed';
show('pairs are new', [...map]);
show('Array.from', Array.from(set));
show('Array.from, mapped', Array.from(map, ([k, v], i) => [i, String(k), typeof v]));

// Part of an iterator taken, then the rest.
for (const made of [() => new Set([1, 2, 3, 4]).values(), () => new Map([[1, 'a'], [2, 'b'], [3, 'c'], [4, 'd']]).entries()]) {
  const it = made();
  it.next();
  const [second] = it;
  show('second', second);
  show('closed or not', [...it]);
  show('ended', it.next());
}
const [x, y, z] = new Set(['p', 'q']);
show('destructured', [x, y, z]);
const [m1, ...rest] = new Map([[1, 2], [3, 4], [5, 6]]);
show('first and rest', [m1, rest]);
const live = new Set([1, 2]);
const it = live.values();
it.next();
live.delete(1);
live.delete(2);
live.add(7);
live.add(8);
show('changed under it', [...it]);
live.add(9);
show('an ended one stays ended', [...it]);

const list = [0, 1, 2, 3, 4, 5];
for (const args of [[], [2], [2, 4], [-2], [-4, -1], [4, 2], [9], [0, 99], [NaN, 2.9], ['1', '3'], [undefined, undefined], [null, 2], [-99, 1], [-Infinity, Infinity]]) {
  show('slice ' + args.map(String), list.slice(...args));
}
const holes = [1, , 3, , 5].slice(1, 4);
console.log('holes', 0 in holes, 1 in holes, 2 in holes, holes.length);
const copy = list.slice();
copy.push(6);
copy[0] = 'x';
show('a copy', [list.length, list[0], copy.length, copy[0]]);
show('of arguments', (function () { return Array.prototype.slice.call(arguments, 1); })(1, 2, 3));
class List extends Array {}
console.log('species', List.from([1, 2, 3]).slice(1) instanceof List, List.from([1, 2, 3]).slice(1).length);

// Many of them, with collections in between.
let sum = 0;
for (let i = 0; i < 20000; i++) {
  const made = [...new Set([i, { i }, 'k' + i])].concat([...new Map([[i, [i]]])]).slice(1);
  sum += made[0].i + made[1].length + made[2][1][0];
}
console.log('many', sum);
