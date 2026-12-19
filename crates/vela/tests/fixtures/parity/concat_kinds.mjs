// `+` of every kind of primitive with text that is short, long, one-byte or two-byte.
const out = [];
const show = (s) => s.length + ":" + (s.length > 60 ? s.slice(0, 8) + "~" + s.slice(-40) : s);
const wide = String.fromCharCode(0x786, 0x7a6), acute = String.fromCharCode(0xe9);
const texts = ["", "a", "item-", "abcdefgh", acute, "ab" + acute, wide, "ab" + wide, "x".repeat(40), wide.repeat(40)];
const cut = texts.map((s) => ("<" + s + ">").slice(1, 1 + s.length));
const values = [0, -0, 7, -7, 10, 1023, -90210, 2 ** 31, -(2 ** 31), 2 ** 53 - 1, 1 - 2 ** 53, 2 ** 53, 1e21, -1e21,
  0.1, -1.5, 1e-7, 123456.789, 5e-324, -1.7976931348623157e308, NaN, Infinity, -Infinity, true, false, null, undefined, 12n, -12n];
for (const list of [texts, cut]) {
  for (const s of list) {
    out.push(values.map((v) => show(s + v)).join(" "));
    out.push(values.map((v) => show(v + s)).join(" "));
    out.push(texts.map((t) => show(s + t)).join(" "));
  }
}
// Growing one string in place, by each kind in turn.
for (const start of ["", "x".repeat(20), wide]) {
  let s = start;
  for (let round = 0; round < 4; round++) for (const v of values) s += v;
  for (const t of texts) s += t;
  out.push(s);
}
out.join("\n");
