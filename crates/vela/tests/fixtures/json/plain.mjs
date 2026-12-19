// JSON.stringify where the VM writes the whole text itself, and everything that must stop
// it from doing so. plain.txt is Node 26's output, with console.log of the last line.
const log = [];
const t = (label, f) => { try { log.push(label + " " + f()); } catch (e) { log.push(label + " ! " + e.name); } };
const S = JSON.stringify;
const D = (...a) => new Date(Date.UTC(...a));
t("dates", () => S({ a: D(2026, 0, 2, 3, 4, 5, 6), b: [D(1969, 11, 31, 23, 59, 59, 999), new Date(0)], c: { d: D(2024, 1, 29) } }));
t("root", () => S(D(2000, 1, 29)));
t("invalid", () => S([new Date(NaN), { x: new Date(8.64e15 + 1) }]));
t("limits", () => S([new Date(8.64e15), new Date(-8.64e15), new Date(253402300799999), new Date(253402300800000), new Date(-62167219200000), new Date(-62167219200001)]));
t("every-month", () => { let out = ""; for (let i = 0; i < 1500; i++) { const d = new Date(i * 2678400000 * 11.3 - 3e13 + i); const x = d.toISOString(); if (S([d]) !== '["' + x + '"]' || Date.parse(x) !== d.getTime()) return "bad " + x; if (i % 250 === 0) out += x + " "; } return out; });
t("iso-throws", () => new Date(NaN).toISOString());
t("set", () => { const d = D(2020, 0, 31); d.setUTCMonth(1); return S({ d }); });
t("own-property", () => S({ d: Object.assign(new Date(5), { extra: 1 }) }));
t("own-toJSON", () => S({ d: Object.assign(new Date(5), { toJSON(k) { return "own " + k; } }) }));
t("own-toISOString", () => S([Object.assign(new Date(5), { toISOString() { return "iso"; } })]));
t("subclass", () => { class Day extends Date { toJSON() { return "day"; } } class Plain extends Date {} return S([new Day(5), new Plain(5)]); });
t("no-proto", () => S([Object.setPrototypeOf(new Date(5), null), Object.setPrototypeOf(new Date(6), Object.prototype)]));
t("not-a-date", () => S([Object.create(Date.prototype)]));
for (const name of ["toJSON", "toISOString", "valueOf", Symbol.toPrimitive]) {
  t("patched " + String(name), () => {
    const old = Object.getOwnPropertyDescriptor(Date.prototype, name);
    Object.defineProperty(Date.prototype, name, { ...old, value: function () { return name === "valueOf" || typeof name === "symbol" ? NaN : "patched"; } });
    let during;
    try { during = S({ d: new Date(5) }); } finally { Object.defineProperty(Date.prototype, name, old); }
    return during + " " + S({ d: new Date(5) });
  });
}
t("deleted", () => { const old = Date.prototype.toJSON; delete Date.prototype.toJSON; try { return S({ d: new Date(5) }); } finally { Object.defineProperty(Date.prototype, "toJSON", { value: old, writable: true, configurable: true }); } });
t("object-hook", () => { Object.prototype.toJSON = function () { return 1; }; try { return S({ d: new Date(5), e: {} }); } finally { delete Object.prototype.toJSON; } });
t("integer-keys", () => S({ b: 1, 10: "ten", a: 2, 9: "nine", "01": "not", "-1": "neg", 4294967294: "max", 4294967295: "over", 0: { 3: 3, x: 0, 1: 1 } }));
t("integer-undefined", () => S({ 2: undefined, 1: null, z: undefined, 0: [undefined] }));
t("integer-getter", () => S({ z: 1, get 1() { return 2; } }));
t("integer-deleted", () => { const o = { 5: 5, a: 1, 3: 3 }; delete o.a; o[4] = 4; o.a = 2; return S(o); });
t("null-arguments", () => S({ a: [1, new Date(0)] }, null, null) + S({ a: 1 }, null) + S({ a: 1 }, undefined, null));
t("primitives", () => [S(null), S(undefined), S("x", null, null), S(() => 1, null)].join());
t("function-value", () => S({ f() {}, a: [() => 1], d: new Date(1) }));
t("wide", () => S({ k: String.fromCharCode(0x780, 0x7a6, 0xd83d, 0xde00), d: new Date(2), 7: String.fromCharCode(0xe9) }));
log.join("\n");
