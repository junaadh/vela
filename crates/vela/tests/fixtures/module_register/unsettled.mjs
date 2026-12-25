import { register } from 'node:module';
register('data:text/javascript,' + encodeURIComponent('export function resolve(s, c, n) { return s === "never" ? new Promise(() => {}) : s === "exit" ? process.exit(42) : n(s, c); }'));
try { await import('never'); } catch (e) { console.log(e.code, e.message, e.details?.method); }
process.on('exit', (c) => console.log('exit', c));
await import('exit');
