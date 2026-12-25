import { registerHooks } from 'node:module';
const log = (...a) => console.log(...a.map((x) => typeof x === 'string' ? x.replaceAll(import.meta.url.slice(0, -9), '<dir>').replaceAll(import.meta.dirname + '/', '<path>') : x));
registerHooks({
  resolve(s, c, n) { const r = n(s, c); log('resolve', s, { ...c.importAttributes }, r.format, r.importAttributes && { ...r.importAttributes }); return r; },
  load(u, c, n) { log('load', u, c.format, { ...c.importAttributes });
    if (u.endsWith('virtual')) return { format: 'text', source: 'V', shortCircuit: true };
    if (u.endsWith('b.txt')) return { format: 'module', source: 'export default 42', shortCircuit: true };
    const r = n(u, c); log(' loaded', r.format, r.source && r.source.constructor.name); if (u.endsWith('a.txt')) return { ...r, source: String(r.source).toUpperCase() }; return r; },
});
const text = { with: { type: 'text' } };
const t = async (n, f) => { try { log(n, await f()); } catch (e) { log(n, e.name, e.code, e.message); } };
await t('1', () => import('./a.txt', text));
await t('2', () => import('./a.txt', text));
await t('3', () => import('./uses.mjs'));
await t('4', () => import('./a.txt?virtual'));
await t('5', () => import('./a.txt?virtual', text));
await t('6', () => import('./a.txt?b.txt', text));
await t('7', () => import('data:text/plain,x', text));
await t('8', () => import('./a.txt?z'));
await t('9', () => import('./bom.txt', text));
await t('10', () => import('./c.mjs', text));
await t('11', () => import('./c.mjs'));
await t('12', () => import('./a.txt', { with: { type: 'json' } }));
await t('13', () => import('node:fs', text));
