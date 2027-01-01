const { Worker, isMainThread, parentPort, workerData, MessageChannel } = require('node:worker_threads');
if (isMainThread) {
  const worker = new Worker(__filename, { workerData: 20 });
  worker.on('message', (value) => console.log(value));
  worker.on('exit', (code) => console.log('exit', code));
  const { port1, port2 } = new MessageChannel();
  port2.on('message', (value) => { console.log(value); port1.close(); });
  port1.postMessage('port');
} else {
  parentPort.postMessage(workerData + 1);
}
