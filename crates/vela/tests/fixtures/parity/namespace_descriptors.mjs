// Namespace and prototype own-property attributes.
const log = [];
const flags = (owner, key) => {
  const d = Object.getOwnPropertyDescriptor(owner, key);
  if (d === undefined) return "missing";
  return (d.writable ? "w" : d.get ? "g" : "-") + (d.enumerable ? "e" : "-") + (d.configurable ? "c" : "-");
};
const show = (name, owner, keys) => {
  for (const key of keys) log.push(name + "." + String(key) + " " + flags(owner, key));
};

log.push("keys Reflect " + JSON.stringify(Object.keys(Reflect)));
log.push("keys Atomics " + JSON.stringify(Object.keys(Atomics)));
log.push("keys Math " + JSON.stringify(Object.keys(Math)));
log.push("keys JSON " + JSON.stringify(Object.keys(JSON)));
show("Reflect", Reflect, ["apply", "get", "ownKeys", Symbol.toStringTag]);
show("Atomics", Atomics, ["add", "load", "wait", Symbol.toStringTag]);
show("Math", Math, ["abs", "max", "PI", Symbol.toStringTag]);
show("JSON", JSON, ["parse", "stringify", Symbol.toStringTag]);
show("ArrayBuffer.prototype", ArrayBuffer.prototype, ["transfer", "transferToFixedLength", "detached", "slice"]);
show("WeakRef.prototype", WeakRef.prototype, ["deref", "constructor", Symbol.toStringTag]);
show("FinalizationRegistry.prototype", FinalizationRegistry.prototype, ["register", "unregister", Symbol.toStringTag]);
if (typeof Intl !== "undefined") {
  log.push("keys Intl " + JSON.stringify(Object.keys(Intl)));
  show("Intl", Intl, ["NumberFormat", "DateTimeFormat", "Collator"]);
}
if (typeof WebAssembly !== "undefined") {
  show("WebAssembly", WebAssembly, ["Module", "Memory", "validate", "compile", "instantiate"]);
}

log.join("\n");
