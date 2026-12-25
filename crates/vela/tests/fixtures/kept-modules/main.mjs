import * as pad from './pad.mjs';
import def, { count, inc, swap, Shape, hoisted as h2, default as d2 } from './live.mjs';
import * as live from './live.mjs';
import cjs, { named, other } from './lib.cjs';
import * as cjsNs from './lib.cjs';
import { a } from './cycle-a.mjs';
import { readFileSync, existsSync as ex } from 'node:fs';
import path from 'node:path';
import data from './data.json' with { type: 'json' };
import { createRequire } from 'node:module';
import { tla, order } from './tla.mjs';
import './side.mjs?one'; import './side.mjs?two';
const require = createRequire(import.meta.url);
const out = [];
out.push(count, inc(), count, live.count, Object.keys(live), typeof def, def(2), d2 === def);
out.push(swap(), swap(), live.swap());
out.push(new Shape(3).area, String(Shape).length, h2(), named, other(), cjs.named, Object.keys(cjsNs));
out.push(a(), typeof readFileSync, ex(import.meta.filename), path.basename(import.meta.url), data);
out.push(require('./lib.cjs') === cjs, require('./req.cjs').who, tla, order);
out.push([1, 2].map(def), pad.p3(2, 3), import.meta.main);
const tag = (s) => s; const same = () => tag`a${1}b`; out.push(same() === same());
for (const n of ['x', 'y']) out.push((await import(`./sub-${n}.mjs`)).default);
out.push((await import('./live.mjs')).count, (await import('./sub-x.mjs')) === (await import('./sub-' + 'x.mjs')));
try { await import('./none.mjs'); } catch (e) { out.push(e.code); }
try { await import('./throws.mjs'); } catch (e) { out.push(e.stack.replaceAll(import.meta.dirname, '')); }
try { live.fail(); } catch (e) { out.push(e.stack.replaceAll(import.meta.dirname, '')); }
try { live.count = 3; } catch (e) { out.push(e.name); }
let { q, ...rest } = { q: 1, w: 2 }; var v = q; [q, v] = [v, q + 1]; out.push(q, v, rest);
label: for (const i of [1, 2, 3]) { for await (const j of (async function* () { yield i; })()) if (j === 2) break label; else out.push(j); }
console.log(out); console.log(globalThis.sides);
