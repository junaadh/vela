// What the process says of its memory, its timers and its workers.
const v8 = require('node:v8');
const { Worker, isMainThread } = require('node:worker_threads');

const before = process.memoryUsage();
console.log(Object.keys(before), Object.values(before).every((n) => Number.isInteger(n) && n > 0));
console.log(before.heapUsed <= before.heapTotal, before.heapTotal <= before.rss, before.arrayBuffers <= before.external);

const size = 32 * 1024 * 1024;
const buffer = new Uint8Array(size).fill(1);
const filled = process.memoryUsage();
console.log(filled.arrayBuffers - before.arrayBuffers >= size, filled.external - before.external >= size);
console.log(filled.rss - before.rss > size / 2, process.memoryUsage.rss() > size, buffer.length === size);

const kept = Array.from({ length: 300000 }, (_, i) => ({ i, text: `item ${i}` }));
const grown = process.memoryUsage();
console.log(grown.heapUsed - filled.heapUsed > 5e6, kept.length);

const heap = v8.getHeapStatistics();
console.log(heap.used_heap_size > 5e6, heap.total_heap_size >= heap.used_heap_size, heap.heap_size_limit > heap.used_heap_size);
console.log(heap.external_memory >= size, heap.total_allocated_bytes >= heap.used_heap_size, v8.getHeapSpaceStatistics().length);
console.log(process.availableMemory() > 0);

const active = () => process.getActiveResourcesInfo().filter((type) => type === 'Timeout' || type === 'Immediate');
console.log(active());
setTimeout(() => {}, 1).unref();
setImmediate(() => {
  console.log('immediate', active());
  const interval = setInterval(() => {
    console.log('running', active());
    clearInterval(interval);
    console.log('cleared', active());
    workers();
  }, 1);
  console.log(active());
});
console.log(active());

async function workers() {
  const worker = new Worker(`
    const { parentPort } = require('node:worker_threads');
    parentPort.on('message', (ms) => {
      if (ms === 'end') return parentPort.close();
      const from = Date.now();
      while (Date.now() - from < ms);
      parentPort.postMessage('done');
    });
  `, { eval: true });
  const elu = () => worker.performance.eventLoopUtilization;
  const message = () => new Promise((resolve) => worker.once('message', resolve));
  console.log('not yet', worker.performance.eventLoopUtilization());
  await new Promise((resolve) => worker.once('online', resolve));
  worker.postMessage(1);
  await message();

  const start = elu()();
  const idleCpu = await worker.cpuUsage();
  await new Promise((resolve) => setTimeout(resolve, 300));
  const slept = elu()(start);
  console.log('asleep', slept.idle > 150, slept.utilization < 0.5);
  const asleep = await worker.cpuUsage(idleCpu);
  console.log((asleep.user + asleep.system) / 1000 < 150);

  const awake = elu()();
  const busyCpu = await worker.cpuUsage();
  worker.postMessage(300);
  await message();
  const worked = elu()(awake);
  console.log('busy', worked.active >= 290, worked.utilization > 0.5);
  const busy = await worker.cpuUsage(busyCpu);
  console.log((busy.user + busy.system) / 1000 > 50);
  for (const bad of [{}, { user: -1, system: 1 }, 1]) {
    try { worker.cpuUsage(bad); } catch (e) { console.log(e.name, e.code, e.message); }
  }

  worker.postMessage('end');
  await new Promise((resolve) => worker.once('exit', resolve));
  console.log('gone', worker.performance.eventLoopUtilization());
  await worker.cpuUsage().catch((e) => console.log(e.name, e.code, e.message));
}
