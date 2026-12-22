// Sorted arrays, and the pairs a comparison function gets, at each length.
const log = [];
const say = (...x) => log.push(x.join(" "));
const show = (a) => a.map((v) => Object.is(v, -0) ? "-0" : typeof v === "string" ? JSON.stringify(v) : String(v)).join();
let seed = 1;
const rnd = (n) => { seed = (seed * 48271) % 2147483647; return seed % n; };
const hash = (a) => { let h = 0; const t = show(a); for (let i = 0; i < t.length; i++) h = (h * 31 + t.charCodeAt(i)) | 0; return h; };

const asc = (a, b) => a - b;
const desc = (a, b) => b - a;
function ascF(a, b) { return a - b; }
const k = 0;
const captured = (a, b) => a - b + k;
const special = [3, -0, 0, NaN, 1, Infinity, -Infinity, -0, NaN, 0, -1, 1.5, Infinity, 2];
for (const [n, c] of [["asc", asc], ["desc", desc], ["ascF", ascF], ["captured", captured]]) say(n, show([...special].sort(c)));
for (const len of [0, 1, 2, 3, 10, 63, 64, 65, 200, 1000, 20000]) {
  const nums = Array.from({ length: len }, () => { const r = rnd(50); return r === 0 ? NaN : r === 1 ? -0 : r === 2 ? 0 : r === 3 ? Infinity : rnd(1000) - 500; });
  say("len", len, hash([...nums].sort(asc)), hash([...nums].sort(desc)), hash(nums.toSorted(ascF)));
  const runs = Array.from({ length: len }, (_, i) => (i % 500 < 250 ? i % 500 : 500 - (i % 500)));
  say("runs", len, hash(runs.sort(asc)));
}

// Not all numbers: the calls must happen.
say(show([3, "2", 1].sort(asc)), show([3, null, 1, true].sort(asc)), show([3n, 1n, 2n].sort((a, b) => Number(a - b))));
let calls = 0;
const boxed = [3, 1, 2].map((v) => ({ valueOf() { calls++; return v; } }));
boxed.sort(asc);
say("valueOf", calls > 0, boxed.map(Number).join());
try { [2n, 1n].sort(asc); } catch (e) { say(e.constructor.name); }
try { [1, Symbol.iterator].sort(asc); } catch (e) { say(e.constructor.name); }

// Holes and undefined.
const holes = [5, , undefined, 1, , 3, undefined];
holes.sort(asc);
say(holes.length, show(holes), 4 in holes, 5 in holes, 6 in holes);
const s2 = ["b", , undefined, "a"]; s2.sort(); say(show(s2), s2.length, 3 in s2);

// Comparators with more to them are called as before.
const pairs = [];
say(show([5, 2, 4, 1, 3].sort((a, b) => { pairs.push(a + ":" + b); return a - b; })), pairs.join(" "));
say(show([3, 1, 2].sort((a, b) => b - b)), show([3, 1, 2].sort((a, b) => a - a)));
say(show([3, 1, 2].sort((a) => a - 2)), show([3, 1, 2].sort((b, a) => a - b)), show([3, 1, 2].sort((a, b, c) => a - b)));
say(show([3, 1, 2].sort((a, b = 0) => a - b)), show([3, 1, 2].sort((...r) => r[0] - r[1])));
say(show([3, 1, 2].sort(async (a, b) => a - b)), show([3, 1, 2].sort(function* (a, b) { return a - b; })));
say(show([3, 1, 2].sort(asc.bind(null))), show([3, 1, 2].sort(new Proxy(asc, {}))));
const arr = [4, 3, 2, 1];
arr.sort((a, b) => { arr.push(0); arr[0] = 9; return a - b; });
say("mutated", arr.length > 4, show(arr.slice(0, 4)));
const t = [3, 1, 2];
try { t.sort(() => { throw new Error("cmp"); }); } catch (e) { say(e.message, show(t)); }
say(show([3, 1, 2].sort((a, b) => { [9, 8].sort(asc); return a - b; })));

// Strings: prefixes, NULs, equal prefixes, one and two bytes, surrogates, long.
const u = String.fromCharCode;
const long = "x".repeat(40);
const words = ["", u(0), "a", "a" + u(0), "a" + u(0) + "b", "ab", "abcdefg", "abcdefgh", "abcdefghi", "abcdefgha", "abcd", "abce", "B", u(0xe9), u(0xff), u(0x100), u(0xffff), u(0xd800), u(0xd83d, 0xde00), u(0xe000), long + "b", long + "a", long, "key10", "key9", "key100", "zz", "a"];
const narrow = words.filter((w) => [...w].every((c) => c.charCodeAt(0) < 256));
say(show([...words].sort()), show([...words].reverse().sort()), show(narrow.sort()));
const many = Array.from({ length: 20000 }, () => words[rnd(words.length)] + (rnd(3) ? "" : String(rnd(100))));
say(hash([...many].sort()), hash(many.map((w) => w.slice(1)).sort()));
say(show([10, 9, 1, -1, true, null, "2", 3n].sort()));
const calls2 = (a, how) => { const p = []; const f = (x, y) => { p.push(x + ":" + y); return x - y; }; how(a, f); return p.join(" "); };
for (let n = 2; n < 14; n++) for (const [name, how] of [["sort", (a, f) => a.sort(f)], ["toSorted", (a, f) => a.toSorted(f)], ["typed", (a, f) => Int32Array.from(a).sort(f)]]) say(name, n, calls2(Array.from({ length: n }, () => rnd(100)), how));
for (let n = 14; n < 300; n += 7) say("calls", n, hash([calls2(Array.from({ length: n }, () => rnd(1000)), (a, f) => a.sort(f))]));
say("undefined", calls2([5, undefined, 3, 9, undefined, 1, 7, undefined, 2], (a, f) => a.sort(f))); say("holes", calls2([5, , 3, 9, , 1, 7, , 2], (a, f) => a.sort(f)));
for (const make of [(a) => a, (a) => Float64Array.from(a)]) { let read = 0; const bad = { get length() { read++; return 1; } }; try { make([1]).toSorted.call(bad, 5); } catch (e) { say(e.name, read); } }
const sort = Array.prototype.sort; Array.prototype.sort = () => say("patched"); say(show([2, 1].toSorted()), show([2, 1].toSorted(desc))); Array.prototype.sort = sort;
say(show([...Float64Array.of(3, NaN, -0, 0, 1).sort(asc)]), show([...Float64Array.of(3, 1, 2, 5, 4).sort(() => NaN)]), show([...BigInt64Array.of(3n, 1n, 2n).sort((a, b) => (a < b ? -1 : 1))]));
console.log(log.join("\n"));
