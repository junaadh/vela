// JSON text a byte a unit and two, and where one turns into the other. units.txt is what
// Node gives.
const log = [];
const t = (label, f) => { let r; try { r = f(); r = typeof r === "string" ? r : JSON.stringify(r); } catch (e) { r = "! " + e.name; } log.push(label + " " + Array.from(String(r), (c) => c > "~" ? "<" + c.codePointAt(0).toString(16) + ">" : c).join("")); };
const u = (hex) => "\\" + "u" + hex, cyr = "\u{442}\u{435}\u{441}\u{442}", lat = "\u{e9}\u{ff}", emoji = "\u{1f600}", ar = "\u{645}\u{631}", high = String.fromCharCode(0xd83d), low = String.fromCharCode(0xde00);
const texts = { ascii: "plain", empty: "", latin: lat, cyr, emoji, mixed: "a" + lat + cyr + emoji + "z", high, low, flipped: low + high, quote: 'say "hi"', back: "a\\b", controls: "\b\t\n\f\r\u{1}\u{1f}\u{7f}", long: "x".repeat(40), longLatin: lat.repeat(20), longWide: cyr.repeat(20), edge15: "y".repeat(15) + '"', edge16: "y".repeat(16) + "\n", edge17: "y".repeat(17) + lat, late: "z".repeat(33) + cyr, sep: "\u{2028}\u{2029}", nul: "\u{0}" };
for (const [n, s] of Object.entries(texts)) {
  t("quote " + n, () => JSON.stringify(s)); t("round " + n, () => JSON.parse(JSON.stringify(s)) === s); t("key " + n, () => JSON.stringify({ [s]: s, b: [s] }));
  t("parse key " + n, () => { const o = JSON.parse('{"a":1,' + JSON.stringify(s) + ':[' + JSON.stringify(s) + ']}'); return [Object.keys(o), o[s][0] === s]; });
  t("indented " + n, () => JSON.stringify({ [s]: [s] }, null, 1)); t("list " + n, () => JSON.stringify([1, s, "after", s, lat, 2.5]));
}
t("escapes", () => JSON.parse('["' + u("0442") + '","' + u("00e9") + '","a' + u("0041") + '","' + u("d83d") + u("de00") + '","' + u("D83D") + '","\\/\\b\\"","' + lat + u("0442") + '"]'));
t("escaped key", () => Object.keys(JSON.parse('{"' + u("0061") + '":1,"a":2,"' + u("0442") + '":3}')));
t("escaped key again", () => JSON.parse('[{"ab":1},{"' + u("0061") + 'b":2},{"ab":3}]'));
t("wide text, narrow keys", () => JSON.parse(JSON.stringify([{ id: 1, n: cyr }, { id: 2, n: "ab" }, { id: 3, n: lat }])));
t("narrow after wide", () => { const [a, b] = JSON.parse('["' + cyr + '","abcdefgh"]'); return [b + "!", b === "abcdefgh", b.length, a.length]; });
for (const bad of ['"', '"a', '"\n"', '"\\x"', '"\\', '"' + "\\" + 'u12"', '"' + "\\" + 'u12g4"', '{"a"}', '{"a":1,}', "[1,]", "[1 2]", "01", "1.", "-", "1e", "+1", "tru", "nul", "", " ", '{"a":1} x', "{a:1}", lat, cyr, '"' + lat + '" ' + cyr, "\u{a0}1", "\u{feff}1", "'a'", "[", "{", "NaN", "undefined"]) t("bad", () => JSON.parse(bad));
for (const n of [0, -0, 1, -1, 1.5, 1e21, 1e-7, 123456789012345680000, 5e-324, 1.7976931348623157e308, NaN, Infinity, 0.1 + 0.2, 9007199254740993, -123456]) { t("number", () => JSON.stringify([n, { n }])); t("read number", () => Object.is(JSON.parse(String(Number.isFinite(n) ? n : 0)), Number.isFinite(n) ? (n === 0 ? 0 : n) : 0)); }
t("numbers", () => JSON.parse(" [ -0 , 0.0, 1E3, 1e-2 ,123456789012345,1234567890123456789, -12.50e+1]\r\n\t").map((n) => Object.is(n, -0) ? "-0" : String(n)));
t("layouts", () => { const o = []; for (let i = 0; i < 40; i++) o.push(i % 3 === 0 ? { a: i, b: undefined, c: "x" + i } : i % 3 === 1 ? { c: i, a: { c: i, a: [] } } : { a: i, b: i, c: undefined }); return JSON.stringify(o); });
t("same keys, orders", () => JSON.stringify([{ a: 1, b: 2 }, { b: 2, a: 1 }, { 2: 1, b: 1, 1: 1 }, { b: 1, 10: 1, 9: 1 }, { 2: 3, b: 4, 1: 5 }, {}]));
t("wide key later", () => JSON.stringify([{ a: 1 }, { [cyr]: 1 }, { a: 2 }, { [lat]: 1, [cyr]: 2 }, { a: 3 }]));
t("wide value then keys", () => JSON.stringify({ a: cyr, b: "c", d: { a: lat, b: cyr, e: 1.5 }, f: new Date(0), g: new Date(NaN), h: true, i: null, j: [undefined, , null] }));
t("recursive layout", () => { let o = null; for (let i = 0; i < 30; i++) o = { next: o, i, ["k" + i]: i }; return JSON.stringify(o); });
t("deep", () => { let o = {}; for (let i = 0; i < 200; i++) o = { o }; return JSON.stringify(o).length; }); t("cycle", () => { const o = { a: {} }; o.a.o = o; return JSON.stringify(o); }); t("twice", () => { const o = { a: 1 }; return JSON.stringify([o, o, { o, p: o }]); });
t("toJSON", () => JSON.stringify([{ a: 1 }, { a: 1, toJSON: () => cyr }, { toJSON: 5 }])); t("getter", () => JSON.stringify([{ a: 1 }, { get a() { return lat; } }])); t("symbols", () => JSON.stringify({ [Symbol()]: 1, a: Symbol(), b: () => 1, c: 1 }));
t("hidden", () => JSON.stringify(Object.defineProperty({ a: 1 }, "b", { value: 2 }))); t("class", () => JSON.stringify(new (class { x = 1; #y = 2; z = cyr; })())); t("null proto", () => JSON.stringify({ __proto__: null, a: 1 })); t("boxed", () => JSON.stringify([Object(1), Object("s"), Object(true)]));
t("proto key", () => { const o = JSON.parse('{"__proto__":[1],"a":1}'); return [Object.keys(o), Array.isArray(Object.getPrototypeOf(o)), JSON.stringify(o)]; });
t("repeated", () => JSON.parse('[{"a":1,"b":2,"a":3},{"a":1,"b":2}]')); t("reviver", () => JSON.parse('{"a":"' + lat + '","b":["' + cyr + '",1.50]}', function (k, v, c) { return typeof v === "object" ? v : v + "|" + (c ? c.source : ""); }));
t("big", () => { const o = Array.from({ length: 3000 }, (_, i) => ({ id: i, name: "n" + i, [i % 100 === 99 ? cyr : "k"]: i % 7 ? "v" : lat })); const s = JSON.stringify(o), b = JSON.parse(s); return [s.length, JSON.stringify(b) === s, b[99][cyr], b[7].k]; });
t("converted", () => [JSON.parse(5), JSON.parse(null), JSON.parse({ toString: () => '"' + cyr + '"' }), JSON.parse(true)]);
log.join("\n");
