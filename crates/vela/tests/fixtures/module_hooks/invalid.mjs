import { registerHooks } from 'module';
let count = 0;
const withHooks = async (name, hooks, id = './dep.mjs', options) => {
  const h = registerHooks(hooks);
  try { console.log(name, await import(id + (id.startsWith('./') ? '?' + ++count : ''), options)); }
  catch (e) { console.log(name, e.name, e.code, e.message.replaceAll(import.meta.dirname, '.'), e.url?.split('/').pop()); }
  h.deregister();
};
const pass = { resolve: (s, c, n) => n(s, c), load: (u, c, n) => n(u, c) };
await withHooks('no short circuit', { resolve: () => ({ url: 'file:///x' }) });
await withHooks('load no short circuit', { load: () => ({ source: '', format: 'module' }) });
await withHooks('url number', { resolve: () => ({ url: 1, shortCircuit: true }) });
await withHooks('url not a url', { resolve: () => ({ url: 'nothing', shortCircuit: true }) });
await withHooks('source', { load: () => ({ source: 1, format: 'module', shortCircuit: true }) });
await withHooks('source null', { load: () => ({ source: null, format: 'module', shortCircuit: true }) });
await withHooks('commonjs null', { load: () => ({ source: null, format: 'commonjs', shortCircuit: true }) }, './dep2.cjs');
await withHooks('unknown format', { load: () => ({ source: '', format: 'weird', shortCircuit: true }) });
await withHooks('no format', { load: () => ({ source: '', shortCircuit: true }) });
await withHooks('syntax', { load: () => ({ source: 'let a; let a', format: 'module', shortCircuit: true }) });
await withHooks('missing import', { load: () => ({ source: 'import "./nowhere.mjs"', format: 'module', shortCircuit: true }) });
await withHooks('missing export', { load: (u, c, n) => u.includes('second') ? n(u, c) : ({ source: 'import { nope } from "./dep.mjs?second"', format: 'module', shortCircuit: true }) });
await withHooks('throws', { load: () => ({ source: 'throw new Error("body")', format: 'module', shortCircuit: true }) });
await withHooks('missing', pass, './missing.mjs');
await withHooks('directory', pass, './sub');
await withHooks('missing package', pass, 'missing-package');
await withHooks('unknown builtin', pass, 'node:missing');
await withHooks('http', pass, 'http://x.invalid/a.js');
await withHooks('scheme', pass, 'odd:thing');
await withHooks('data', pass, 'data:text/javascript,export default 1');
await withHooks('data json', pass, 'data:application/json,{"a":2}', { with: { type: 'json' } });
await withHooks('data base64', pass, 'data:text/javascript;base64,ZXhwb3J0IGRlZmF1bHQgMw==');
await withHooks('data css', pass, 'data:text/css,a');
await withHooks('json', pass, './dep.json');
await withHooks('json with', pass, './dep.json', { with: { type: 'json' } });
await withHooks('js with json', pass, './dep.mjs', { with: { type: 'json' } });
await withHooks('type css', pass, './dep.mjs', { with: { type: 'css' } });
await withHooks('extension', pass, './dep.odd');
await withHooks('conditions', { resolve: (s, c, n) => n(s, { ...c, conditions: 1 }) }, 'missing-package');
await withHooks('builtin replaced', { load: (u, c, n) => u === 'node:zlib' ? { source: 'export const fake = 1', format: 'module', shortCircuit: true } : n(u, c) }, 'zlib');
