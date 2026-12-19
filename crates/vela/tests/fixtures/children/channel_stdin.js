const { fork } = require('node:child_process');
const { Worker, isMainThread, parentPort } = require('node:worker_threads');

if (!isMainThread || process.send) {
  const port = parentPort || process;
  const chunks = [];
  let ended = false;
  let message;
  function finish() {
    if (!ended || !message) return;
    const bytes = Buffer.concat(chunks);
    const result = [message, bytes.length, bytes[0], bytes[bytes.length - 1]].join(' ');
    if (parentPort) {
      parentPort.postMessage(result);
      parentPort.close();
    } else {
      process.send(result);
    }
  }
  port.once('message', value => { message = value; finish(); });
  process.stdin.on('data', chunk => chunks.push(chunk));
  process.stdin.on('end', () => { ended = true; finish(); });
} else {
  const bytes = Buffer.alloc(100000, 255);
  bytes[0] = 0;
  const child = fork(__filename, [], { silent: true });
  child.once('message', result => {
    console.log(result);
    child.disconnect();
    const worker = new Worker(__filename, { stdin: true });
    worker.once('message', reply => console.log(reply));
    worker.stdin.end(bytes);
    worker.postMessage('worker');
  });
  child.stdin.end(bytes);
  child.send('fork');
}
