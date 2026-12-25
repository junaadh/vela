import { register } from 'node:module';
process.setSourceMapsEnabled(true);
// The code the hook gives says where its places are in `mapped.ts`.
const map = { version: 3, sources: ['mapped.ts'], sourcesContent: [''], names: [], mappings: 'AAKI' };
register('data:text/javascript,' + encodeURIComponent('export async function load(u, c, n) { return u.endsWith("b.mjs") ? { format: "module", source: ' + JSON.stringify('throw new Error("given");\n//# sourceMappingURL=data:application/json;base64,' + btoa(JSON.stringify(map))) + ', shortCircuit: true } : n(u, c); }'));
try { await import('./b.mjs'); } catch (e) { console.log(e.stack.split('\n').slice(0, 2).join('\n').replaceAll(import.meta.dirname, '<dir>').replace('<anonymous> (<dir>/mapped.ts:6:5)', '<dir>/mapped.ts:6:5')); }
