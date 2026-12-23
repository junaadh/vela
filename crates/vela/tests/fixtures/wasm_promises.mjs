// WebAssembly.compile and instantiate: what they resolve with and reject with.
const out = [];
const bytes = (...s) => new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0, ...s]);
// (func (export "f") (param i32) (result i32) local.get 0)
const id = bytes(1, 6, 1, 96, 1, 127, 1, 127, 3, 2, 1, 0, 7, 5, 1, 1, 102, 0, 0, 10, 6, 1, 4, 0, 32, 0, 11);
// (import "m" "f" (func))
const need = bytes(1, 4, 1, 96, 0, 0, 2, 7, 1, 1, 109, 1, 102, 0, 0);
const later = async (n, f) => { try { out.push(n + ' ' + String(await f())); } catch (e) { out.push([n, 'rejects', e?.name, e?.message].join(' ')); } };
await later('instantiate bytes', async () => Object.keys(await WebAssembly.instantiate(id)).join());
await later('instantiate module', async () => (await WebAssembly.instantiate(new WebAssembly.Module(id))) instanceof WebAssembly.Instance);
await later('instantiate no imports', () => WebAssembly.instantiate(need));
await later('instantiate no module', () => WebAssembly.instantiate(need, { m: {} }));
await later('instantiate bad import', () => WebAssembly.instantiate(new WebAssembly.Module(need), 5));
await later('instantiate none', () => WebAssembly.instantiate());
await later('compile', async () => (await WebAssembly.compile(id)) instanceof WebAssembly.Module);
await later('compile magic', () => WebAssembly.compile(new Uint8Array(8)));
await later('compile none', () => WebAssembly.compile());
// Bytes changed after the call do not matter.
await later('compile copies', async () => { const copy = id.slice(); const made = WebAssembly.compile(copy); copy.fill(0); return (await made) instanceof WebAssembly.Module; });
// When each settles, against plain promise jobs.
await later('order', async () => { const log = []; const a = WebAssembly.compile(id).then(() => log.push('compile')); Promise.resolve().then(() => log.push('job')); await a; return log.join(); });
console.log(out.join('\n'));
