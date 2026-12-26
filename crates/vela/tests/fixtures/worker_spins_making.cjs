// A worker that does nothing but make built-in objects still answers what it is asked.
const { Worker } = require('node:worker_threads');
const { once } = require('node:events');

(async () => {
  for (const made of ['new Map()', 'new Array(3)', 'new Set()']) {
    const worker = new Worker(`require('node:worker_threads').parentPort.postMessage(0);
function spin() { for (let i = 0; ; i++) ${made}; }
spin();`, { eval: true });
    await once(worker, 'message');
    const [report] = process.report.getReport().workers;
    const statistics = await worker.getHeapStatistics();
    console.log(made, report.javascriptStack.stack.some((frame) => frame.includes('spin')), statistics.used_heap_size > 0, await worker.terminate());
  }
})();
