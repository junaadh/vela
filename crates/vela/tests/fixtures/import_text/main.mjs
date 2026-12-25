import a, * as ns from './a.txt' with { type: 'text' };
import bom from './bom.txt' with { type: 'text' };
import code from './c.mjs' with { type: 'text' };
import real from './c.mjs';
import json from './d.json' with { type: 'json' };
import jt from './d.json' with { type: 'text' };
export { default as again } from './a.txt' with { type: 'text' };
export * from './empty.txt' with { type: 'text' };
import empty from './empty.txt' with { type: 'text' };
import * as self from './main.mjs';
console.log([a, bom, code, real, json, jt, self.again, empty], ns, Object.keys(self), globalThis.ran);
const text = { with: { type: 'text' } };
const t = async (n, f) => { try { console.log(n, await f()); } catch (e) { console.log(n, e.name, e.code, e.message.replaceAll(import.meta.url.slice(0, -8), '<dir>').replaceAll(import.meta.dirname + '/', '<path>')); } };
console.log(ns === await import('./a.txt', text), ns === await import('./a.txt?q', text), (await import('./c.mjs')).default, (await import('./c.mjs', text)).default === code);
for (const s of ['./a.txt', './a.txt?q=1#h', './bom.txt', './e.cjs', './d.json', './none.txt', './', 'node:fs', 'node:nope', 'nopkg', 'data:text/plain,a%20b', 'data:text/plain;charset=utf-8,%C3%A9', 'data:text/plain;base64,aGk=', 'data:application/json,{}', 'data:text/css,a{}', 'data:text/css', 'data:,x', 'https://x.y/z', 'data:text/plain,a#b', 'data:text/plain,a?b']) {
  await t('text ' + s, () => import(s, text));
  await t('none ' + s, () => import(s).then((n) => typeof n));
  await t('json ' + s, () => import(s, { with: { type: 'json' } }).then((n) => typeof n));
}
await t('bytes', () => import('./a.txt', { with: { type: 'bytes' } }));
await t('other', () => import('./a.txt', { with: { type: 'text', x: 'y' } }));
await t('literal', () => import('./a.txt', { with: { type: 'text' } }));
await t('literal missing', () => import('./none.txt', { with: { type: 'text' } }));
await t('literal data', () => import('data:text/plain,zz', { with: { type: 'text' } }));
for (const s of ['fs', 'missing', 'named', 'untyped', 'data']) { await t('static ' + s, () => import(`./${s}.mjs`)); }
await t('nested', async () => (await import('data:text/javascript,import x from "data:text/plain,in" with {type:"text"}; export default x')).default);
await t('literal fs', () => import('node:fs', { with: { type: 'text' } }));
