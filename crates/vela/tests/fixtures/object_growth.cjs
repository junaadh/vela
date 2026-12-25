// Objects that get properties past the room they were made with, one store site for all of them:
// what a site remembers must not hide a setter, a read-only property or a proxy that came later.
function wide(n) {
  let body = '';
  for (let i = 0; i < n; i++) body += `this.p${i} = ${i % 3 ? i : 'null'};`;
  return new Function(`return function Wide() { ${body} }`)();
}
const sum = (object) => Object.entries(object).reduce((all, [name, value], at) => all + (name === 'p' + at ? value ?? 0 : NaN), 0);

for (const n of [3, 4, 5, 8, 9, 16, 17, 33, 63, 64, 65, 130]) {
  const Wide = wide(n);
  const made = [];
  for (let i = 0; i < 50; i++) made.push(new Wide());
  console.log(n, made.every((object) => sum(object) === sum(made[0]) && Object.keys(object).length === n), sum(made[0]));
}

function fill(object) {
  'use strict';
  for (const name of ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i']) object[name] = name;
  object.x0 = 0; object.x1 = 1; object.x2 = 2; object.x3 = 3; object.x4 = 4; object.x5 = 5; object.x6 = 6; object.x7 = 7;
  object.x8 = 8; object.x9 = 9;
  return object;
}
for (const prop of ['x0', 'x3', 'x7', 'x8']) {
  const proto = {};
  for (let i = 0; i < 20; i++) fill(Object.create(proto));
  const seen = [];
  Object.defineProperty(proto, prop, { configurable: true, set(value) { seen.push(value); }, get() { return 'got'; } });
  const object = fill(Object.create(proto));
  console.log(prop, seen, Object.hasOwn(object, prop), object[prop], Object.keys(object).join());
  Object.defineProperty(proto, prop, { value: 1, writable: false });
  try {
    fill(Object.create(proto));
  } catch (error) {
    console.log(error.name, error.message);
  }
  delete proto[prop];
  console.log(Object.keys(fill(Object.create(proto))).length);
}

// The object itself is a prototype others have looked through.
const base = {};
const child = Object.create(base);
const read = () => child.x7;
for (let i = 0; i < 20; i++) read(), fill({});
fill(base);
console.log(read(), child.x9);

// One that may not grow, and a proxy.
for (const stop of [Object.preventExtensions, Object.freeze]) {
  try {
    fill(stop({ a: 1, b: 1, c: 1, d: 1 }));
  } catch (error) {
    console.log(error.name, error.message);
  }
}
const names = [];
fill(new Proxy({}, { set(target, name, value) { names.push(name); return Reflect.set(target, name, value); } }));
console.log(names.join());

// A dictionary with many names, beside small ones of its class.
class Table {}
const big = new Table();
for (let i = 0; i < 3000; i++) big['k' + i] = i;
const small = Array.from({ length: 10 }, (_, i) => Object.assign(new Table(), { i }));
console.log(Object.keys(big).length, big.k2999, JSON.stringify(small));
