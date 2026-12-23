// A worker ends once nothing listens on its parentPort.
const { Worker, isMainThread, parentPort, workerData } = require('node:worker_threads');
if (isMainThread) {
  (async () => {
    for (const kind of ['once', 'off', 'unref', 'none']) {
      const worker = new Worker(__filename, { workerData: kind });
      worker.on('message', (m) => console.log(kind, m));
      worker.postMessage('hello');
      console.log(kind, 'exit', await new Promise((done) => worker.on('exit', done)));
    }
  })();
} else {
  const kinds = {
    once: () => parentPort.once('message', (m) => parentPort.postMessage(m)),
    off: () => parentPort.on('message', function got(m) { parentPort.off('message', got); parentPort.postMessage(m); }),
    unref: () => parentPort.on('message', (m) => { parentPort.unref(); parentPort.postMessage(m); }),
    none: () => parentPort.postMessage('nothing to wait for'),
  };
  kinds[workerData]();
}
