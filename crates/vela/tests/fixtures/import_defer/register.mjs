import { register } from 'node:module';
register('./resolves.mjs', import.meta.url);
await import('./hooked.mjs');
