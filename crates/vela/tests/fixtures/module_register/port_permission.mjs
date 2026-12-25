import { Worker, isMainThread, parentPort } from 'node:worker_threads'; import net from 'node:net';
if (isMainThread) { const w = new Worker(new URL(import.meta.url)); w.on('message', (m) => { console.log(m); if (m !== 'pong') return; w.postMessage('end'); }); w.on('error', (e) => console.log(e.code, e.permission)); w.on('exit', (c) => console.log(c)); w.postMessage('ping'); }
else { parentPort.on('message', (m) => { if (m === 'end') return parentPort.close(); try { net.connect(9); } catch (e) { parentPort.postMessage(e.code + ' ' + e.permission); } parentPort.postMessage('pong'); }); }
