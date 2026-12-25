import { register } from 'node:module';
register('data:text/javascript,' + encodeURIComponent('export async function load(u,c,n){ if(u.endsWith("virtual")) return {format:"text",source:"V",shortCircuit:true}; const r = await n(u,c); return u.endsWith("a.txt") ? {...r, source: "["+r.format+"]"+r.source} : r }'));
const text = { with: { type: 'text' } };
const t = async (n, f) => { try { console.log(n, await f()); } catch (e) { console.log(n, e.name, e.code, e.message.replaceAll(import.meta.dirname, '')); } };
await t('1', () => import('./a.txt', text));
await t('3', () => import('./uses.mjs'));
await t('4', () => import('./a.txt?virtual'));
await t('8', () => import('./a.txt?z'));
