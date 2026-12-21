"use strict";
// Hooks on many promises, an immediate's resource, values nothing can clone, a hash whose
// handle fails, and a detached buffer. `resources.txt` is what Node 26 prints.
const { createHook, executionAsyncId } = require("node:async_hooks");
const { isAscii, isUtf8 } = require("node:buffer");
const { createHash } = require("node:crypto");
const { serialize } = require("node:v8");
const { Worker } = require("node:worker_threads");
const thrown = (f) => { try { f(); return "nothing"; } catch (error) { return error.name; } };

const order = [];
let resolved = 0;
const hook = createHook({
  init(id, type) { if (type === "Immediate") order.push("init"); },
  destroy(id) { if (id === immediateId) order.push("destroy"); },
  promiseResolve() { resolved++; },
}).enable();
let immediateId = 0;
async function each(value) { return value; }
for (let i = 0; i < 20000; i++) each(i);
console.log("resolved", resolved);

function nested(depth) { each(depth); nested(depth + 1); }
console.log("too deep", thrown(() => nested(0)));

console.log("serialize", thrown(() => serialize({ fn() {} })), thrown(() => serialize([Symbol("s")])), thrown(() => serialize({ a: [1] })));
console.log("workerData", thrown(() => new Worker("./none.js", { workerData: { fn() {} } })));

const hash = createHash("sha256");
const copy = hash.update("a").copy();
console.log("copies", hash.update("b").digest("hex").slice(0, 8), copy.update("c").digest("hex").slice(0, 8));

const buffer = new ArrayBuffer(1);
const view = new Uint8Array(buffer);
const other = new Uint16Array(new ArrayBuffer(2));
view[0] = 0xff;
other[0] = 0xffff;
console.log("attached", isAscii(buffer), isUtf8(view), isAscii(other));
structuredClone(buffer, { transfer: [buffer] });
structuredClone(other.buffer, { transfer: [other.buffer] });
console.log("detached", isAscii(buffer), isUtf8(view), isAscii(other), isUtf8(other));

setImmediate(() => {
  immediateId = executionAsyncId();
  order.push("callback");
  setImmediate(() => setImmediate(() => { hook.disable(); console.log(order.slice(0, 4).join()); }));
});
