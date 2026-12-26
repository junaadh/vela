// Node 26 ends itself at `import.defer()`: this is what the proposal says.
import { t, log } from './log.mjs';
const uses = await import.defer('./uses.mjs');
log(uses[Symbol.toStringTag]);
t('uses', () => uses.x);
const awaited = await import.defer('./awaited.mjs');
log('awaited');
t('awaited', () => awaited.z);
const bad = await import.defer('./bad.mjs');
t('bad', () => bad.x);
t('bad', () => bad.x);
const name = './c.cjs';
const c = await import.defer(name);
t('cjs', () => c.a);
const d = await import.defer('./d.json', { with: { type: 'json' } });
t('json', () => d.default);
log(uses === await import.defer('./uses.mjs'), uses === await import('./uses.mjs'));
await import.defer('./none.mjs').catch((error) => log(error.code));
await import.defer('./link.mjs').catch((error) => log(error.name));
