'use strict';
// A function whose rest array is all that it makes still has its garbage collected.
const rest = (...r) => r;
let last;
const before = process.memoryUsage().rss;
for (let i = 0; i < 5e6; i++) last = rest(i, 1);
console.log(last, process.memoryUsage().rss - before < 400e6);

// What a call has only in hand is kept: the receiver, the function, the arguments.
class Box {
  constructor(...items) { this.items = items; }
  static of(...items) { return new this(...items); }
  get maker() { return (...r) => [this.items.length, ...r]; }
}
let sum = 0;
for (let i = 0; i < 3e5; i++) {
  sum += Box.of({ i }, [i]).maker({ v: 1 }, 2)[1].v;
  sum += ((...r) => r[0].n + r[1][0])({ n: 1 }, [2]);
  sum += (function (...r) { return this.k + r.length; }).call({ k: 1 }, 1, 2);
  sum += (function (...r) { return this.k + r[0].k; }).bind({ k: 1 }, { k: 2 })();
}
console.log(sum);
console.log(Array.from({ length: 3e5 }, (...r) => r).reduce((n, r) => n + r.length, 0));
