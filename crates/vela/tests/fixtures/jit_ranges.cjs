// What code knows of how large the whole numbers in a loop can be, and where that stops holding:
// no check is left out that a number can fail.
const show = v => Object.is(v, -0) ? '-0' : typeof v === 'object' && v ? '[' + Array.prototype.map.call(v, show).join() + ']' : String(v);
const say = (name, value) => console.log(name, show(value));
function run(name, f, usual, ...odd) {
  const often = n => { for (let i = 0; i < n; i++) f(...usual); };
  const once = args => { try { say(name, f(...args)); } catch (e) { say(name, e.constructor.name + ': ' + e.message); } };
  often(3000); once(usual);
  for (const args of odd) { once(args); often(100); once(args); }
  often(3000); once(usual);
  for (const args of odd) once(args);
}
const ints = new Int32Array(4000).map((_, i) => i % 9 - 4), bytes = new Uint8Array(4000).map((_, i) => i * 7), floats = new Float64Array(4000).map((_, i) => i % 7 + 0.5);

// Counters up to the largest int32, by one and by more, with a limit that is reached or passed.
function up(from, to, by) { let last = 0, n = 0; for (let i = from; i < to; i += by) { last = i + 1; if (++n > 3000) break; } return [last, n]; }
run('up', up, [0, 3000, 1], [2147483000, 2147483647, 1], [2147483640, 2147483647, 3], [2147483640, 2147483650, 1], [0, 3.5, 1], [0, NaN, 1], [2147483640, 1e300, 1], [2147483640, 2 ** 53, 7], [-2147483648, -2147480000, 1]);
function upTo(from, to) { let last = 0, n = 0; for (let i = from; i <= to; i++) { last = i + 1; if (++n > 3000) break; } return [last, n]; }
run('upTo', upTo, [0, 2999], [2147483600, 2147483647], [0, 3.5], [-5, -1]);
function down(from, to) { let last = 0, n = 0; for (let i = from; i > to; i--) { last = i - 1; if (++n > 3000) break; } return [last, n]; }
run('down', down, [3000, 0], [-2147483000, -2147483648], [-2147483645, -1e300], [5, -5]);

// Zeros with a sign: a factor that is 0 where the other is below it.
function zeros(from, to, by) { let minus = 0, sum = 0; for (let i = from; i < to; i++) { const t = i * by; if (Object.is(t, -0)) minus++; sum += t; } return [sum, minus]; }
run('zeros', zeros, [0, 3000, 3], [-3, 3, 1], [0, 3, -1], [-3, 3, 0], [0, 3000, 0], [-3000, 0, 0], [-1, 2, -5]);
function inside(p, w, base) { let s = 0; for (let i = 0; i < p.length; i++) { const t = (p[i] - base) * w; s += 1 / t > 0 ? 1 : -1; } return s; }
run('inside', inside, [bytes, 3, 0], [bytes, -3, 0], [bytes, 0, 100], [ints, 0, 0]);

// Arithmetic of elements, whose range is known by their kind, and of what masks and shifts leave.
function grey(p, o, w, h) { for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) { const i = (y * w + x) * 4; o[y * w + x] = (p[i] * 77 + p[i + 1] * 150 + p[i + 2] * 29) >> 8; } let s = 0; for (let i = 0; i < o.length; i++) s = (s * 31 + o[i]) | 0; return s; }
const out = new Uint8Array(1000);
run('grey', grey, [bytes, out, 40, 25], [bytes, out, 40.5, 25], [bytes, out, -40, -25], [bytes, out, 40, NaN], [bytes, out, 1, 1000], [floats, out, 40, 25], [ints, out, 40, 25]);
function masked(p, by, mask, shift) { let s = 0, m = 0; for (let i = 0; i < p.length; i++) { const a = p[i] & mask, b = p[i] >> shift, c = p[i] >>> shift; s += a * by + b * by; m += c * by; } return [s, m]; }
run('masked', masked, [bytes, 3, 15, 2], [ints, 100000, -1, 0], [ints, 100000, -1, 28], [ints, 3, 2147483647, 31], [ints, -3, 7, 1], [bytes, 2147483647, 255, 0]);
function products(a, b) { let s = 0; for (let i = 0; i < a.length; i++) { const t = a[i] * b[i]; s += t + a[i] - b[i]; } return s; }
const words = new Uint16Array(4000).fill(65535), shorts = new Int16Array(4000).fill(-32768);
run('products', products, [bytes, bytes], [words, words], [shorts, shorts], [shorts, words], [words, ints]);

// An index made of a product: past what an int32 holds, and below 0 at first.
function grid(p, w, h, first) { let s = 0, missing = 0; let n = 0; for (let y = first; y < h && n < 10000; y++) for (let x = first; x < w && n < 10000; x++) { n++; const v = p[y * w + x]; if (v === undefined) missing++; else s += v; } return [s, missing]; }
run('grid', grid, [bytes, 50, 40, 0], [bytes, 50, 40, -1], [bytes, 70000, 70000 - 69999, 0], [bytes, 2000000, 2, 1999000], [bytes, 2 ** 53 + 2, 2 ** 53, 2 ** 53 - 2], [bytes, 3.5, 4, 0]);

// A width that is a field, which the loop changes.
function field(o, p, at, next) { let s = 0; for (let i = 0; i < 2000; i++) { if (i === at) o.w = next; const t = i * o.w; s += t + 1; } return [s, o.w]; }
run('field', (at, next) => field({ w: 3 }, bytes, at, next), [-1, 0], [1000, 2147483647], [1000, -1], [0, -0], [1000, 0.5], [1000, '7']);

// Two arrays over one buffer, where a write to one changes what the other reads.
function both(a, b, n) { let s = 0; for (let i = 0; i < n; i++) { a[i] = i; s += b[i] * b[i]; } return s; }
const shared = new ArrayBuffer(16000);
run('both', both, [new Uint8Array(shared), new Int32Array(shared), 2000], [new Int16Array(shared), new Int8Array(shared), 3000]);

// break and continue to labels keep what is known on each way.
function labels(n, stop, skip) { let s = 0; outer: for (let y = 0; y < n; y++) { for (let x = 0; x < n; x++) { if (x === skip) continue outer; if (y === stop) break outer; s += x * y + 1; } } return s; }
run('labels', labels, [60, -1, -1], [60, 30, -1], [60, -1, 30], [60.5, 59, 59], [-60, 0, 0]);
