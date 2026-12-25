// `require` in a CommonJS module whose source a hook gave is a lesser one, and only its own
// requests are asked of the hooks: not those of a `require` made for the same file.
import { register } from 'node:module';
register('./source.mjs', import.meta.url);
const { default: seen } = await import('./special.cjs');
console.log(seen);
