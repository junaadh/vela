import { Worker, MessageChannel, receiveMessageOnPort } from 'node:worker_threads';
import { once } from 'node:events';
const alive = setInterval(() => {}, 1000);
// Sent on: main -> A -> B, and back
{
  const { port1, port2 } = new MessageChannel();
  const b = "const { workerData: p } = require('worker_threads'); p.on('message', (m) => { p.postMessage('B got ' + m); if (m === 'end') p.close(); });";
  const a = "const { workerData: p, Worker } = require('worker_threads'); new Worker(" + JSON.stringify(b) + ", { eval: true, workerData: p, transferList: [p] });";
  port1.postMessage('one');
  const w = new Worker(a, { eval: true, workerData: port2, transferList: [port2] });
  port1.on('message', (m) => console.log(m));
  port1.postMessage('two'); port1.postMessage('end');
  await Promise.all([once(port1, 'close'), once(w, 'exit')]); console.log('closed');
}
// Between two workers
{
  const c = new MessageChannel();
  const src = (first) => "const { workerData: p, parentPort } = require('worker_threads'); p.on('message', (m) => { parentPort.postMessage(m); if (m < 4) p.postMessage(m + 1); else p.close(); });" + (first ? 'p.postMessage(1);' : '');
  const x = new Worker(src(true), { eval: true, workerData: c.port1, transferList: [c.port1] });
  const y = new Worker(src(false), { eval: true, workerData: c.port2, transferList: [c.port2] });
  const seen = []; x.on('message', (m) => seen.push(m)); y.on('message', (m) => seen.push(m));
  await Promise.all([once(x, 'exit'), once(y, 'exit')]); console.log(seen.sort());
}
// Blocking both ways, small and large
{
  const lock = new Int32Array(new SharedArrayBuffer(8));
  const { port1, port2 } = new MessageChannel();
  const w = new Worker(`const { workerData: { lock, port }, receiveMessageOnPort } = require('worker_threads');
    let seen = 0; for (;;) { Atomics.wait(lock, 0, seen); seen = Atomics.load(lock, 0); let r; while (!(r = receiveMessageOnPort(port))); 
    port.postMessage({ n: r.message.length }); port.postMessage(r.message); Atomics.add(lock, 1, 1); Atomics.notify(lock, 1); if (seen === 3) break; }`,
    { eval: true, workerData: { lock, port: port2 }, transferList: [port2] });
  const ended = once(w, 'exit');
  let k = 0;
  for (const size of [1, 1000, 5000]) {
    port1.postMessage('x'.repeat(size)); Atomics.add(lock, 0, 1); Atomics.notify(lock, 0);
    Atomics.wait(lock, 1, k++, 5000);
    const got = []; while (got.length < 2) { const r = receiveMessageOnPort(port1); if (r) got.push(r.message); }
    console.log(got[0], got[1].length, receiveMessageOnPort(port1));
  }
  await ended;
}
// ref and unref after the transfer: this one ends though the port is open
{
  const { port1, port2 } = new MessageChannel();
  const w = new Worker("const { workerData: p } = require('worker_threads'); p.on('message', () => {}); p.unref(); p.postMessage('x')", { eval: true, workerData: port2, transferList: [port2] });
  port1.unref();
  const [[message], [code]] = await Promise.all([once(port1, 'message'), once(w, 'exit')]); console.log(message, 'exit', code);
}
clearInterval(alive);
