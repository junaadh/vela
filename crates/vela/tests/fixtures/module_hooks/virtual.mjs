import { registerHooks, createRequire } from 'node:module';
import { inspect } from 'node:util';
const require = createRequire(import.meta.url);
const sources = {
  'virtual:text': ['module', "export default 'text'; export const url = import.meta.url;"],
  'virtual:buffer': ['module', Buffer.from("export { default } from 'virtual:text'; export * as all from './real.mjs';")],
  'virtual:array': ['module', new TextEncoder().encode("import x from 'virtual:cjs'; export default x; export const later = () => import('virtual:late');")],
  'virtual:arraybuffer': ['commonjs', new TextEncoder().encode("exports.a = 'arraybuffer';").buffer],
  'virtual:cjs': ['commonjs', "exports.named = 1; exports.file = typeof __filename; exports.os = typeof require('os').cpus;"],
  'virtual:json': ['json', '{"json": true}'],
  'virtual:late': ['module', "export const late = await Promise.resolve('late');"],
  'virtual:ts': ['module-typescript', "enumerate(); function enumerate(): void {} export const ts: number = 5;"],
  'virtual:cts': ['commonjs-typescript', "const n: number = 6; exports.cts = n;"],
};
const hooks = registerHooks({
  resolve(specifier, context, next) {
    if (specifier.startsWith('virtual:')) return { url: specifier, format: sources[specifier][0], shortCircuit: true };
    if (specifier === './real.mjs') return next(new URL('./dep.mjs', import.meta.url).href, context);
    return next(specifier, context);
  },
  load(url, context, next) {
    if (url.startsWith('virtual:')) return { format: context.format, source: sources[url][1], shortCircuit: true };
    return next(url, context);
  },
});
const show = async (name, options) => {
  try { console.log(name, await import(name, options)); } catch (e) { console.log(name, e.name, e.code, e.message); }
};
await show('virtual:text');
await show('virtual:buffer');
const array = await import('virtual:array');
console.log(array.default, await array.later());
await show('virtual:arraybuffer');
await show('virtual:json', { with: { type: 'json' } });
await show('virtual:ts');
await show('virtual:cts');
for (const name of ['virtual:text', 'virtual:cjs', 'virtual:arraybuffer', 'virtual:json', 'virtual:ts', 'virtual:cts']) {
  try { console.log('require', name, inspect(require(name)).replaceAll(process.cwd(), '.')); } catch (e) { console.log('require', name, e.name, e.code, e.message); }
}
console.log((await import('virtual:text')) === (await import('virtual:text')));
hooks.deregister();
await show('virtual:never');
try { require('virtual:never'); } catch (e) { console.log(e.name, e.code); }
