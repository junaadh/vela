'use strict';
// Whether a typed array asks for its species, by what a program changed.
const how = process.argv[2];
if (how === undefined) {
  for (const how of ['nothing', 'base', 'own', 'own and base', 'constructor of a prototype', 'constructor of an array', 'an array and base', 'no constructor'])
    console.log(how + '\n' + require('child_process').execFileSync(process.execPath, [__filename, how], { encoding: 'utf8' }));
  return;
}
const TypedArray = Object.getPrototypeOf(Uint8Array);
class Derived extends Uint8Array {}
class Sixteen extends Uint8Array { static get [Symbol.species]() { return Uint16Array; } }
const arrays = { plain: new Uint8Array([1, 2, 3]), other: new Uint16Array([1, 2, 3]), derived: new Derived([1, 2, 3]), sixteen: new Sixteen([1, 2, 3]), buffer: Buffer.from('abc') };
let asked = [];
const species = (where) => ({ get() { asked.push(where + ' ' + this.name); return this; }, configurable: true });
if (/own/.test(how)) Object.defineProperty(Uint8Array, Symbol.species, species('own'));
if (/base/.test(how)) Object.defineProperty(TypedArray, Symbol.species, species('base'));
if (/of a prototype/.test(how)) Object.defineProperty(Uint8Array.prototype, 'constructor', { get() { asked.push('constructor'); return Uint8Array; }, configurable: true });
if (/an array/.test(how)) Object.defineProperty(arrays.plain, 'constructor', { value: Uint8Array });
if (how === 'no constructor') { arrays.plain.constructor = undefined; arrays.other.constructor = 1; }
// V8 remembers the change of one array for all others; Vela looks at the one that is asked.
if (/an array/.test(how)) delete arrays.other;
for (const name in arrays) for (const method of ['map', 'filter', 'slice', 'subarray']) {
  asked = [];
  let made;
  try { made = arrays[name][method](method === 'slice' || method === 'subarray' ? 1 : (n) => n).constructor.name; } catch (error) { made = error.message; }
  console.log(' ', name, method, made, asked.join());
}
