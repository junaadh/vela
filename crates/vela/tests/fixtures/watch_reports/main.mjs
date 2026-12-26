import './static.mjs';
import { createRequire } from 'node:module';
await import('./literal.mjs');
await import(['./computed.mjs'][0]);
const require = createRequire(import.meta.url);
require('./' + 'required.cjs');
require('./' + 'required.mjs');
import('./unawaited.mjs');
