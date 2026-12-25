// Ports in the transfer list but not in the message still arrive, in the order of the list.
const { Worker, MessageChannel, isMainThread, parentPort } = require('worker_threads');
if (isMainThread) {
  const worker = new Worker(__filename);
  const one = new MessageChannel();
  const two = new MessageChannel();
  one.port1.on('message', (message) => {
    console.log(message);
    two.port1.close();
  });
  worker.postMessage({ inside: two.port2 }, [one.port2, two.port2]);
  worker.on('exit', (code) => console.log('exit', code));
} else {
  parentPort.addEventListener('message', ({ data, ports }) => {
    ports[0].postMessage([ports.length, ports[1] === data.inside]);
    ports[0].close();
    parentPort.close();
  }, { once: true });
}
