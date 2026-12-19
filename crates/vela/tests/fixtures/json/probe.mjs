// JSON.parse, JSON.stringify and JSON.rawJSON against Node 26: probe.txt is `node`
// running this file with `console.log` of the last line. Errors show only their class.
const log = [];
function t(label, f) {
  try { const v = f(); log.push(label + " " + (typeof v === "string" ? v : String(v))); } catch (e) { log.push(label + " ! " + e.name); }
}
const S = JSON.stringify;
t("prims", () => [S(1), S(-0), S(NaN), S(Infinity), S("a\"b\\c\n\t\u0001\u2028"), S(true), S(null), S(undefined), S(() => 1), S(Symbol("x"))].join(" "));
t("lone", () => S("\ud800 \udc00 \ud83d\ude00"));
t("object", () => S({ b: 1, a: [1, "x", null, undefined, () => 0], c: undefined, d: { e: {} }, 2: "two", 1: "one" }));
t("indent", () => S({ a: [1, { b: 2 }], c: [], d: {} }, null, 2));
t("indent-str", () => S([1, [2]], null, "--"));
t("indent-big", () => S({ a: 1 }, null, 20));
t("indent-long", () => S({ a: 1 }, null, "0123456789abc"));
t("replacer-fn", () => S({ a: 1, b: "x", c: { d: 2 } }, function (k, v) { return typeof v === "number" ? v * 10 : v; }));
t("replacer-this", () => { const seen = []; S({ a: { b: 1 } }, function (k, v) { seen.push(k + "@" + (this === undefined ? "u" : Object.keys(this).join("/"))); return v; }); return seen.join(" "); });
t("replacer-arr", () => S({ a: 1, b: 2, c: { a: 3, z: 4 }, 1: "n" }, ["a", "c", 1, "a"]));
t("toJSON", () => S({ x: { toJSON(k) { return "key=" + k; } }, d: new Date(0) }));
t("toJSON-arr", () => S([{ toJSON(k) { return k; } }]));
t("cycle", () => { const o = { a: {} }; o.a.b = o; return S(o); });
t("bigint", () => S({ n: 1n }));
t("bigint-toJSON", () => { BigInt.prototype.toJSON = function () { return this.toString(); }; const r = S({ n: 12n }); delete BigInt.prototype.toJSON; return r; });
t("nested-undef", () => S([undefined, function () {}, Symbol()]));
t("top-undef", () => typeof S(undefined));
t("sparse", () => S((() => { const a = [1, 2, 3]; delete a[1]; return a; })()));
t("getters", () => S({ get a() { return 5; }, set b(v) {} }));
t("nonenum", () => S(Object.defineProperty({ a: 1 }, "b", { value: 2 })));
t("symkey", () => S({ [Symbol("s")]: 1, a: 2 }));
t("parse-basic", () => { const v = JSON.parse(' { "a" : [1, 2.5e3, -0, "x\\u0041\\n", true, false, null], "b": {} } '); return [S(v), Object.is(v.a[2], -0)].join(" "); });
t("parse-order", () => Object.keys(JSON.parse('{"b":1,"2":2,"a":3,"1":4,"b":5}')).join() + " " + JSON.parse('{"b":1,"b":5}').b);
t("parse-proto", () => { const v = JSON.parse('{"__proto__": {"x": 1}}'); return [Object.keys(v).join(), Object.getPrototypeOf(v) === Object.prototype, v.x].join(); });
t("parse-err1", () => JSON.parse("{a:1}"));
t("parse-err2", () => JSON.parse("[1,]"));
t("parse-err3", () => JSON.parse(""));
t("parse-err4", () => JSON.parse("01"));
t("parse-err5", () => JSON.parse('"\t"'));
t("parse-err6", () => JSON.parse("1 2"));
t("parse-err7", () => JSON.parse("'x'"));
t("parse-err8", () => JSON.parse("NaN"));
t("parse-err9", () => JSON.parse('"\\x"'));
t("parse-num", () => [JSON.parse("1e400"), JSON.parse("-1e-400"), JSON.parse("0.1"), JSON.parse("123456789012345678901234567890")].join());
t("parse-coerce", () => [JSON.parse(1), JSON.parse(null), JSON.parse(true), JSON.parse({ toString() { return "[7]"; } })[0]].join());
t("parse-lone", () => JSON.parse('"\\ud800"').charCodeAt(0));
t("reviver", () => S(JSON.parse('{"a":1,"b":[2,3],"c":{"d":4}}', function (k, v) { return typeof v === "number" ? (v === 3 ? undefined : v + 100) : v; })));
t("reviver-order", () => { const seen = []; JSON.parse('{"a":{"b":1},"c":[2]}', function (k, v) { seen.push(k === "" ? "root" : k); return v; }); return seen.join(); });
t("reviver-ctx", () => { const seen = []; JSON.parse('{"a":1.0,"b":[2,"x"],"c":null}', function (k, v, ctx) { seen.push(k + ":" + S(ctx)); return v; }); return seen.join(" "); });
t("reviver-modified", () => { const seen = []; JSON.parse('{"a":1,"b":2}', function (k, v, ctx) { if (k === "a") this.b = 3; seen.push(k + ":" + S(ctx)); return v; }); return seen.join(" "); });
t("reviver-delete", () => S(JSON.parse('[1,2,3]', (k, v) => (v === 2 ? undefined : v))));
t("raw", () => [S({ big: JSON.rawJSON("12345678901234567890") }), JSON.isRawJSON(JSON.rawJSON("1")), JSON.isRawJSON({ rawJSON: "1" }), Object.isFrozen(JSON.rawJSON('"x"')), Object.getPrototypeOf(JSON.rawJSON("1")) === null, JSON.rawJSON("null").rawJSON].join(" "));
t("raw-bad1", () => JSON.rawJSON("{}"));
t("raw-bad2", () => JSON.rawJSON(" 1"));
t("raw-bad3", () => JSON.rawJSON(""));
t("meta", () => [Object.prototype.toString.call(JSON), typeof JSON, Object.keys(JSON).length, JSON.parse.length, JSON.stringify.length, JSON.parse.name, Object.getOwnPropertyNames(JSON).join()].join(" "));
t("roundtrip", () => { const v = { s: "é\u{1F600}", n: [1.5, -2, 1e21, 5e-7], o: { "": "" } }; return S(JSON.parse(S(v))) === S(v); });
t("date", () => S(new Date(Date.UTC(2026, 0, 2))) + " " + S({ d: new Date(NaN) }));
t("map", () => S(new Map([[1, 2]])) + S(new Set([1])));
t("typed", () => S(new Uint8Array([1, 2])));
t("shared-data", () => {
  const v = { a: undefined, b: [undefined, NaN, -0, true, "\ud800", "😀"] };
  return S([v, v]);
});
t("late-getter", () => {
  let calls = 0;
  const value = S([{ a: 1 }, { get toJSON() { calls++; return k => k; } }]);
  return value + " " + calls;
});
t("array-hook", () => {
  Array.prototype.toJSON = function (key) { return key; };
  try { return S({ items: [1] }); } finally { delete Array.prototype.toJSON; }
});
t("inherited-index", () => {
  Array.prototype[3] = 42;
  try { return S([1,2,3,,5]); } finally { delete Array.prototype[3]; }
});
t("string-runs", () => S(JSON.parse('{"ab\\u0063d\\t":"\\nabc\\\\def\\t","plain":"xyz"}')));
t("parse-integers", () => {
  const v = JSON.parse('[-0,999999999999999,-999999999999999,9007199254740993,1e2,-3.25]');
  return 1 / v[0] + " " + S(v);
});
log.join("\n");
