// WebAssembly buffers stay with their memory; errors through v8 and structuredClone.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.map(String).join(' ')) };
const out = [];
const show = (n, f) => { try { out.push(n + ' ' + f()); } catch (e) { out.push([n, e.name, e.code, e.message].join(' ')); } };
const m = new WebAssembly.Memory({ initial: 1, maximum: 3 }); const old = m.buffer; show('t', () => old.transfer()); show('sc', () => structuredClone(old, { transfer: [old] })); show('clone', () => structuredClone(old).byteLength); m.grow(1); show('old len', () => [old.byteLength, old.detached, m.buffer.byteLength, old === m.buffer].join()); show('old t', () => old.transfer()); show('old sc', () => structuredClone(old, { transfer: [old] })); show('old clone', () => structuredClone(old)); show('new', () => m.buffer.transferToFixedLength(5)); m.grow(0); show('len', () => m.buffer.byteLength);
const v8 = require('v8'); const rt = (e) => { const c = v8.deserialize(v8.serialize(e)); return [c.name, c.message, Object.getOwnPropertyNames(c).sort().join('+'), Object.hasOwn(c, 'message'), typeof c.stack, c instanceof Error, Object.getPrototypeOf(c).name].join(); };
show('e0', () => rt(new Error())); show('e1', () => rt(new Error('m'))); show('e2', () => rt(new Error(''))); show('e3', () => rt(new TypeError('m', { cause: 1 }))); const e4 = new Error('x'); delete e4.message; show('e4', () => rt(e4)); const e5 = new RangeError('x'); delete e5.stack; show('e5', () => rt(e5)); const e6 = new Error('q'); e6.name = 'TypeError'; e6.extra = 1; show('e6', () => rt(e6)); class My extends Error {} show('e7', () => rt(new My('z'))); const e8 = Object.create(new Error('p')); show('e8', () => { const c = v8.deserialize(v8.serialize(e8)); return Object.prototype.toString.call(c) + Object.keys(c); }); show('sc0', () => { const c = structuredClone(new Error()); return Object.getOwnPropertyNames(c).join() + c.message; }); show('sc1', () => { const c = structuredClone(e4); return Object.getOwnPropertyNames(c).join() + c.message; });
module.exports = out.join('\n');
}
module.exports = lines.join('\n').trimEnd();
