import { Worker, isMainThread, parentPort } from 'node:worker_threads';
if (isMainThread) { const w = new Worker(new URL(import.meta.url)); w.on('message', (m) => console.log(m.pid === process.pid, m.ppid === process.ppid, m.nested)); }
else if (process.argv[2] !== 'x') { const w = new Worker(new URL(import.meta.url), { argv: ['x'] }); w.on('message', (n) => parentPort.postMessage({ pid: process.pid, ppid: process.ppid, nested: n.pid === process.pid && n.ppid === process.ppid })); }
else parentPort.postMessage({ pid: process.pid, ppid: process.ppid });
