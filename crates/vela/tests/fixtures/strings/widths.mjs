// Strings of one-byte and two-byte units, made as constants and at run time, in every pair.
import { createHash } from "node:crypto";
const ch = String.fromCharCode;
const thaana = ch(0x786, 0x7a6), acute = ch(0xe9), top = ch(0xff), past = ch(0x100);
const lone = ch(0xd83d), pair = ch(0xd83d, 0xde00);
const base = ["", "a", "abc", "ABC", " 12.5 ", "0x1f", acute, top, past, thaana, "a" + acute, "ab" + thaana, lone, pair,
  "x".repeat(40), ("ab" + acute).repeat(60), ("ab " + thaana).repeat(50), "y".repeat(200) + thaana, "line1,line2,,line3"];
// The same text built one unit at a time, and cut out of a two-byte string.
const built = base.map((s) => { let out = ""; for (let i = 0; i < s.length; i++) out += ch(s.charCodeAt(i)); return out; });
const cut = base.map((s) => (thaana + s + thaana).slice(2, 2 + s.length));
const all = [base, built, cut];
const show = (s) => Array.from({ length: s.length }, (_, i) => s.charCodeAt(i).toString(16)).join(".");
const lines = [];
const log = (...items) => lines.push(items.map((x) => (typeof x === "string" ? show(x) : JSON.stringify(x) ?? "undefined")).join(" "));
for (let i = 0; i < base.length; i++) {
  for (const from of all) {
    const s = from[i];
    log(i, s, s.length, s === base[i], s[0], s.at(-1), s.charCodeAt(1), s.codePointAt(0));
    log(s.toUpperCase(), s.toLowerCase(), s.trim(), s.slice(1), s.slice(-3), s.substring(2, 30), s.split("").length);
    log(Number(s), parseInt(s, 16), parseFloat(s), s == 12.5, JSON.stringify(s), JSON.parse(JSON.stringify(s)) === s);
    log([...s].length, s.split(","), s.split(acute).length, s.replaceAll("a", thaana), s.replace(/[a-z]/g, (c) => c + top));
    log(encodeURIComponent(s.toWellFormed()), s.normalize("NFD"), s.padEnd(45, past), s.isWellFormed());
    for (const encoding of ["utf8", "latin1", "ascii", "utf16le", "base64", "hex"]) {
      const bytes = Buffer.from(s, encoding);
      log(bytes.toString("hex"), bytes.toString(encoding), Buffer.byteLength(s, encoding));
    }
    const matches = [];
    for (const pattern of [/b/g, /\w+/g, /[^a]/g, /./gu, /A/gi]) for (const m of s.matchAll(pattern)) matches.push(m.index, m[0].length);
    log(matches);
  }
}
const map = new Map(), object = {};
built.forEach((s, i) => { map.set(s, i); object[s] = i; });
for (const from of all) log(from.map((s) => [map.get(s), object[s], s in object]));
for (const a of all) for (const b of all) for (let i = 0; i < base.length; i++) for (let j = 0; j < base.length; j++) {
  const x = a[i], y = b[j], sum = x + y;
  // Twice from one prefix: the second must not write over the first.
  const other = x + "!" + y;
  log(sum, other, sum.length, x === y, x < y, x <= y, x > y, x == y, sum.indexOf(y), sum.includes(x), sum.lastIndexOf(y), sum.startsWith(x), sum.endsWith(y), [x, y].join(thaana));
}
log([...built, ...cut].sort());
for (const at of [0, 100, 700, 1500, 2500]) console.log(at, lines[at]?.slice(0, 300));
console.log(lines.length, createHash("sha256").update(lines.join("\n")).digest("hex"));
if (process.argv[2]) (await import("node:fs")).writeFileSync(process.argv[2], lines.join("\n"));
