// ArrayBuffer transfer, transferToFixedLength, and detached views.
const log = [];
const t = (label, f) => {
  try {
    const r = f();
    log.push(label + " " + (r === undefined ? "" : JSON.stringify(r)));
  } catch (e) {
    log.push(label + " ! " + e.name + " " + e.message);
  }
};
const bytes = (b) => Array.from(new Uint8Array(b));
const ab = (n = 4, max) => {
  const b = max === undefined ? new ArrayBuffer(n) : new ArrayBuffer(n, { maxByteLength: max });
  new Uint8Array(b).set([1, 2, 3, 4].slice(0, n));
  return b;
};
const info = (b) => [b.byteLength, b.maxByteLength, b.resizable, b.detached];
const arg = (v, tag) => ({ valueOf() { log.push(tag); return v; } });

for (const m of ["transfer", "transferToFixedLength"]) {
  t(m + " same", () => { const b = ab(); const c = b[m](); return [info(b), info(c), bytes(c)]; });
  t(m + " grow", () => { const c = ab()[m](6); return [info(c), bytes(c)]; });
  t(m + " shrink", () => bytes(ab()[m](2)));
  t(m + " undefined", () => info(ab()[m](undefined)));
  t(m + " negative", () => ab()[m](-1));
  t(m + " huge", () => ab()[m](2 ** 53));
  t(m + " detached arg", () => { const b = ab(); b.transfer(); return b[m](arg(1, "v")); });
  t(m + " detached negative", () => { const b = ab(); b.transfer(); return b[m](-1); });
  t(m + " resizable", () => { const b = ab(4, 8); const c = b[m](); return [info(b), info(c), bytes(c)]; });
  t(m + " over max", () => { const b = ab(4, 8); try { return info(b[m](9)); } finally { log.push(String(b.detached)); } });
  t(m + " views", () => {
    const b = ab(4, 8);
    const f = new Uint8Array(b, 1, 2), d = new DataView(b);
    b[m]();
    let e;
    try { d.byteLength; } catch (x) { e = x.message; }
    return [f.length, f.byteLength, f.byteOffset, f[0] ?? null, e, f.buffer === b];
  });
  t(m + " join", () => { const b = ab(); const f = new Uint8Array(b); b[m](); return f.join(); });
  t(m + " shared", () => ArrayBuffer.prototype[m].call(new SharedArrayBuffer(2), arg(1, "v")));
  t(m + " meta", () => [ArrayBuffer.prototype[m].name, ArrayBuffer.prototype[m].length]);
}
t("detached getter", () => { const b = ab(); b.transfer(); return [b.detached, b.byteLength, b.maxByteLength, b.resizable]; });
t("detached shared", () => Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "detached").get.call(new SharedArrayBuffer(1)));
t("slice detached", () => { const b = ab(); b.transfer(); return b.slice(); });

const get = (v, k) => { try { return v[k]; } catch (e) { return e.message; } };
const views = (label, b, f) => {
  const all = { fixed: new Uint16Array(b, 2, 2), tracking: new Uint16Array(b, 2), dv: new DataView(b, 2, 4), dvt: new DataView(b, 2) };
  f(b);
  for (const [n, v] of Object.entries(all)) t(label + " " + n, () => [get(v, "byteOffset"), get(v, "byteLength"), get(v, "length"), get(v, "buffer") === b]);
};
views("detached", new ArrayBuffer(8, { maxByteLength: 16 }), (b) => b.transfer());
views("shrunk to 4", new ArrayBuffer(8, { maxByteLength: 16 }), (b) => b.resize(4));
views("shrunk to 1", new ArrayBuffer(8, { maxByteLength: 16 }), (b) => b.resize(1));
views("grown", new ArrayBuffer(8, { maxByteLength: 16 }), (b) => b.resize(12));
const dead = () => { const b = new ArrayBuffer(8); const d = new DataView(b); const u = new Uint8Array(b); b.transfer(); return [d, u]; };
t("dv getInt8", () => dead()[0].getInt8(0));
t("dv setInt8", () => dead()[0].setInt8(0, 1));
for (const m of ["fill", "findLastIndex", "keys", "reduce", "subarray", "toLocaleString", "toString", "values"]) {
  t("ta " + m, () => dead()[1][m](() => 0));
}
t("ta iterator", () => { for (const x of dead()[1]) return x; });

const mem = () => new WebAssembly.Memory({ initial: 1, maximum: 4 });
const state = (m, old) => { const u = new Uint8Array(m.buffer); return [m.buffer.byteLength, m.buffer.detached, u[0], u[1], old === undefined ? null : [old.byteLength, old.detached]]; };
for (const [n, f] of [["transfer", (b) => b.transfer()], ["transfer 0", (b) => b.transfer(0)], ["transferToFixedLength", (b) => b.transferToFixedLength()], ["clone", (b) => structuredClone(b, { transfer: [b] })], ["clone unreferenced", (b) => structuredClone(1, { transfer: [b] })], ["post", (b) => new MessageChannel().port1.postMessage(b, [b])]]) {
  t("wasm " + n, () => { const m = mem(); new Uint8Array(m.buffer)[0] = 7; let e; try { f(m.buffer); } catch (x) { e = [x.name, x.message]; } new Uint8Array(m.buffer)[1] = 8; return [e, state(m)]; });
}
for (const m of ["transfer", "transferToFixedLength"]) {
  t("wasm " + m + " negative", () => mem().buffer[m](-1));
  t("wasm " + m + " arg", () => { const L = []; try { mem().buffer[m]({ valueOf() { L.push("v"); return 1; } }); } catch (e) { return [L, e.name]; } return L; });
}
t("wasm order clone fail", () => { const m = mem(), b = new ArrayBuffer(1); try { structuredClone(1, { transfer: [b, m.buffer] }); } catch (e) { return [e.message, b.detached]; } });
t("wasm clone value getter", () => { const m = mem(); let ran = false; try { structuredClone({ get a() { ran = true; return 1; } }, { transfer: [m.buffer] }); } catch (e) { return [e.message, ran]; } });
t("wasm clone uncloneable first", () => { const m = mem(); structuredClone(() => 1, { transfer: [m.buffer] }); });
t("wasm clone copy", () => { const m = mem(); const c = structuredClone(m.buffer); c.transfer(); return [c.detached, m.buffer.byteLength]; });
t("wasm grow", () => { const m = mem(); new Uint8Array(m.buffer)[0] = 7; const old = m.buffer; const prev = m.grow(1); const next = m.buffer; let e; try { next.transfer(); } catch (x) { e = x.message; } return [prev, e, state(m, old)]; });
t("wasm grow 0", () => { const m = mem(); const old = m.buffer; m.grow(0); return [old.detached, old.byteLength, m.buffer.byteLength]; });
t("wasm detached flag", () => { const m = mem(); return [m.buffer.detached, m.buffer.resizable]; });

log.join("\n");
