import { bench } from 'node:bench';
import { json, spec } from 'node:bench/reporters';
import { builtinModules, isBuiltin } from 'node:module';
bench('module ' + typeof json + typeof spec, { samples: 2, warmup: 0 }, async (b) => { await 1; b.record({ operations: 5, duration_ns: 10n }); });
console.log(builtinModules.filter((m) => m.includes('bench')), isBuiltin('bench'), isBuiltin('node:bench'));
