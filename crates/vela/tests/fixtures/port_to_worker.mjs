import { Worker, MessageChannel, receiveMessageOnPort, MessagePort } from 'node:worker_threads';
import { once } from 'node:events';
const log = (...a) => console.log(...a);
// Until all is seen, whatever keeps the program running.
const alive = setInterval(() => {}, 1000);
// Queued messages go first, in order; both directions; more than one port; .ports
{
  const { port1, port2 } = new MessageChannel();
  port1.postMessage('early 1'); port1.postMessage({ early: 2 });
  const w = new Worker(`const { workerData: { port }, parentPort } = require('worker_threads');
    port.on('message', (m) => { port.postMessage({ got: m }); if (m === 'end') { port.close(); parentPort.postMessage('closed'); } });`,
    { eval: true, workerData: { port: port2 }, transferList: [port2] });
  port1.postMessage('after');
  port1.on('message', (m) => log('main', m));
  port1.on('close', () => log('main close'));
  try { port2.postMessage('detached'); log('detached post is silent'); } catch (e) { log(e.name, e.message); }
  port1.postMessage('end');
  await Promise.all([once(w, 'exit'), once(port1, 'close')]);
}
// Through postMessage, and one made in the worker
{
  // Each port's own order: that between ports is not fixed.
  const seen = { a: [], b: [], c: [] };
  const w = new Worker(`const { parentPort, MessageChannel } = require('worker_threads');
    parentPort.once('message', ({ p, q }) => { p.postMessage('p'); q.postMessage('q'); q.close();
      const c = new MessageChannel(); c.port1.postMessage('from the worker'); parentPort.postMessage(c.port2, [c.port2]);
      c.port1.on('message', (m) => { c.port1.postMessage('echo ' + m); c.port1.close(); p.close(); }); });`, { eval: true });
  const a = new MessageChannel(), b = new MessageChannel();
  a.port1.on('message', (m) => seen.a.push(m)); b.port1.on('message', (m) => seen.b.push(m));
  a.port1.on('close', () => seen.a.push('close')); b.port1.on('close', () => seen.b.push('close'));
  const ends = [once(a.port1, 'close'), once(b.port1, 'close'), once(w, 'exit')];
  w.postMessage({ p: a.port2, q: b.port2 }, [a.port2, b.port2]);
  const [port] = await once(w, 'message');
  port.on('message', (m) => { seen.c.push(m); if (m[0] === 'f') port.postMessage('hi'); });
  await Promise.all([once(port, 'close'), ...ends]);
  log(port instanceof MessagePort, seen);
}
// The worker ends: the other end closes
for (const how of ['terminate', 'exit']) {
  const { port1, port2 } = new MessageChannel();
  const w = new Worker(`const { workerData, parentPort } = require('worker_threads'); workerData.on('message', () => process.exit(3)); parentPort.postMessage('up')`, { eval: true, workerData: port2, transferList: [port2] });
  await once(w, 'message');
  const closed = once(port1, 'close').then(() => log(how, 'close'));
  if (how === 'exit') port1.postMessage(1); else w.terminate();
  port1.ref();
  await closed;
}
// refusals
{
  const { port1, port2 } = new MessageChannel();
  const w = new Worker('require("worker_threads").parentPort.once("message", () => {})', { eval: true });
  for (const [name, f] of Object.entries({
    unlisted: () => w.postMessage(port2), twice: () => w.postMessage(port2, [port2, port2]), wrong: () => w.postMessage(1, [{}]),
    self: () => port1.postMessage(port1, [port1]), number: () => w.postMessage(1, [1]),
    data: () => new Worker('', { eval: true, workerData: port2 }),
  })) { try { f(); log(name, 'ok'); } catch (e) { log(name, e.name, e.code, e.message); } }
  const bytes = new Uint8Array(4); w.postMessage(bytes, [bytes.buffer]); log(bytes.length);
  await once(w, 'exit');
}
clearInterval(alive);
