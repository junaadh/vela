import { isMainThread, threadId, isInternalThread } from 'node:worker_threads';
let prefix = 'none';
export async function initialize(data) { prefix = data.prefix; data.port.postMessage(['initialized', isMainThread, isInternalThread, data.list]); await 0; }
export async function resolve(specifier, context, nextResolve) {
  if (specifier === 'virtual:one') return { url: 'virtual:one', format: 'module', shortCircuit: true };
  if (specifier === 'virtual:cjs') return { url: new URL('./gen.cjs', context.parentURL).href, format: 'commonjs', shortCircuit: true };
  if (specifier === 'bad:shape') return { url: 5, shortCircuit: true };
  if (specifier === 'bad:chain') return { url: 'file:///x.mjs' };
  if (specifier === 'bad:throw') throw new TypeError('from the hook');
  const r = await nextResolve(specifier, context);
  return r;
}
export async function load(url, context, nextLoad) {
  if (url === 'virtual:one') return { format: 'module', source: 'export const one = ' + JSON.stringify(prefix) + '; export { b } from "./b.mjs?x";'.replace('./b.mjs', new URL('./b.mjs', import.meta.url).href), shortCircuit: true };
  if (url.endsWith('gen.cjs')) return { format: 'commonjs', source: 'exports.gen = require("./dep.cjs").dep + "!"; exports.file = __filename.split("/").pop();', shortCircuit: true };
  const r = await nextLoad(url, context);
  if (url.endsWith('b.mjs?x')) return { ...r, source: String(r.source).replace('BEE', 'CHANGED') };
  if (url.endsWith('dep.cjs')) return { format: 'commonjs', source: 'exports.dep = "dep by hook"', shortCircuit: true };
  return r;
}
