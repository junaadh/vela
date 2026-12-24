// Equality of large views, and own properties that are not indexes. view_equality.txt is what Node 26 prints.
'use strict';
const assert = require('node:assert');
const { inspect, isDeepStrictEqual } = require('node:util');

const size = 8 << 20;
const [one, two] = [new Uint8Array(size).fill(3), new Uint8Array(size).fill(3)];
console.log(isDeepStrictEqual(one, two), isDeepStrictEqual(one.buffer, two.buffer));
two[size - 1] = 4;
console.log(isDeepStrictEqual(one, two), isDeepStrictEqual(one.buffer, two.buffer));
two[size - 1] = 3;
two.name = 'x';
console.log(isDeepStrictEqual(one, two));
one.name = 'x';
console.log(isDeepStrictEqual(one, two));
one[Symbol('s')] = 1;
console.log(isDeepStrictEqual(one, two));

const bytes = Uint8Array.of(0, 0, 128, 63, 0, 0, 0, 64).buffer;
const views = [Float32Array, Int16Array, DataView, Uint8Array].map((View) => new View(bytes));
for (const view of views) console.log(views.map((other) => isDeepStrictEqual(view, other)).join());
console.log(isDeepStrictEqual(new DataView(bytes, 4), new DataView(bytes.slice(4))));
assert.throws(() => assert.deepStrictEqual(Int16Array.of(1, 2), Int16Array.of(1, 3)), { code: 'ERR_ASSERTION' });

const list = [1, 2];
list['01'] = 'a';
list[4294967295] = 'b';
list.named = 'c';
Object.defineProperty(list, 1, { enumerable: false });
Object.defineProperty(list, 'hidden', { value: 'd', enumerable: false });
console.log(list, inspect(list, { showHidden: true }));
console.log(Object.assign(Uint16Array.of(5), { '-1': 'e', key: 'f' }), Object.assign(new String('ab'), { 5: 'g', key: 'h' }));
console.log(isDeepStrictEqual(list, [1, 2]), Object.getOwnPropertyNames(list));
