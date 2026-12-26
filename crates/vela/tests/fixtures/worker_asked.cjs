// What a program asks its workers for: their parts of a diagnostic report, heap snapshots and heap
// statistics, of one that waits, one whose script runs, one in `Atomics.wait` and one with a worker.
const { Worker } = require('node:worker_threads');
const { once } = require('node:events');

const own = (frame) => !/node:internal|eval\]-wrapper/.test(frame);

function show(report, depth = 1) {
  for (const { header, javascriptStack: { message, stack }, workers, ...rest } of report.workers) {
    console.log('  '.repeat(depth), header.event, header.trigger, header.filename, header.threadId > 0,
                header.processId === process.pid, message, stack.filter(own), 'environmentVariables' in rest,
                'networkInterfaces' in header, rest.javascriptHeap.totalMemory > 0, rest.libuv.length > 0);
    show({ workers }, depth + 1);
  }
}

async function snapshot(worker, options) {
  const stream = await worker.getHeapSnapshot(options);
  let text = '';
  for await (const chunk of stream) text += chunk;
  const { snapshot, nodes, strings } = JSON.parse(text);
  return [stream.constructor.name, snapshot.node_count > 1000, nodes.length > 1000, strings.includes('MarkedForTheTest')];
}

async function start(code, options) {
  const worker = new Worker(`class MarkedForTheTest {} globalThis.kept = new MarkedForTheTest();
${code}`, { eval: true, ...options });
  await once(worker, 'message');
  return worker;
}

(async () => {
  const post = "const { parentPort, Worker } = require('node:worker_threads'); parentPort.postMessage(0);";
  const waiting = await start(`${post} parentPort.on('message', (value) => parentPort.postMessage(value));`, { name: ' waits ' });
  const spinning = await start(`${post}
function spin() { for (let i = 0; ; i++) new Array(3); }
class Outer { run() { spin(); } }
new Outer().run();`, { name: 'spins' });
  const recursing = await start(`${post}
function fib(n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }
fib(100);`, { name: 'recurses' });
  const blocked = await start(`${post}
Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0);`, { name: 'blocked' });
  // 'online' does not say the script has run: the inner one says that itself, so that it waits when asked.
  const outer = await start(`const inner = new (require('node:worker_threads').Worker)("setInterval(() => {}, 1000); require('node:worker_threads').parentPort.postMessage(0)", { eval: true, name: 'inner' });
inner.on('message', () => require('node:worker_threads').parentPort.postMessage(0));`, { name: 'outer' });

  const report = process.report.getReport();
  // Each comes when it is ready.
  report.workers.sort((one, other) => one.header.threadId - other.header.threadId);
  // Where the numbers of `fib`'s calls are depends on the moment.
  report.workers[2].javascriptStack.stack = report.workers[2].javascriptStack.stack.slice(0, 1).map((frame) => frame.replace(/:\d+\)$/, ':C)'));
  report.workers[1].javascriptStack.stack = report.workers[1].javascriptStack.stack.map((frame) => frame.replace(/(spin .*):\d+\)$/, '$1:C)'));
  show(report);
  // They have settings of their own.
  process.report.excludeEnv = true;
  process.report.excludeNetwork = true;
  const { environmentVariables, header: { networkInterfaces }, workers } = process.report.getReport(new Error('mine'));
  console.log(environmentVariables, networkInterfaces);
  show({ workers: workers.filter(({ header: { event } }) => event.includes('waits')) });

  for (const worker of [waiting, spinning, recursing, blocked, outer]) {
    console.log(await snapshot(worker), await snapshot(worker, { exposeNumericValues: true }));
    const statistics = await worker.getHeapStatistics();
    console.log(Object.keys(statistics).length, statistics.used_heap_size > 0, statistics.heap_size_limit > statistics.used_heap_size);
  }
  // Both, and each what it asked for.
  const both = await Promise.all([snapshot(waiting), waiting.getHeapStatistics(), snapshot(waiting)]);
  console.log(both.map((one) => Array.isArray(one)));
  // The messages go on.
  waiting.postMessage('still there');
  console.log(await once(waiting, 'message'));

  for (const options of [1, null, [], { exposeInternals: 1 }, { exposeNumericValues: 'x' }]) {
    try {
      waiting.getHeapSnapshot(options);
    } catch ({ name, code, message }) {
      console.log(name, code, message);
    }
  }
  for (const worker of [waiting, spinning, recursing, blocked, outer]) {
    console.log(await worker.terminate());
    for (const method of ['getHeapSnapshot', 'getHeapStatistics']) {
      await worker[method]().catch(({ name, code, message }) => console.log(name, code, message));
    }
  }
  console.log(process.report.getReport().workers);
})();
