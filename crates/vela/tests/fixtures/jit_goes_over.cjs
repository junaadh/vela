// Functions that run a loop long enough to go over into the second compiler's code in the middle.
const say = (name, value) => console.log(name, String(value));
const N = 3000000;

// What a slot holds changes before and after the loop went over.
function kinds(n, at, value) { let s = 0, k = 1, last = 0; for (let i = 0; i < n; i++) { if (i === at) k = value; s += k; last = typeof s; } return [s, last, String(k)]; }
for (const [at, value] of [[-1, 0], [10, 1.5], [2500000, 1.5], [2500000, -0], [2500000, 'x'], [2900000, undefined], [10, 2147483647], [2500000, 2147483647], [2500000, 9n]]) {
  let out;
  try { out = kinds(N, at, value); } catch (e) { out = e.constructor.name + ': ' + e.message; }
  say('kinds', out.length > 3 ? String(out).slice(-80) : String(out).slice(-80));
}

// Locals made before the loop, loops in loops, and labels.
function nested(w, h) { const p = new Uint8Array(w); for (let i = 0; i < w; i++) p[i] = i * 7; let s = 0, skipped = 0;
  outer: for (let y = 0; y < h; y++) { for (let x = 0; x < w; x++) { if (x === 900 && y % 7 === 0) { skipped++; continue outer; } if (y === h - 3 && x === 5) break outer; s = (s + p[x] * (y & 3)) | 0; } } return [s, skipped]; }
say('nested', nested(1000, 4000));
say('nested', nested(3000, 1500));

// A float that a loop sums, a boolean it flips, a number past int32, and counters near the end of it.
function mixed(n, from) { let f = 0.5, b = false, big = 2 ** 31 - 10, c = from, count = 0; for (let i = 0; i < n; i++) { f += 0.25; b = !b; big += b ? 1 : 0; c++; if (c > 2147483640) count++; } return [f, b, big, c, count]; }
say('mixed', mixed(N, 0));
say('mixed', mixed(N, 2147483647 - 2000000));

// Captured variables, read and written in the loop, and closures made in it.
function captured(n) { let s = 0, step = 1; const add = v => { s += v; }; const bump = () => step++; const made = [];
  for (let i = 0; i < n; i++) { s = (s + step) | 0; if (i % 500000 === 0) { add(i); bump(); } if (i % 900000 === 0) made.push(() => i + s); } return [s, step, made.map(f => f()).join()]; }
say('captured', captured(N));

// What is thrown after it went over is thrown from where it was.
function throws(n, at) { let s = 0; for (let i = 0; i < n; i++) { if (i === at) null.x; s += i & 3; } return s; }
for (const at of [-1, 2000000, 2999999]) {
  try { say('throws', throws(N, at)); } catch (e) { say('throws', e.constructor.name + ' ' + /jit_goes_over\.cjs:(\d+):(\d+)/.exec(e.stack).slice(1).join(':')); }
}
function lost(n, at) { let o = { v: 1 }, s = 0; for (let i = 0; i < n; i++) { if (i === at) o = at % 2 ? undefined : { w: 0, v: 2 }; s += o.v; } return s; }
for (const at of [-1, 2000000, 2000001]) {
  try { say('lost', lost(N, at)); } catch (e) { say('lost', e.constructor.name); }
}

// The array a loop reads is another, shorter, or no typed array by the time it goes round.
function swap(at, next) { let a = new Int32Array(1000).fill(2), s = 0, missing = 0; for (let i = 0; i < N; i++) { if (i === at) a = next; const v = a[i % 1000]; if (v === undefined) missing++; else s += v; } return [s, missing]; }
for (const next of [new Int32Array(1000).fill(3), new Float64Array(10).fill(0.5), new Uint8Array(0), [1, 2, 3], 'abc']) say('swap', swap(2500000, next));
function detaches(at) { const a = new Uint8Array(1000).fill(1); let s = 0, missing = 0; for (let i = 0; i < N; i++) { if (i === at) a.buffer.transfer(); const v = a[i % 1000]; if (v === undefined) missing++; else s += v; } return [s, missing, a.length]; }
say('detaches', detaches(-1));
say('detaches', detaches(2500000));

// `this`, and what is read after the loop.
class C { n = 3; run(k) { let s = 0; for (let i = 0; i < k; i++) s += i & 7; return [s, this.n, k]; } }
say('method', new C().run(N));
function args() { let s = 0; for (let i = 0; i < arguments[0]; i++) s = (s + i) | 0; return [s, arguments.length, arguments[1]]; }
say('args', args(N, 'kept'));

// A generator and an async function keep their own code.
function* gen(n) { let s = 0; for (let i = 0; i < n; i++) { s = (s + i) | 0; if (i % 1000000 === 999999) yield s; } return s; }
say('gen', [...gen(N)]);
(async () => { let s = 0; for (let i = 0; i < N; i++) { s = (s + i) | 0; if (i % 1000000 === 999999) await null; } return s; })().then(s => say('async', s));

// Calls in the loop, which leave it where a callee has no code.
function square(x) { return x * x; }
function calls(n) { let s = 0; for (let i = 0; i < n; i++) { s = (s + square(i & 1023)) | 0; if (i === n - 5) s += [1, 2].map(x => x + 1).length; } return s; }
say('calls', calls(N));
