// JSON.parse of records whose keys repeat, and of those that stop repeating.
// records.txt is Node's output, with console.log of the last line.
const log = [];
const t = (label, f) => { try { log.push(label + " " + f()); } catch (e) { log.push(label + " ! " + e.name); } };
const P = JSON.parse, S = JSON.stringify;
const B = String.fromCharCode(92);
const keys = (o) => Reflect.ownKeys(o).map(String).join();
t("alike", () => S(P('[{"rA":1,"rB":[{"rC":1},{"rC":2}],"rD":"x"},{"rA":2,"rB":[],"rD":"y"}]')));
t("diverging", () => P('[{"dA":1,"dB":2,"dC":3},{"dA":1,"dC":3,"dB":2},{"dA":1},{"dB":1,"dA":2},{"dA":1,"dB":2,"dC":4}]').map(keys).join(" "));
t("prefixes", () => P('[{"pA":1,"pLong":2},{"pA":1,"pLon":3},{"pA":1,"pLonger":4},{"pA":1,"":5}]').map(S).join(" "));
t("repeated", () => S(P('[{"qA":1,"qB":2},{"qA":1,"qA":3,"qB":4},{"qA":1,"qB":5,"qA":6}]')));
t("proto", () => P('[{"oA":1,"__proto__":{"x":1}},{"oA":2,"__proto__":null}]').map((o) => keys(o) + (Object.getPrototypeOf(o) === Object.prototype)).join(" "));
t("escaped", () => S(P('[{"eA":1,"eB":2},{"' + B + 'u0065A":3,"e' + B + 'u0042":4},{"eA":5,"e' + B + '"B":6},{"eA":7,"e' + B + '"B":8}]')));
t("integers", () => P('[{"iA":1,"2":1,"1":2},{"iA":1,"2":3,"1":4}]').map(S).join(" "));
t("symbol", () => { const o = { sA: 1 }; o[Symbol("sB")] = 2; const p = P('{"sA":1,"sB":3}'); return keys(p) + p.sB + Object.getOwnPropertySymbols(p).length; });
t("attributes", () => { const o = { tA: 1 }; Object.defineProperty(o, "tB", { value: 2 }); return S(Object.getOwnPropertyDescriptor(P('{"tA":1,"tB":3}'), "tB")); });
t("setter", () => { let hit = 0; Object.defineProperty(Object.prototype, "uB", { set() { hit++; }, configurable: true }); try { return S(P('[{"uA":1,"uB":2},{"uA":1,"uB":3}]')) + hit; } finally { delete Object.prototype.uB; } });
t("wide", () => { const r = (n) => "{" + Array.from({ length: 40 }, (_, i) => '"w' + i + '":' + (i + n)).join() + "}"; const a = P("[" + r(0) + "," + r(1) + "," + r(2).replace('"w30"', '"w3"') + "]"); return a.map((o) => Object.keys(o).length + ":" + o.w39 + ":" + o.w3 + ":" + o.w30).join(" "); });
t("later", () => { const [a, b] = P('[{"lA":1,"lB":2},{"lA":3,"lB":4}]'); a.lC = 5; delete b.lA; b.lA = 6; return S([a, b, P('{"lA":1,"lB":2,"lC":3}')]); });
t("reviver", () => S(P('[{"vA":1,"vB":2},{"vA":3,"vB":4}]', (k, v) => k === "vB" ? v * 10 : v)));
t("errors", () => P('[{"xA":1,"xB":2},{"xA":1,"xB" 2}]'));
log.join("\n");
