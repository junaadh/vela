// Each buffer has a number of its own, which goes behind the message: no number may be read as part of it.
const { Worker, isMainThread, parentPort } = require('node:worker_threads');
if (isMainThread) {
  let good = 0;
  new Worker(__filename)
    .on('message', (buffer) => { if (buffer instanceof SharedArrayBuffer && buffer.byteLength === 4) good++; })
    .on('exit', (code) => console.log(good, code));
} else {
  for (let i = 0; i < 3000; i++) parentPort.postMessage(new SharedArrayBuffer(4));
}
