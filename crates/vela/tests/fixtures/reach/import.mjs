import { createRequire } from 'node:module';
const path = await import('node:path');
const name = ['node:', 'os'].join('');
const os = await import(name);
const data = await import('./data.json', { with: { type: 'json' } });
const require = createRequire(import.meta.url);
console.log(path.basename(import.meta.filename), os.EOL.length, data.default.a, require('./required.cjs').b, import.meta.resolve('node:fs'));
