import { Worker, isMainThread } from 'node:worker_threads'; import { register } from 'node:module';
if (isMainThread) { new Worker(new URL(import.meta.url)).on('exit', async (c) => { console.log('worker', c, (await import('./b.mjs')).b); }); }
else { register('./second.mjs', import.meta.url); console.log((await import('./b.mjs')).b); }
