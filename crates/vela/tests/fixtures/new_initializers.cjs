// Constructors that only store parameters, constants, {} and []. Each is used often enough for
// its caches to know it, then what it relies on changes.
const twice = (make) => { make(1); make(2); return make(3); };
class Empty {}
class Constants { constructor(a) { this.n = null; this.s = 's'; this.long = 'a string of some length'; this.a = a; this.zero = 0; this.yes = true; this.none = undefined; this.half = 1.5; this.minus = -1; } }
class Fields { list = []; map = {}; count = 0; #hidden = 1; get hidden() { return this.#hidden; } }
class Plain { list = []; map = {}; count = 0; }
class Chain { constructor() { this.a = this.b = 1; } }
function Old(a, b) { this.a = a; this.items = []; this.b = b; }
class Child extends Plain { constructor() { super(); this.own = 1; } }
class Passes extends Constants {}
for (const make of [() => new Empty(), (i) => new Constants(i), () => new Fields(), () => new Plain(), () => new Chain(), (i) => new Old(i), () => new Child(), (i) => new Passes(i)]) {
  const made = twice(make);
  console.log(made, Object.keys(made).join(), Object.getPrototypeOf(made).constructor.name);
}
console.log(new Fields().hidden);

// Every instance has its own list and object.
const lists = [1, 2, 3, 4].map(() => new Plain());
lists[0].list.push(1);
lists[0].map.x = 1;
console.log(lists.map((it) => it.list.length + Object.keys(it.map).length).join(), lists[1].list !== lists[2].list);

// Called without `new`.
const target = {};
Old.call(target, 1, 2);
console.log(target);
try { Empty(); } catch (error) { console.log(error.name); }
console.log(Reflect.construct(Plain, [], Empty) instanceof Empty, new Old().a, new Old(1, 2, 3).b);

// A setter and a read-only property on the chain, after the caches know the constructor.
class Watched { constructor() { this.list = []; this.x = 1; this.y = 2; } }
const watched = () => new Watched();
twice(watched);
const calls = [];
Object.defineProperty(Watched.prototype, 'x', { configurable: true, set(value) { calls.push(value, Object.keys(this).join()); } });
console.log(Object.keys(watched()).join(), calls);
delete Watched.prototype.x;
Object.defineProperty(Watched.prototype, 'y', { configurable: true, value: 9 });
try { watched(); } catch (error) { console.log(error.name, error.message); }
delete Watched.prototype.y;
console.log(watched());
Object.setPrototypeOf(Watched.prototype, { set list(value) { calls.push('list', Array.isArray(value)); } });
console.log(Object.keys(watched()).join(), calls.slice(2));

// Another prototype, and a constructor that returns something.
function Swapped() { this.a = 1; }
const swapped = () => new Swapped();
twice(swapped);
Swapped.prototype = { b: 2 };
console.log(swapped().b, swapped().a);
function Gives() { this.a = 1; return [1]; }
console.log(twice(() => new Gives()));

// Array literals of all lengths, with what the garbage collector finds in them.
const kept = [];
for (let i = 0; i < 200000; i++) {
  const it = new Plain();
  it.list.push(i);
  if (i % 1000 === 0) kept.push([it, [i], [i, 'x' + i, {}], [], [[], [i]], [1, 2, 3, 4, 5, 6, 7, 8, 9]]);
}
console.log(kept.every(([it, one, three, none, deep, nine], i) => it.list[0] === i * 1000 && one[0] === i * 1000 && three[1] === 'x' + i * 1000 &&
  none.length === 0 && deep[1][0] === i * 1000 && nine.length === 9 && nine[8] === 9), kept.length);
const grown = [];
for (let i = 0; i < 100; i++) grown.push(i);
const small = [1, 2];
small.push(3, 4, 5, 6);
small[8] = 9;
console.log(grown.length, small);
