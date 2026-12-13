// `>` and `>=` convert their left operand first.
const out = [];
const log = [];
const o = (n, v) => ({ valueOf() { log.push(n); return v; } });
out.push(o("a", 2) > o("b", 1), log.join(""));
log.length = 0; out.push(o("a", 1) >= o("b", 1), log.join(""));
log.length = 0; out.push(o("a", 1) < o("b", 2), log.join(""));
log.length = 0; out.push(o("a", 1) <= o("b", 0), log.join(""));
log.length = 0; let i = 0; while (o("x", 3 - i) > o("y", 0)) { i++; } out.push(i, log.join(""));
log.length = 0; for (let j = o("s", 2); j >= 0; j--) { log.push(j); } out.push(log.join(""));
out.push(3 > 2, 2 >= 2, "b" > "a", "10" > "9", 10 > "9", NaN > 1, NaN >= NaN, 1n > 0, null >= 0, undefined > 0);
let k = 10, c = 0; while (k > 0) { k--; c++; } out.push(c);
out.join(" | ");
