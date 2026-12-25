import { register, registerHooks } from 'node:module';
registerHooks({ resolve(s, c, n) { const r = n(s, c); console.log('sync resolve', s, r.url.split('/').pop(), r.format); return r; }, load(u, c, n) { const r = n(u, c); console.log('sync load', u.split('/').pop(), r.format, typeof r.source, r.source === null); return r; } });
register('./second.mjs', import.meta.url);
console.log((await import('./b.mjs')).b); console.log((await import('./plain.cjs')).default);
import { createRequire } from 'node:module';
console.log(createRequire(import.meta.url)('./req.cjs'));
