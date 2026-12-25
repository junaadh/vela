import { register } from 'node:module';
register('./second.mjs', import.meta.url);
console.log((await import('./b.mjs')).b, (await import('./plain.cjs')).c);
register('data:text/javascript,' + encodeURIComponent('export async function load(u, c, n) { const r = await n(u, c); return u.endsWith("b.mjs?x") ? { ...r, source: "export const b = 7" } : r; }'));
console.log((await import('./b.mjs')).b, (await import(new URL('./b.mjs?x', import.meta.url))).b);
process.on('exit', (c) => console.log('exit', c));
