// Functions that only return a captured variable, called in every way, while the variable, the
// function and its place change.
const attempt = (f) => { try { return f(); } catch (error) { return `${error.name}: ${error.message}`; } };
let held = 0;
const read = () => held;
function named(a, b, c) { return held; }
const object = { read: () => held, named, get got() { return held; }, method() { return held; } };
const other = { read: () => 'other' };
class Holder { read() { return held; } static read() { return held; } get got() { return held; } }
const holder = new Holder();
const call = (f, ...rest) => f(...rest);
const plain = (f) => f();
const method = (o) => o.read();
const got = (o) => o.got;

const out = [];
for (let i = 0; i < 60; i++) {
  held = i % 7 ? i : { valueOf: () => i, toString: () => `o${i}` };
  out.push([read(), named(1), named(1, 2, 3, 4), object.read(), object.method(), object.got, holder.read(), Holder.read(), holder.got, plain(read), method(object), method(i % 5 ? holder : other), got(i % 3 ? object : holder), call(read, 1, 2), read.call(1), read.apply(null, [1]), read.bind(2)(), [0].map(read)[0], Reflect.apply(read, null, [])].join(' '));
}
console.log(out.join('\n'));

// Each closure its own variable, and the arguments are still evaluated, in order.
const make = (value) => ({ get: () => value, set: (next) => { value = next; } });
const many = Array.from({ length: 40 }, (_, i) => make(i));
let sum = 0; const order = [];
for (let round = 0; round < 30; round++) for (const one of many) { sum += one.get(order.length < 3 ? order.push(round) : 0); one.set(one.get() + round); }
console.log(sum, order, many.map((one) => one.get()).join());

// Not set yet: the error is the function's, and where it says.
const early = () => later;
const lines = (error) => error.stack.split('\n').slice(0, 3).map((line) => line.trim().replace(/\(.*[\\/]/, '(').replace(/at .*[\\/]/, 'at ')).join(' < ');
for (let i = 0; i < 3; i++) try { early(); } catch (error) { console.log(lines(error)); }
let later = 'later';
console.log(early(), early());
function again(set) { const f = () => inner; const first = attempt(f); let inner = set; return [first, f(), f()].join(); }
for (let i = 0; i < 3; i++) console.log(again(i));

// Kinds of function that do more than that.
async function eventually() { return held; }
function* steps() { return held; }
const arrow = async () => held;
held = 'end';
for (let i = 0; i < 3; i++) console.log(typeof eventually().then, typeof arrow().then, JSON.stringify(steps().next()), typeof new named(), new (class { constructor() { return object; } })() === object);
console.log(attempt(() => Holder()), attempt(() => new read()), read.length, named.length, named.name);
Promise.all([eventually(), arrow()]).then((values) => console.log(values));

// What it returns is called, and calls itself through it.
let self = () => self, depth = 0;
console.log(self()()()() === self);
const recursive = () => { const f = () => recursive; return depth++ < 50 ? f()() : 'bottom'; };
console.log(recursive());

// Closures made and dropped, with collections between.
let wrong = 0;
for (let round = 0; round < 80; round++) {
  const one = make(round), garbage = [];
  for (let i = 0; i < 3000; i++) garbage.push(() => i, { i });
  for (let i = 0; i < 4; i++) if (one.get() !== round || garbage[i * 2]() !== i) wrong++;
}
console.log(wrong);
