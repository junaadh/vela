// What words.c prints, in JavaScript.
import { apart, change, found, given, part, rest, rows, tables, total } from './words.ts';

const show = (name, values) => console.log(name, [...values].map((value) => Object.is(value, -0) ? '-0' : String(value)).join(' '));
const out = () => new Float64Array(80).fill(-7);
let to = out();
tables(to);
show('tables', to);
for (const seed of [0, 3, -1.5, 1e20]) {
  to = out();
  apart(to, seed);
  show('apart', to.subarray(0, 24));
  to = out();
  given(to, seed);
  show('given', to.subarray(0, 12));
}
const values = Float64Array.from({ length: 10 }, (_, at) => at + 1);
const ends = [0, 1, 4, 9, 10, 11, 1e10, 1e300, -0, -1, -4, -10, -11, -1e300, 0.9, -0.9, 3.5, -3.5, NaN, Infinity, -Infinity];
for (const from of ends) {
  for (const until of ends) {
    to = new Float64Array(7);
    part(to, values, from, until);
    show('part', to);
  }
  const some = values.slice();
  change(some, from);
  show('change', some);
}
for (const wanted of [1, 7, 10, 20]) show('found', [found(values, wanted)]);
const numbers = [0, -0, 1, -1, 2, -2, 3, 7, -7, 0.5, -0.5, 5.25, 9007199254740991, -9007199254740992, 1e300, Infinity, -Infinity, NaN];
for (const a of numbers) show('rest', numbers.map((b) => rest(a, b)));
for (const width of [1, 2, 3, 5, 12, 40]) {
  const picture = Float64Array.from({ length: 24 }, (_, at) => (at * 7) % 11 - 3);
  const made = new Float64Array(width === 5 ? 9 : 30);
  rows(picture, width, made);
  show('rows', picture);
  show('rows', made);
}
show('total', [total(new BigUint64Array([1n, 0xffffffffffffffffn, 5n]), new Float32Array([0.1, 0.2, 0.3]))]);
