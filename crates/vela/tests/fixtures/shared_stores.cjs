// One constructor for several classes: its stores meet another structure each time, and what one
// class found must not be used for another whose prototype decides the store.
function Base() {
  this.a = 1; this.b = 2; this.c = 3; this.d = 4; this.e = 5; this.f = 6;
}
function sub(define) {
  function Sub() { Base.call(this); }
  Object.setPrototypeOf(Sub.prototype, Base.prototype);
  define?.(Sub.prototype);
  return Sub;
}
const log = [];
const classes = [
  sub(),
  sub((proto) => Object.defineProperty(proto, 'c', { set(value) { log.push(value); } })),
  sub(),
  sub((proto) => Object.defineProperty(proto, 'e', { value: 'fixed' })),
  sub(),
];
for (let round = 0; round < 3; round++) {
  for (const Class of classes) console.log(round, JSON.stringify(new Class()), new Class().e);
}
console.log(log.join());

// The prototype all share gets a setter, then loses it.
Object.defineProperty(Base.prototype, 'f', { configurable: true, set(value) { log.push('f' + value); } });
for (const Class of classes) console.log(JSON.stringify(new Class()));
delete Base.prototype.f;
for (const Class of classes) console.log(JSON.stringify(new Class()));
console.log(log.join());

// Properties that are there but may not be written, and functions, arrays and proxies beside objects.
const targets = [{}, [], () => {}, Object.freeze({}), new Proxy({}, {}), class {}, Object.create(null), new Uint8Array(2)];
for (let round = 0; round < 3; round++) {
  for (const target of targets) {
    try {
      (function (object) { 'use strict'; object.name = round; object.length = round; })(target);
      console.log(typeof target, target.name, target.length);
    } catch (error) {
      console.log(error.name);
    }
  }
}
