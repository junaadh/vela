'use strict';
// A literal that defines a property it already has, over and over at one site.
const show = (o) => JSON.stringify(Object.getOwnPropertyDescriptors(o));
const proto = { set a(v) { console.log('setter', v); } };
const sources = [{ a: 1, b: 2 }, { a: 'x', b: 2 }, { b: 2, a: 1 }, Object.freeze({ a: 1, b: 2 }), [7, 8], 'hi', null,
  Object.defineProperty({}, 'a', { value: 1, enumerable: true }), Object.create(proto), { get a() { return 'got'; }, b: 2 }];
for (let round = 0; round < 3; round++) {
  for (const source of sources) {
    const made = { ...source, a: round };
    console.log(show(made), Object.keys(made).join());
    const twice = { a: 0, ...source, a: round + 1, a: round + 2 };
    console.log(show(twice));
  }
}
let n = 0;
const getter = () => { n++; return { get a() { return n; }, a: n }; };
console.log(show(getter()), show(getter()));
function make(o, v) { return { ...o, __proto__: null, a: v }; }
console.log(show(make({ a: 1 }, 2)), Object.getPrototypeOf(make({}, 1)));
class Base { constructor(o) { return o; } }
class Field extends Base { a = 'field'; }
const targets = [{ a: 1 }, { a: 2 }, new Uint8Array(1), Object.defineProperty({}, 'a', { value: 1, writable: true, configurable: true }),
  new Proxy({ a: 1 }, { defineProperty(t, k, d) { console.log('trap', k, d.value); return Reflect.defineProperty(t, k, d); } }), { a: 3 }];
for (const target of targets) {
  new Field(target);
  console.log(show(target));
}
try { new Field(Object.freeze({ a: 1 })); } catch (error) { console.log(error.name, error.message); }
try { new Field(Object.defineProperty({}, 'a', { value: 1 })); } catch (error) { console.log(error.name, error.message); }
