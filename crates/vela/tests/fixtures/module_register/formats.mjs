import { register } from 'node:module';
register('data:text/javascript,' + encodeURIComponent('export async function load(u, c, n) { if (u.endsWith("?w")) return { format: "wasmy", source: "", shortCircuit: true }; if (u.endsWith("?n")) return { format: "module", source: 5, shortCircuit: true }; if (u.endsWith("?s")) return { format: "module", source: "let a = ;", shortCircuit: true }; if (u.endsWith("?j")) return { format: "json", source: "{\\"a\\":1}", shortCircuit: true }; if (u.endsWith("?t")) throw 5; if (u.endsWith("?o")) throw { odd: 1 }; return n(u, c); }'));
for (const s of ['w', 'n', 's', 'j', 't', 'o']) { try { console.log(s, { ...await import('./b.mjs?' + s) }); } catch (e) { console.log(s, e?.name, e?.code, e?.message?.replaceAll(import.meta.dirname, ''), typeof e, e?.odd); } }
try { console.log({ ...await import('data:application/json,{"b":2}', { with: { type: 'json' } }) }); } catch (e) { console.log(e.code); }
process.exitCode = 3;
