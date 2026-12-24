// Each case beside a ruler of microtasks: at which tick does each step land?
const run = async (name, f) => { const out = []; let n = 0; let on = true; const tick = () => { n++; if (on && n < 60) Promise.resolve().then(tick); }; Promise.resolve().then(tick); await Promise.resolve(f((x) => out.push(x + '@' + n))); on = false; console.log(name, out.join(' ')); await new Promise((r) => setTimeout(r, 2)); };
(async () => {
await run('forAwait array', async (l) => { for await (const x of [1, 2]) l(x); l('end'); });
await run('forAwait promises', async (l) => { for await (const x of [Promise.resolve(1), 2]) l(x); l('end'); });
await run('forAwait asyncgen', async (l) => { async function* g() { yield 1; yield 2; } for await (const x of g()) l(x); l('end'); });
await run('forAwait break', async (l) => { for await (const x of [1, 2]) { l(x); break; } l('end'); });
await run('yield* sync', async (l) => { async function* g() { yield* [1, 2]; } for await (const x of g()) l(x); l('end'); });
await run('yield* async', async (l) => { async function* h() { yield 1; } async function* g() { yield* h(); } for await (const x of g()) l(x); l('end'); });
await run('asyncgen return', async (l) => { async function* g() { try { yield 1; } finally { l('fin'); } } const i = g(); await i.next(); l('n'); await i.return(5); l('r'); });
await run('await thenable', async (l) => { await { then(r) { l('t'); r(); } }; l('a'); });
await run('return promise', async (l) => { const f = async () => Promise.resolve(1); await f(); l('a'); });
await run('Promise.all', async (l) => { await Promise.all([1, Promise.resolve(2)]); l('a'); await Promise.allSettled([1]); l('b'); await Promise.race([1]); l('c'); await Promise.any([1]); l('d'); });
await run('finally', async (l) => { await Promise.resolve(1).finally(() => l('f')); l('a'); });
await run('Array.fromAsync', async (l) => { await Array.fromAsync([1, 2]); l('a'); });
const S = (opts = {}, hw) => new ReadableStream({ pull(c) { opts.l?.('pull'); c.enqueue(1); }, ...(opts.type ? { type: opts.type } : {}) }, hw === undefined ? undefined : { highWaterMark: hw });
await run('read hwm0', async (l) => { const r = S({ l }, 0).getReader(); for (let i = 0; i < 3; i++) { await r.read(); l('v' + i); } });
await run('read hwm1', async (l) => { const r = S({ l }).getReader(); for (let i = 0; i < 3; i++) { await r.read(); l('v' + i); } });
await run('read bytes', async (l) => { const r = new ReadableStream({ type: 'bytes', pull(c) { l('pull'); c.enqueue(new Uint8Array(1)); } }).getReader(); for (let i = 0; i < 3; i++) { await r.read(); l('v' + i); } });
await run('tee', async (l) => { const [a, b] = S({ l }, 0).tee(); const q = async (n, s) => { const r = s.getReader(); for (let i = 0; i < 3; i++) { await r.read(); l(n + i); } }; await Promise.all([q('A', a), q('B', b)]); });
await run('stream iter', async (l) => { let i = 0; for await (const x of S({ l }, 0)) { l('v'); if (++i === 3) break; } l('end'); });
await run('transform', async (l) => { const t = new TransformStream({ transform(c, k) { l('tr'); k.enqueue(c); } }); const w = t.writable.getWriter(); w.write(1).then(() => l('w1')); w.write(2).then(() => l('w2')); w.close().then(() => l('closed')); for await (const x of t.readable) l('v' + x); l('end'); });
await run('pipeThrough', async (l) => { let n = 0; const src = new ReadableStream({ pull(c) { if (n++ === 2) c.close(); else c.enqueue(n); } }); for await (const x of src.pipeThrough(new TransformStream())) l('v' + x); l('end'); });
await run('queueMicrotask', (l) => { queueMicrotask(() => l('q')); return new Promise((r) => queueMicrotask(r)); });
// The timer is due by the time the turn ends, however fast the machine is.
const busy = () => { const start = performance.now(); while (performance.now() - start < 3); };
const loop = async (name, f) => { const o = []; f((x) => o.push(x)); await new Promise((r) => setTimeout(r, 30)); console.log(name, o.join(' ')); };
await loop('mc main', (l) => { const c = new MessageChannel(); c.port1.onmessage = (e) => { l('mc' + e.data); if (e.data === 2) c.port1.close(); }; c.port2.postMessage(1); c.port2.postMessage(2); setImmediate(() => l('imm')); setTimeout(() => l('t0'), 0); busy(); });
await loop('mc in imm', (l) => { setImmediate(() => { const c = new MessageChannel(); c.port1.onmessage = () => { l('mc'); c.port1.close(); }; c.port2.postMessage(1); setImmediate(() => l('imm')); setTimeout(() => l('t0'), 0); busy(); }); });
})();
