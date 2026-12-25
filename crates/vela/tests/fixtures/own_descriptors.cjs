'use strict';
// Object.getOwnPropertyDescriptors of every kind of object.
const shown = (value) => typeof value === 'function' ? 'function ' + value.name : typeof value === 'symbol' || value === undefined ? String(value) : JSON.stringify(value);
function told(name, target) {
  const all = Object.getOwnPropertyDescriptors(target);
  console.log(name, Object.getPrototypeOf(all) === Object.prototype, Reflect.ownKeys(all).length);
  for (const key of Reflect.ownKeys(all).slice(0, 12)) {
    const parts = Reflect.ownKeys(all[key]).map((part) => part + ': ' + shown(all[key][part]));
    const own = Object.getOwnPropertyDescriptor(all, key);
    console.log(' ', String(key), '{', parts.join(', '), '}', own.writable && own.enumerable && own.configurable);
  }
}
const symbol = Symbol('s');
told('mixed', { z: 1, 10: 'ten', [symbol]: 2, a: undefined, 2: 'two', get g() { return 1; }, set g(v) {}, get only() { return 2; }, [Symbol.iterator]: null });
told('attributes', Object.defineProperties({}, { hidden: { value: 1 }, fixed: { value: 2, enumerable: true }, loose: { value: 3, writable: true, configurable: true }, got: { get: undefined } }));
told('empty', {});
told('frozen', Object.freeze({ a: 1, get b() { return 2; } }));
told('sealed', Object.seal({ a: 1 }));
told('without prototype', { __proto__: null, a: 1 });
told('own __proto__', JSON.parse('{"__proto__": 1, "b": 2}'));
class Kept { #secret = 1; shown = 2; static made = 3; static #hidden = 4; get secret() { return this.#secret + Kept.#hidden; } }
told('instance', new Kept());
told('class prototype', Kept.prototype);
told('class', Kept);
told('function', function named(a, b) {});
told('array', [1, , 3]);
told('array with names', Object.assign([1], { name: 'n' }));
told('string', 'ab');
told('String', Object('ab'));
told('number', 5);
told('typed array', new Uint8Array([7, 8]));
told('typed array with names', Object.assign(new Uint8Array(1), { name: 'n' }));
told('date', new Date(0));
told('map', new Map([[1, 2]]));
told('regexp', /a/g);
told('strict arguments', (function () { return arguments; })(1));
told('mapped arguments', Function('a', 'b', 'a = 9; delete arguments[1]; return arguments;')(1, 2, 3));
told('proxy', new Proxy({ a: 1, b: 2 }, { ownKeys: () => ['b', 'a'], getOwnPropertyDescriptor: (target, key) => key === 'a' ? undefined : Reflect.getOwnPropertyDescriptor(target, key) }));
told('proxy without traps', new Proxy({ a: 1 }, {}));
console.log(Object.keys(Object.getOwnPropertyDescriptors(globalThis)).includes('setTimeout'), 'toString' in Object.getOwnPropertyDescriptors(Object.prototype));
for (const none of [undefined, null]) {
  try { Object.getOwnPropertyDescriptors(none); } catch (error) { console.log(error.name, error.message); }
}
// Neither what a program puts in its place nor what objects inherit has a say.
const real = Object.getOwnPropertyDescriptor;
Object.getOwnPropertyDescriptor = () => { throw new Error('asked'); };
Object.defineProperty(Object.prototype, 'x', { configurable: true, set() { throw new Error('set'); } });
const [one, two] = [Object.getOwnPropertyDescriptors({ x: 1 }), Object.getOwnPropertyDescriptors(Object.assign([], { y: 1 }))];
Object.getOwnPropertyDescriptor = real;
delete Object.prototype.x;
console.log(one.x.value, two.y.value);
const copy = Object.create(Object.prototype, Object.getOwnPropertyDescriptors({ n: 1, get twice() { return this.n * 2; } }));
copy.n = 4;
console.log(copy.twice);
import('node:path').then((space) => {
  const all = Object.getOwnPropertyDescriptors(space);
  console.log(all.sep, all[Symbol.toStringTag], Object.keys(all).length === Object.keys(space).length);
});
let kept = [];
for (let i = 0; i < 30000; i++) { const all = Object.getOwnPropertyDescriptors({ i, text: 'number ' + i }); if (i % 1000 === 0) kept.push(all); }
console.log(kept.every((all, i) => all.i.value === i * 1000 && all.text.value === 'number ' + i * 1000));
