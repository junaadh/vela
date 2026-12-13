globalThis.trace.push("fail start");
await null;
throw new RangeError("from a module");
