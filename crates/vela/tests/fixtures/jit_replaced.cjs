// Code that is made again, or given up, while frames are in it: what they run stays theirs.
const say = (name, value) => console.log(name, String(value));
const box = { n: 1, valueOf() { return this.n; } };

// A loop that runs long enough to get code of the second compiler while it runs, and is called by
// it again later, with values that break what that took for granted, on a late round.
function long(a, step, late, value) { let s = 0; for (let i = 0; i < a.length; i++) { const v = i === late ? value : a[i]; s += v * step; } return s; }
const small = new Int32Array(30000).map((_, i) => i % 11);
for (let i = 0; i < 40; i++) long(small, 3, -1, 0);
say('long', long(small, 3, -1, 0));
for (const value of [0.5, -0, NaN, 2 ** 31, '7', box, 9n, undefined]) {
  let out;
  try { out = long(small, 3, 29000, value); } catch (e) { out = e.constructor.name; }
  say('long late', out);
  say('long after', long(small, 3, -1, 0));
}

// The same in frames several deep: every one of them is in the code that is given up.
function deep(a, d, value) { let s = 0; for (let i = 0; i < a.length; i++) s += a[i]; if (d > 0) s += deep(a, d - 1, value); else s += value * 2; for (let i = 0; i < a.length; i++) s += a[i] & 1; return s; }
const mid = new Uint16Array(4000).map((_, i) => i * 13);
for (let i = 0; i < 60; i++) deep(mid, 6, 1);
for (const value of [1, 0.25, '3', box, 2 ** 40, 1]) say('deep', deep(mid, 6, value));

// Called from a loop that is in its own code, which the inner one leaves from.
function inner(a, x) { let s = x; for (let i = 0; i < a.length; i++) s += a[i]; return s; }
function outer(a, n, late, value) { let t = 0; for (let k = 0; k < n; k++) { const r = inner(a, k === late ? value : k); t = typeof r === 'string' ? t + r.length : t + r; } return t; }
const few = new Uint8Array(2000).map((_, i) => i);
for (let i = 0; i < 30; i++) outer(few, 100, -1, 0);
for (const value of [0, 0.5, 'x', box, 3]) say('outer', outer(few, 100, 90, value));

// A function that does what its code refuses is made again without it, while loops it calls run,
// and while it is under its own call.
const proxy = new Proxy([7], {});
function refuses(d, what, rounds) {
  let t = 0;
  for (let k = 0; k < rounds; k++) {
    if (k % 100 === 0) t += inner(few, k);
    if (k === 50 && d > 0) t += refuses(d - 1, what, rounds);
    t += what[0];
  }
  return String(t).length + ':' + String(t).slice(-12);
}
for (let i = 0; i < 20; i++) refuses(0, [1], 600);
for (const what of [[1], proxy, 'ab', [0.5], proxy, new Uint8Array([2]), { get 0() { return 3; } }, proxy]) say('refuses', refuses(3, what, 600));
// Several such, so that each is met while others run.
const many = [];
for (let n = 0; n < 12; n++) many.push(new Function('inner', 'few', 'return function (d, what, self) { let t = 0; for (let k = 0; k < 300; k++) { if (k === 20 && d > 0) t += self[d - 1](d - 1, what, self); t += what[0] + ' + n + '; if (k % 40 === 0) t += inner(few, k); } return t; }')(inner, few));
for (let i = 0; i < 8; i++) for (const what of [[1], proxy, { get 0() { return 3; } }]) say('many', many[11](11, what, many));
