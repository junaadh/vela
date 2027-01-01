// postMessageToThread between the main thread, a worker and a worker of that one.
const { Worker, postMessageToThread, threadId, workerData, parentPort, MessageChannel } = require('worker_threads');
const role = workerData?.role ?? 'main';

const failed = (error) => error.name + ' ' + error.code + ' ' + error.message;
const send = (target, value, transfer, timeout) =>
  postMessageToThread(target, value, transfer, timeout).then(() => 'delivered', failed);

// What a thread hears is answered on the port that came with it, so the main thread says it all.
function listen() {
  process.on('workerMessage', ({ port, text }, source) => {
    if (text === 'throw') throw new Error('refused');
    port.postMessage(`thread ${threadId} got "${text}" from ${source}`);
    port.close();
  });
}

async function ask(target, text) {
  const { port1, port2 } = new MessageChannel();
  const answered = new Promise((resolve) => port1.once('message', resolve));
  const sent = await send(target, { text, port: port2 }, [port2]);
  const said = await answered;
  port1.close();
  return said + ', ' + sent;
}

const start = (name, more) => new Promise((resolve) => {
  const worker = new Worker(__filename, { workerData: { role: name, ...more } });
  worker.once('message', (ids) => resolve({ worker, ids }));
});

if (role === 'main') {
  listen();
  (async () => {
    console.log(await send(0, 1));
    console.log(await send(99, 1));
    const { worker, ids } = await start('child');
    console.log('ids', ids.join());
    for (const id of ids) console.log(await ask(id, 'hello'));
    console.log(await send(ids[0], { text: 'throw' }));
    const second = await start('quiet');
    console.log('id', second.ids[0]);
    console.log(await send(second.ids[0], 1));
    worker.postMessage('report');
    const lines = await new Promise((resolve) => worker.once('message', resolve));
    for (const line of lines) console.log(line);
    second.worker.postMessage('end');
    worker.postMessage('end');
    await new Promise((resolve) => worker.once('exit', resolve));
    console.log(await send(ids[0], 1));
    // After the others are gone: which of two ends first is nobody's to say.
    const gone = await start('closes');
    gone.worker.once('exit', (code) => console.log('closed its port and ended', code));
  })();
} else if (role === 'child') {
  listen();
  start('grandchild').then(({ worker, ids }) => {
    parentPort.postMessage([threadId, ...ids]);
    parentPort.on('message', async (message) => {
      if (message === 'end') {
        worker.postMessage('end');
        parentPort.close();
        return;
      }
      parentPort.postMessage([await ask(0, 'from a child'), await ask(ids[0], 'to its own'), await send(threadId, 1)]);
    });
  });
} else if (role === 'closes') {
  parentPort.postMessage([threadId]);
  parentPort.close();
} else {
  if (role === 'grandchild') listen();
  parentPort.postMessage([threadId]);
  parentPort.once('message', () => parentPort.close());
}
