import { register } from 'node:module';
import { MessageChannel, receiveMessageOnPort } from 'node:worker_threads';
const { port1, port2 } = new MessageChannel();
console.log(register('./hooks.mjs', { parentURL: import.meta.url, data: { prefix: 'given', port: port2, list: [1, new Map([[1, 2]])] }, transferList: [port2] }));
console.log(receiveMessageOnPort(port1)?.message);
console.log({ ...await import('virtual:one') });
console.log({ ...await import('virtual:cjs') });
console.log({ ...await import('./plain.cjs') });
console.log({ ...await import('./b.mjs') });
console.log((await import('node:fs')).readFileSync.name, import.meta.resolve('./b.mjs').slice(-6), import.meta.resolve('virtual:one'));
for (const s of ['bad:shape', 'bad:chain', 'bad:throw', './nowhere.mjs', 'nopkg']) {
  try { await import(s); console.log(s, 'loaded'); } catch (e) { console.log(s, e.name, e.code, e.message.replaceAll(import.meta.dirname, '<dir>').split('\n')[0], e instanceof Error); }
}
try { register('./gone.mjs', import.meta.url); } catch (e) { console.log(e.name, e.code); }
try { register('./gone.mjs'); } catch (e) { console.log(e.name, e.code, e.message); }
