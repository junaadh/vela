// Node 26 attributes of lazy globals and their members.
const log = [];
const flags = (d) => d === undefined ? "missing" : ("value" in d ? (d.writable ? "w" : "-") : (d.get ? "g" : "") + (d.set ? "s" : "") + ":") + (d.enumerable ? "e" : "-") + (d.configurable ? "c" : "-");
const desc = (o, k) => Object.getOwnPropertyDescriptor(o, k);
const show = (name, owner, keys) => {
  for (const key of keys) log.push(name + "." + String(key) + " " + flags(desc(owner, key)));
};

const lazy = ["DOMException", "QuotaExceededError", "AbortController", "AbortSignal", "Event", "EventTarget", "CustomEvent", "TextEncoder", "TextDecoder", "Blob", "File", "ReadableStream", "ReadableStreamDefaultReader", "ReadableStreamBYOBReader", "ReadableStreamDefaultController", "ReadableByteStreamController", "ReadableStreamBYOBRequest", "WritableStream", "WritableStreamDefaultWriter", "WritableStreamDefaultController", "TransformStream", "TransformStreamDefaultController", "ByteLengthQueuingStrategy", "CountQueuingStrategy", "TextEncoderStream", "TextDecoderStream", "CompressionStream", "DecompressionStream", "structuredClone", "MessageChannel", "MessagePort", "MessageEvent", "BroadcastChannel", "Crypto", "CryptoKey", "SubtleCrypto", "Navigator", "WebAssembly", "fetch", "Headers", "Request", "Response", "FormData", "Performance", "PerformanceEntry", "PerformanceMark", "PerformanceMeasure", "PerformanceObserver", "PerformanceObserverEntryList", "PerformanceResourceTiming", "atob", "btoa", "URL", "URLSearchParams", "console", "Intl", "queueMicrotask"];
for (const k of lazy) {
  const d = desc(globalThis, k);
  log.push("global " + k + " " + JSON.stringify([flags(d), typeof d?.value, d?.value === globalThis[k]]));
}
for (const k of ["process", "Buffer", "performance", "crypto", "navigator"]) {
  const d = desc(globalThis, k);
  log.push("accessor " + k + " " + JSON.stringify([flags(d), d?.get?.name, d?.set?.name]));
}

show("AbortController.prototype", AbortController.prototype, ["abort", "signal", "constructor"]);
show("AbortSignal", AbortSignal, ["abort", "any", "timeout"]);
show("AbortSignal.prototype", AbortSignal.prototype, ["aborted", "onabort", "reason", "throwIfAborted"]);
show("Event.prototype", Event.prototype, ["bubbles", "composedPath", "isTrusted", "preventDefault"]);
show("EventTarget.prototype", EventTarget.prototype, ["addEventListener", "dispatchEvent", "removeEventListener"]);
show("Blob.prototype", Blob.prototype, ["arrayBuffer", "size", "slice", "type"]);
show("ByteLengthQueuingStrategy.prototype", ByteLengthQueuingStrategy.prototype, ["highWaterMark", "size"]);
show("CountQueuingStrategy.prototype", CountQueuingStrategy.prototype, ["highWaterMark", "size"]);
show("ReadableStream", ReadableStream, ["from"]);
show("ReadableStream.prototype", ReadableStream.prototype, ["cancel", "getReader", "locked", "pipeThrough", "values"]);
show("WritableStream.prototype", WritableStream.prototype, ["abort", "close", "getWriter", "locked"]);
show("TransformStream.prototype", TransformStream.prototype, ["readable", "writable"]);
show("BroadcastChannel.prototype", BroadcastChannel.prototype, ["close", "name", "onmessage", "onmessageerror", "postMessage", "ref", "unref"]);
show("MessagePort.prototype", MessagePort.prototype, ["close", "hasRef", "onmessage", "postMessage", "start"]);
show("Headers.prototype", Headers.prototype, ["append", "get", "set", Symbol.iterator, Symbol.toStringTag]);
show("Request.prototype", Request.prototype, ["arrayBuffer", "body", "clone", "headers", "method", "url"]);
show("Response", Response, ["error", "json", "redirect"]);
show("Response.prototype", Response.prototype, ["ok", "status", "text", "type"]);
show("FormData.prototype", FormData.prototype, ["append", "getAll", Symbol.iterator]);
show("Crypto.prototype", Crypto.prototype, ["subtle"]);
show("SubtleCrypto.prototype", SubtleCrypto.prototype, ["digest", "importKey", "sign"]);
show("Navigator.prototype", Navigator.prototype, ["hardwareConcurrency", "language", "userAgent"]);
show("WebAssembly", WebAssembly, ["compile", "instantiate", "validate", "Module"]);
show("Performance.prototype", Performance.prototype, ["mark", "now", "toJSON"]);
show("PerformanceObserver", PerformanceObserver, ["supportedEntryTypes"]);
show("URL", URL, ["canParse", "parse"]);
show("URL.prototype", URL.prototype, ["href", "origin", "toJSON"]);

{
  globalThis.Blob = 1;
  log.push("assign first " + JSON.stringify([flags(desc(globalThis, "Blob")), Blob]));
}
{
  Object.defineProperty(globalThis, "File", { enumerable: true });
  log.push("define enumerable " + JSON.stringify([flags(desc(globalThis, "File")), typeof File]));
}
{
  Object.defineProperty(globalThis, "Event", { value: 2 });
  log.push("define value " + JSON.stringify([flags(desc(globalThis, "Event")), Event]));
}
{
  Object.defineProperty(globalThis, "CustomEvent", { writable: false });
  Reflect.set(globalThis, "CustomEvent", 3);
  log.push("define readonly " + JSON.stringify([flags(desc(globalThis, "CustomEvent")), typeof CustomEvent]));
}
{
  log.push("define same " + JSON.stringify([Reflect.defineProperty(globalThis, "TextEncoder", { configurable: true }), flags(desc(globalThis, "TextEncoder"))]));
}
{
  log.push("delete " + JSON.stringify([delete globalThis.DOMException, typeof DOMException, "DOMException" in globalThis]));
}
{
  const o = Object.create(globalThis);
  o.QuotaExceededError = 4;
  log.push("inherit assign " + JSON.stringify([o.QuotaExceededError, flags(desc(o, "QuotaExceededError")), typeof globalThis.QuotaExceededError]));
}
{
  const r = {};
  log.push("reflect set receiver " + JSON.stringify([Reflect.set(globalThis, "AbortController", 5, r), flags(desc(r, "AbortController")), typeof AbortController]));
}
{
  const d = Object.getOwnPropertyDescriptors(globalThis);
  log.push("descriptors " + JSON.stringify([flags(d.AbortSignal), typeof d.AbortSignal.value, flags(d.fetch), typeof d.fetch.value]));
}
{
  log.push("lookup " + JSON.stringify([typeof globalThis.__lookupGetter__("AbortSignal"), typeof globalThis.__lookupSetter__("AbortSignal")]));
}
{
  log.push("entries " + JSON.stringify(Object.keys(globalThis).filter((k) => ["fetch", "structuredClone", "Blob", "atob", "performance", "crypto", "navigator"].includes(k)).sort()));
}
{
  log.push("frozen reflect " + JSON.stringify([Reflect.getOwnPropertyDescriptor(globalThis, "EventTarget").writable, Object.prototype.propertyIsEnumerable.call(globalThis, "EventTarget")]));
}

log.join("\n");
