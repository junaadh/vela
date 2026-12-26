// Spread and array patterns of collections, their iterators and strings, and what turns the
// ordinary way off.
const show = (label, v) => console.log(label, JSON.stringify(v), v.length);
const set = new Set([1, 2, 3]);
const map = new Map([['a', 1], ['b', 2]]);
show('set', [...set]);
show('map', [...map]);
show('keys', [...map.keys()]);
show('values', [...map.values()]);
show('entries', [...set.entries()]);
show('string', [...'a\u{1F600}b']);
set.delete(2);
set.add(4);
show('after delete', [...set]);
show('empty', [...new Set()]);
show('between', [0, ...set, 9, ...map.keys()]);
const half = map.keys();
half.next();
show('half used', [...half]);
show('used up', [...half]);
console.log(half.next());
const it = new Set([5, 6, 7, 8]).values();
const [first, , third] = it;
console.log(first, third, it.next());
const [a, b = 'none'] = new Set(['only']);
console.log(a, b);
const fresh = [...set];
fresh.push('x');
show('its own', [...set]);

const iterate = Set.prototype[Symbol.iterator];
Set.prototype[Symbol.iterator] = function () {
  console.log('patched Set iterator');
  return ['p'][Symbol.iterator]();
};
show('patched', [...set]);
Set.prototype[Symbol.iterator] = iterate;

const own = new Set([1]);
own[Symbol.iterator] = () => ['own'][Symbol.iterator]();
show('own iterator', [...own]);

class Sub extends Set {
  *[Symbol.iterator]() {
    yield 'sub';
  }
}
show('subclass', [...new Sub([1])]);

const mine = map.keys();
mine.next = () => ({ done: true });
show('own next', [...mine]);

const proto = Object.getPrototypeOf(map.keys());
const next = proto.next;
let calls = 0;
proto.next = function () {
  calls++;
  return next.call(this);
};
show('patched next', [...map.keys()]);
console.log(calls);
proto.next = next;

const strings = String.prototype[Symbol.iterator];
String.prototype[Symbol.iterator] = function* () {
  yield 'patched';
};
show('patched string', [...'abc']);
String.prototype[Symbol.iterator] = strings;

Object.defineProperty(Array.prototype, 0, { configurable: true, set() { console.log('setter'); }, get() { return 'from prototype'; } });
const spread = [...new Set(['mine'])];
console.log(Object.getOwnPropertyNames(spread).join(), spread[0]);
const [p, q] = new Set(['one']);
console.log(p, q);
delete Array.prototype[0];
for (const value of [null, undefined, 5, {}]) {
  try {
    console.log([...value]);
  } catch (error) {
    console.log(error.constructor.name, error.message.length > 0);
  }
}
