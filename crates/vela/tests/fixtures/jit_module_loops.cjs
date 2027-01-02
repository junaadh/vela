// Loops of a module, which keeps the module's variables in registers while it runs them: what they
// have is in their places wherever else they are read.
const say = (...all) => console.log(all.map(String).join(' '));
const N = 3000000;
const p = new Uint8Array(3000).map((_, i) => i * 7);

let s = 0, f = 0.5;
for (let i = 0; i < N; i++) { s = (s + i) | 0; f += 0.25; }
say('sum', s, f);

let c = -1;
for (let i = 0; i < p.length; i++) { c ^= p[i]; for (let k = 0; k < 800; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1)); }
say('crc', (c ^ -1) >>> 0);

// A variable that changes kind, and one that a function reads after.
let value = 1, seen = 0;
const read = () => [value, seen];
for (let i = 0; i < N; i++) { if (i === 2000000) value = 0.5; if (i === 2500000) value = 'x'; if (i < 2600000) seen += typeof value === 'number' ? value : 1; }
say('kinds', read(), value);

// Past what an int32 holds.
let big = 2147000000;
for (let i = 0; i < N; i++) big += 1;
say('big', big);

// What is thrown leaves the variables as they were then.
let at = 0, sum = 0;
try { for (let i = 0; i < N; i++) { at = i; sum += p[i % 3000]; if (i === 2400000) null.x; } } catch (e) { say('throws', e.constructor.name, at, sum); }

// An operand whose valueOf reads and writes the variables, in the middle of the loop.
let count = 0, total = 0;
const odd = { valueOf() { count += 1000; return total % 7; } };
for (let i = 0; i < N; i++) { total += 1; count += 1; if (i % 700000 === 699999) total += odd * 1; }
say('valueOf', count, total);

// A typed array that is another one by the time round.
let a = new Int32Array(100).fill(1), hit = 0;
for (let i = 0; i < N; i++) { if (i === 2200000) a = new Float64Array(100).fill(0.5); hit += a[i % 100]; }
say('swapped', hit);

// Read before its declaration.
try { for (let i = 0; i < N; i++) { if (i === 2000000) later += 1; } } catch (e) { say('tdz', e.constructor.name); }
let later = 1;
say('later', later);
