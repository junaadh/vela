// Freezing the global object keeps what loads later.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.map(String).join(' ')) };
console.log(Object.freeze(globalThis) === globalThis, Object.isFrozen(globalThis)); for (const k of ['MessageChannel', 'fetch', 'Blob', 'Headers']) { const d = Object.getOwnPropertyDescriptor(globalThis, k); console.log(k, typeof d.value, d.writable, d.configurable, d.value === globalThis[k]); } Blob = 1; console.log(typeof Blob);
}
module.exports = lines.join('\n').trimEnd();
