// Objects used as dictionaries: grown twice in one order while other keys are looked up,
// branched off, emptied from either end and grown again.
const N = 3000;
const keys = Array.from({ length: N }, (_, i) => 'dir/file' + i);
const fill = () => { const o = {}; for (let i = 0; i < N; i++) { if (o['no' + (i % 7)] !== undefined || Object.hasOwn(o, keys[i])) throw new Error('there'); o[keys[i]] = i; } return o; };
const sum = (o) => Object.keys(o).reduce((s, k) => (s * 31 + k.length + o[k]) % 1000003, 0);
const all = [fill(), fill(), fill()];
console.log(all.map(sum));
const [a, b, c] = all;
b.extra = 1; c.other = 2;
console.log('extra' in a, 'other' in b, 'extra' in c, a.extra, b.extra, c.extra, c.other, a[keys[N - 1]], b[keys[0]]);
for (let i = N - 1; i >= 1500; i--) { delete a[keys[i]]; if (keys[i] in a || a[keys[i - 1]] !== i - 1) throw new Error('deleted ' + i); }
console.log(Object.keys(a).length, sum(a), b[keys[2000]]);
for (let i = 1500; i < N; i++) a[keys[N + 1499 - i]] = i;
console.log(Object.keys(a).length, sum(a), a[keys[1500]], a[keys[N - 1]], sum(b), sum(c));
for (let i = 0; i < 1000; i++) delete a[keys[i]];
a.last = 5;
console.log(Object.keys(a)[0], Object.keys(a).at(-1), sum(a), a[keys[999]], a[keys[1000]]);
const twice = JSON.parse(JSON.stringify(b)), again = JSON.parse(JSON.stringify(b), (k, v) => v);
console.log(sum(twice), sum(again), twice.extra, again.nothing);
