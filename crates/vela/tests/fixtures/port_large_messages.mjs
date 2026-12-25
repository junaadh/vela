import { Worker, MessageChannel, receiveMessageOnPort } from 'node:worker_threads';
import { once } from 'node:events';
const lock = new Int32Array(new SharedArrayBuffer(8));
const { port1, port2 } = new MessageChannel();
// The worker blocks too, and writes much to stdout meanwhile
const w = new Worker(`const { workerData: { lock, port }, receiveMessageOnPort } = require('worker_threads');
  for (let n = 0; n < 3; n++) { Atomics.wait(lock, 0, n); const { message } = receiveMessageOnPort(port);
    process.stdout.write('o'.repeat(300000)); port.postMessage(message + '!'); port.postMessage(n); Atomics.add(lock, 1, 1); Atomics.notify(lock, 1); }
  port.close(); process.stdout.write('last'); process.exit(7);`, { eval: true, workerData: { lock, port: port2 }, transferList: [port2], stdout: true });
let out = 0, end = ''; w.stdout.on('data', (d) => { out += d.length; end = String(d).slice(-4); });
const exit = once(w, 'exit');
for (const [n, size] of [10, 100000, 5000000].entries()) {
  port1.postMessage('x'.repeat(size)); Atomics.add(lock, 0, 1); Atomics.notify(lock, 0);
  console.log(Atomics.wait(lock, 1, n, 5000) === 'timed-out', receiveMessageOnPort(port1).message.length, receiveMessageOnPort(port1).message);
}
console.log(await exit, out, end);
// Its last message, sent as it ends
const x = new Worker("require('worker_threads').parentPort.postMessage('y'.repeat(4e6)); process.exit(0)", { eval: true });
const got = once(x, 'message'); await once(x, 'exit'); console.log((await got)[0].length);
