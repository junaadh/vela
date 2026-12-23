// Last but one: the built-ins the target Node does not have yet go, so a program run as
// Node 18 sees what Node 18 has (`typeof [].toSorted` is "undefined" there, and feature
// checks take their fallbacks), `globalThis` included. `__vela_node_version` is the target, as
// major * 10000 + minor * 100 + patch, written in when the prelude compiles. Globals
// (`Float16Array`) are left out by the compiler instead: see `gated_globals` in
// vela-front/src/target.rs. Versions are MDN's browser-compat-data's.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

function withdraw(since: number, owner: object, names: PropertyKey[]): void {
  if (__vela_node_version >= since) {
    return;
  }
  for (const name of names) {
    delete (owner as Record<PropertyKey, unknown>)[name];
  }
}

withdraw(200000, Array.prototype, ["toReversed", "toSorted", "toSpliced", "with"]);
withdraw(200000, TypedArray.prototype, ["toReversed", "toSorted", "with"]);
withdraw(200000, ArrayBuffer.prototype, ["maxByteLength", "resizable", "resize"]);
withdraw(210000, ArrayBuffer.prototype, ["detached", "transfer", "transferToFixedLength"]);
withdraw(210000, JSON, ["rawJSON", "isRawJSON"]);
withdraw(210000, Object, ["groupBy"]);
withdraw(210000, Map, ["groupBy"]);
withdraw(220000, Promise, ["withResolvers"]);
withdraw(220000, Set.prototype, [
  "union",
  "intersection",
  "difference",
  "symmetricDifference",
  "isSubsetOf",
  "isSupersetOf",
  "isDisjointFrom",
]);
withdraw(230000, Promise, ["try"]);
withdraw(240000, DataView.prototype, ["getFloat16", "setFloat16"]);
withdraw(240000, Error, ["isError"]);
withdraw(240000, Math, ["f16round"]);
withdraw(260000, Map.prototype, ["getOrInsert", "getOrInsertComputed"]);
withdraw(260000, WeakMap.prototype, ["getOrInsert", "getOrInsertComputed"]);
withdraw(240000, globalObject, ["Float16Array", "SuppressedError", "DisposableStack", "AsyncDisposableStack"]);
withdraw(220000, IteratorBase.prototype, [
  "constructor",
  "reduce",
  "toArray",
  "forEach",
  "some",
  "every",
  "find",
  "map",
  "filter",
  "take",
  "drop",
  "flatMap",
  Symbol.toStringTag,
]);
withdraw(220000, globalObject, ["Iterator"]);
withdraw(240000, IteratorBase.prototype, [Symbol.dispose]);
withdraw(260000, Iterator, ["concat"]);
