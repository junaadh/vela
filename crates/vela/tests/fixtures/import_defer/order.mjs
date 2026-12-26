// What awaits runs first, the rest once it is asked for, dependencies first; a failure stays.
import { t, log } from './log.mjs';
import defer * as uses from './uses.mjs';
import defer * as awaited from './awaited.mjs';
import defer * as bad from './bad.mjs';
import defer * as c from './c.cjs';
import defer * as d from './d.json' with { type: 'json' };
import defer * as star from './star.mjs';
import defer * as self from './self.mjs';
import defer * as fs from 'node:fs';
import defer * as cycle from './cycle.mjs';
import { uses as passed } from './passes.mjs';
log('main');
t('uses', () => uses.x);
t('passed', () => passed === uses);
t('awaited', () => awaited.z);
const errors = [];
for (let i = 0; i < 2; i++) { try { bad.x; } catch (error) { errors.push(error); } }
await import('./bad.mjs').catch((error) => errors.push(error));
log(errors.length, errors[0].message, errors[0] === errors[1], errors[0] === errors[2]);
t('cjs', () => c.a);
log(c, d);
t('star', () => star.n);
log(star);
t('self', () => self.v);
t('fs', () => [typeof fs.readFileSync, fs[Symbol.toStringTag]]);
t('cycle', () => cycle.v);
