// CloseEvent, ErrorEvent, MessageEvent and MessagePort's prototype, as Node 26 has them.
const log = [];
const flags = (d) => d === undefined ? "missing" : ("value" in d ? (d.writable ? "w" : "-") : (d.get ? "g" : "") + (d.set ? "s" : "") + ":") + (d.enumerable ? "e" : "-") + (d.configurable ? "c" : "-");
const show = (v) => {
  try { return JSON.stringify(v); } catch { return String(v); }
};
const t = (n, f) => {
  try { log.push(n + " " + show(f())); }
  catch (e) { log.push(n + " ! " + e.constructor.name + " " + e.name + " " + String(e.code) + " " + e.message); }
};
const lone = String.fromCharCode(0xd800);
for (const name of ["CloseEvent", "ErrorEvent", "MessageEvent"]) {
  const C = globalThis[name];
  t(name + " global", () => flags(Object.getOwnPropertyDescriptor(globalThis, name)));
  t(name + " shape", () => [C.name, C.length, Object.getPrototypeOf(C) === Event, Object.getPrototypeOf(C.prototype) === Event.prototype]);
  for (const k of Reflect.ownKeys(C)) t(name + "." + String(k), () => flags(Object.getOwnPropertyDescriptor(C, k)));
  for (const k of Reflect.ownKeys(C.prototype)) {
    const d = Object.getOwnPropertyDescriptor(C.prototype, k);
    t(name + ".prototype." + String(k), () => [flags(d), d.get?.name, typeof d.value === "function" ? [d.value.name, d.value.length] : typeof d.value]);
    if (d.get) t(name + "." + String(k) + " wrong this", () => d.get.call(new Event("x")));
  }
  // V8 words this one with undici's bundled class names: only the class of error.
  t(name + " no new", () => { try { C("a"); } catch (e) { return e.constructor.name; } });
  t(name + " no args", () => new C());
  t(name + " symbol type", () => new C(Symbol()));
  t(name + " number type", () => new C(1).type);
  for (const [label, init] of [["undefined", undefined], ["null", null], ["number", 1], ["string", "s"], ["array", []], ["function", () => {}]]) {
    t(name + " init " + label, () => new C("a", init).bubbles);
  }
  t(name + " flags", () => { const e = new C("a", { bubbles: 1, cancelable: "x", composed: {} }); return [e.bubbles, e.cancelable, e.composed, e.isTrusted]; });
  t(name + " own keys", () => Object.keys(new C("a")));
  t(name + " tag", () => String(new C("a")));
  t(name + " clone", () => structuredClone(new C("a")));
  t(name + " dispatch", () => { const target = new EventTarget(); let got; target.addEventListener("a", (e) => { got = [e.constructor.name, e.target === target]; }); target.dispatchEvent(new C("a")); return got; });
  t(name + " subclass", () => { class S extends C {} const s = new S("a"); return [s instanceof C, s.type]; });
}
t("close defaults", () => { const e = new CloseEvent("close"); return [e.wasClean, e.code, e.reason]; });
for (const code of [1000, -1, 65536, 65537.9, NaN, Infinity, "1001", "x", null, undefined]) t("close code " + String(code), () => new CloseEvent("c", { code }).code);
t("close reason", () => new CloseEvent("c", { reason: lone + "a", wasClean: "no" }).reason.charCodeAt(0));
t("close reason null", () => [new CloseEvent("c", { reason: null }).reason, new CloseEvent("c", { wasClean: 0 }).wasClean]);
t("close reason symbol", () => new CloseEvent("c", { reason: Symbol() }));
t("close code symbol", () => new CloseEvent("c", { code: Symbol() }));
t("close code bigint", () => new CloseEvent("c", { code: 1n }).code);
t("error defaults", () => { const e = new ErrorEvent("error"); return [e.message, e.filename, e.lineno, e.colno, e.error]; });
t("error values", () => { const e = new ErrorEvent("e", { message: 1, filename: lone, lineno: -1, colno: 2 ** 32 + 5.5, error: null }); return [e.message, e.filename.charCodeAt(0), e.lineno, e.colno, e.error]; });
t("error nulls", () => { const e = new ErrorEvent("e", { message: null, filename: null, lineno: null, error: undefined }); return [e.message, e.filename, e.lineno, e.error]; });
t("error message symbol", () => new ErrorEvent("e", { message: Symbol() }));
t("error order", () => { const seen = []; const init = new Proxy({}, { get(_, k) { seen.push(String(k)); } }); new ErrorEvent("e", init); return seen; });
t("close order", () => { const seen = []; new CloseEvent("e", new Proxy({}, { get(_, k) { seen.push(String(k)); } })); return seen; });
t("message order", () => { const seen = []; new MessageEvent("e", new Proxy({}, { get(_, k) { seen.push(String(k)); } })); return seen; });
t("message defaults", () => { const e = new MessageEvent("message"); return [e.data, e.origin, e.lastEventId, e.source, e.ports, Object.isFrozen(e.ports), e.ports === e.ports]; });
t("message values", () => { const e = new MessageEvent("m", { data: 0, origin: 1, lastEventId: null }); return [e.data, e.origin, e.lastEventId]; });
t("message origin lone", () => new MessageEvent("m", { origin: lone }).origin.charCodeAt(0));
t("message origin symbol", () => new MessageEvent("m", { origin: Symbol() }));
t("message lastEventId symbol", () => new MessageEvent("m", { lastEventId: Symbol() }));
const { port1, port2 } = new MessageChannel();
for (const [label, ports] of [["number", 1], ["null", null], ["string", "s"], ["object", {}], ["bad element", [1]], ["second bad", [port1, {}]], ["set", new Set([port1])], ["good", [port1, port2]]]) {
  t("ports " + label, () => new MessageEvent("m", { ports }).ports.length);
}
t("ports bad iterator", () => { try { new MessageEvent("m", { ports: { [Symbol.iterator]: 1 } }); } catch (e) { return e.constructor.name; } });
for (const ports of ["s", Symbol("d"), 2n, true]) t("ports " + typeof ports, () => new MessageEvent("m", { ports }));
for (const source of ["s", 3n]) t("source " + typeof source, () => new MessageEvent("m", { source }));
t("close reason object", () => new CloseEvent("c", { reason: { toString: () => "r" } }).reason);
t("ports copied", () => { const a = [port1]; const e = new MessageEvent("m", { ports: a }); return [e.ports !== a, Object.isFrozen(a), Object.isFrozen(e.ports)]; });
for (const [label, source] of [["port", port1], ["null", null], ["number", 1], ["object", {}]]) t("source " + label, () => new MessageEvent("m", { source }).source === source);
t("init none", () => new MessageEvent("m").initMessageEvent());
t("init wrong this", () => MessageEvent.prototype.initMessageEvent.call(new Event("x"), "a"));
t("init returns", () => { const a = new MessageEvent("m", { data: 1 }); const b = a.initMessageEvent("z", true, true, 5, "o", "l", port1, [port2]); return [a === b, a.type, a.data, b && [b.type, b.bubbles, b.cancelable, b.data, b.origin, b.lastEventId, b.source === port1, b.ports.length]]; });
t("init defaults", () => { const b = new MessageEvent("m", { data: 1 }).initMessageEvent("z"); return b && [b.data, b.origin, b.ports.length, b.source]; });
t("MessagePort.prototype", () => Reflect.ownKeys(MessagePort.prototype).map(String).filter((k) => k.startsWith("_")));
t("port clone event data", () => structuredClone(new MessageEvent("m", { data: 1 })));
port1.close();
log.join("\n");
