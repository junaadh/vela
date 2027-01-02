// Functions whose code is gone into for little, as what it calls has none yet, and is made again meanwhile, as what it
// is given changes kind: what they give has to be what it always was. Arguments: a seed and how many rounds.
let seed = Number(process.argv[2]) || 1;
const rounds = Number(process.argv[3]) || 400;
const random = (n) => (seed = (seed * 48271) % 2147483647) % n;
const fresh = (i) => Function('x', 'y', `const t = (x + ${i}) | 0; return t % 3 === 0 ? t + y : t - ${i % 7};`);

// Calls in a row, and in loops, so that there are many places to come back to.
function row(calls, values, at) {
  let sum = 0;
  for (let i = 0; i < 24; i++) {
    const a = calls[(at + i) % calls.length](sum, i);
    const b = calls[(at + i * 3) % calls.length](a | 0, values[i % values.length]);
    sum = (sum + (typeof b === 'number' ? b : String(b).length)) | 0;
    if (i % 5 === 4) sum ^= calls[(at * 7 + i) % calls.length](i, sum) | 0;
  }
  return sum;
}
function mixed(calls, values, at) {
  let out = '';
  for (const value of values) {
    const got = calls[at++ % calls.length](value, 1);
    out += typeof got === 'number' ? (got | 0) % 10 : typeof got;
    if (out.length > 30) out = out.slice(-9);
  }
  return out;
}
function counts(f, n) {
  let sum = 0;
  for (let i = 0; i < n; i++) sum = (sum + f(sum, i)) | 0;
  return sum;
}

function feed(f, value, n) {
  let length = 0;
  for (let i = 0; i < n; i++) length += String(f(value, i)).length;
  return length;
}
// The same few functions by callers that are new, and so interpreted, until they rest; then by a loop that has code,
// with what they have no way for, so that they are made again; and then steps enough to try them again.
function again(round) {
  const few = [fresh(round), fresh(round + 5), (x, y) => (x + y) | 0];
  let sum = 0;
  for (let k = 0; k < 4; k++) {
    for (const f of few) sum = (sum + counts(f, 3000)) | 0;
    for (let i = 0; i < 30; i++) sum = (sum + Function('a', 'b', 'c', 's', 'let t = s; for (let i = 0; i < 4; i++) { t = a(t | 0, i); t = b(t | 0, i); t = c(t | 0, i); } return t | 0;')(...few, sum)) | 0;
    const odd = [{ valueOf: () => k }, '7', [k], null][k];
    for (const f of few) sum = (sum + feed(f, k, 2000) + feed(f, odd, 2000)) | 0;
    sum = (sum + counts(few[k % 3], 20000)) | 0;
  }
  return sum;
}

const kinds = [[1, 2, 3, 4], [1.5, -0, NaN, 1e300], ['a', 'bc', 7, null], [undefined, true, {}, [5]], [2 ** 31, -(2 ** 31), 0.1, 3]];
let calls = Array.from({ length: 300 }, (_, i) => fresh(i));
let all = 0;
for (let round = 0; round < rounds; round++) {
  // New callees now and then, of which none has code, and then the same few for long.
  if (round % 40 === 0) calls = Array.from({ length: 50 + random(300) }, (_, i) => fresh(random(1000) + i));
  const few = round % 40 > 25 ? calls.slice(0, 3) : calls;
  const values = kinds[round % 15 < 9 ? 0 : random(kinds.length)];
  for (let i = 0; i < 60; i++) all = (all * 31 + row(few, values, i)) | 0;
  const text = mixed(few, values, round);
  for (let i = 0; i < text.length; i++) all = (all * 33 + text.charCodeAt(i)) | 0;
  // Steps, for those that rest to be tried again.
  all = (all + counts(few[round % few.length], round % 10 === 9 ? 60000 : 300)) | 0;
  if (round % 50 === 7) all = (all + again(round)) | 0;
  if (round % 20 === 19) console.log(round, all, text);
}
