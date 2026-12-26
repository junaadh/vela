for (const name of ['some', 'every', 'find', 'findIndex', 'findLast', 'findLastIndex']) {
  for (const hit of [true, 'yes', 1n, {}, NaN, '']) {
    const a = [10, 20, 30];
    const seen = [];
    const result = a[name]((x, i) => {
      seen.push(i);
      if (i !== 1) return name === 'every';
      a[i] = 99;
      return name === 'every' ? !hit : hit;
    });
    console.log(name, seen.join(), result);
  }
}
const a = [1, , 3];
Object.defineProperty(a, 2, { get() { throw Error('too far'); } });
console.log(a.findIndex(x => x === undefined), a.some(x => x === 1));
for (let n = 0; n < 3; n++) {
  const f = function (x) { return this.n + x + arguments.length + n; };
  console.log([1,2,3].map(f, {n:10}).join());
  console.log([1,2,3].map(new Proxy(f, {}), {n:20}).join());
  console.log([1,2,3].map((...xs) => xs[0] + xs.length).join());
}
