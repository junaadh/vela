// structuredClone brands, primordials, snapshots, identity and transfer.
const log = [];
const t = (label, f) => {
  try {
    const r = f();
    log.push(label + " " + (r === undefined ? "" : String(r)));
  } catch (e) {
    log.push(label + " ! " + e.name + " " + e.message);
  }
};

t("inherit-date", () => JSON.stringify(structuredClone(Object.create(new Date(0)))));
t("fn", () => structuredClone(function f() {}));
t("proxy", () => structuredClone(new Proxy({}, {})));
t("proxy-arr", () => structuredClone(new Proxy([], {})));
t("sym", () => structuredClone(Symbol("s")));
t("private", () => JSON.stringify(structuredClone(new (class P { #x = 1; y = 2 })())));
t("patched", () => {
  const f = Map.prototype.forEach;
  const g = Date.prototype.getTime;
  Map.prototype.forEach = Date.prototype.getTime = () => { log.push("called"); };
  try {
    const c = structuredClone([new Map([[1, 2]]), new Date(0)]);
    return c[0].get(1) + " " + c[1].toISOString();
  } finally {
    Map.prototype.forEach = f;
    Date.prototype.getTime = g;
  }
});
t("getter-del", () => {
  const o = { get a() { delete this.b; this.c = 1; return 1; }, b: 2, d: 3 };
  return JSON.stringify(structuredClone(o));
});
t("map-snap", () => {
  const m = new Map();
  m.set({ get k() { m.set("new", 1); m.delete("two"); return 1; } }, "v");
  m.set("two", 2);
  const c = structuredClone(m);
  return c.size + " " + c.has("two") + " " + c.has("new");
});
t("identity", () => {
  const o = {};
  const c = structuredClone([o, o]);
  return c[0] === c[1];
});
t("holes", () => {
  const a = [1, , 3];
  a.x = "y";
  const c = structuredClone(a);
  return (0 in c) + " " + (1 in c) + " " + c[2] + " " + c.x;
});
t("sab", () => {
  const s = new SharedArrayBuffer(2);
  const c = structuredClone(s);
  new Uint8Array(c)[0] = 7;
  return (c === s) + " " + new Uint8Array(s)[0];
});
t("transfer-order", () => {
  const seen = [];
  structuredClone({ get a() { seen.push("value"); } }, { get transfer() { seen.push("transfer"); return []; } });
  return seen.join(",");
});
t("transfer-fail", () => {
  const b = new ArrayBuffer(4);
  try { structuredClone(() => 1, { transfer: [b] }); } catch (e) { return b.detached + " " + e.message; }
});
t("err-name", () => {
  const e = new Error("m");
  e.name = "RangeError";
  return structuredClone(e).constructor.name;
});
t("url", () => structuredClone(new URL("http://a")));
t("boxbig", () => {
  const r = structuredClone(Object(5n));
  return typeof r + " " + r.valueOf();
});
t("proxy-fn", () => structuredClone(new Proxy(() => 1, {})));
t("wrappers", () => [new Boolean(false), new Number(2), new String("ab")].map((w) => typeof structuredClone(w) + String(structuredClone(w))));
t("views", () => {
  const b = new ArrayBuffer(8);
  const [u, d, c] = structuredClone([new Uint8Array(b, 2, 4), new DataView(b, 1), b]);
  return [u.buffer === c, d.buffer === c, u.byteOffset, u.length, d.byteOffset, d.byteLength].join();
});
t("resizable", () => {
  const b = new ArrayBuffer(4, { maxByteLength: 8 });
  const [cb, track, fixed, view] = structuredClone([b, new Uint8Array(b), new Uint8Array(b, 0, 2), new DataView(b)]);
  cb.resize(8);
  return [cb.resizable, cb.maxByteLength, track.length, fixed.length, view.byteLength].join();
});
t("transfer", () => {
  const b = new ArrayBuffer(4);
  const c = structuredClone({ b, u: new Uint8Array(b) }, { transfer: new Set([b]) });
  return [b.byteLength, b.detached, c.b.byteLength, c.u.buffer === c.b].join();
});
t("transfer-dup", () => {
  const b = new ArrayBuffer(4);
  return structuredClone(1, { transfer: [b, b] });
});
t("dom", () => {
  const c = structuredClone(new DOMException("dm", "AbortError"));
  return [c.name, c.message, c.code, c instanceof DOMException].join();
});
t("cause", () => {
  const e = new TypeError("m");
  e.cause = e;
  const c = structuredClone(e);
  return [c instanceof TypeError, c.cause === c, Object.keys(c).join()].join();
});

log.join("\n");
