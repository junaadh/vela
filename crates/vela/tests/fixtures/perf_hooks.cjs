// Histograms, observers and the times of node:perf_hooks, printed without what differs by run.
'use strict';
const perfHooks = require('node:perf_hooks');
const { createServer } = require('node:http');
const { gzipSync } = require('node:zlib');
const { MessageChannel } = require('node:worker_threads');
const {
  createHistogram, createSlidingWindowHistogram, importHistogram, monitorEventLoopDelay, performance, PerformanceObserver, timerify,
} = perfHooks;

// Ten digits: the last ones are the C library's.
const round = (key, value) => (typeof value === 'number' && !Number.isInteger(value) ? Number(value.toPrecision(10)) : typeof value === 'bigint' ? value + 'n' : value);
const show = (label, get) => {
  let value;
  try {
    value = get();
    if (value instanceof Map) value = [...value];
  } catch (error) {
    value = `${error.name} ${error.code} ${error.message}`;
  }
  console.log(label, JSON.stringify(value, round));
};

const some = createHistogram();
for (let i = 1; i <= 100; i++) some.record(i * 3);
const others = createHistogram();
for (let i = 1; i <= 80; i++) others.record(i * i);
show('toJSON', () => some);
show('percentiles', () => others.percentilesBigInt);
show('percentilesAt', () => others.percentilesAt([99, 1, 50]));
show('linear', () => others.linearBuckets(1000));
show('log', () => others.logBuckets(4, 2.7));
show('cdf', () => [others.cdf(-1), others.cdf(100), others.ccdf(100), others.cdf(1e18)]);
show('countAt', () => [others.countAt(4), others.countAt(5), others.countAt(-1), others.countAt(1e18)]);
show('meanCI', () => [some.meanCI(), some.meanCI({ confidence: 0.5 })]);
show('percentileCI', () => [some.percentileCI(50), others.percentileCI(99, { confidence: 0.5 })]);
show('welch', () => some.welchTest(others));
show('mannWhitney', () => some.mannWhitneyTest(others));
show('effects', () => [some.ksTest(others), some.cohensD(others), some.cliffsD(others), some.cliffsD(some)]);

const wide = createHistogram({ highest: 2n ** 63n - 1n });
wide.record(2n ** 62n);
wide.record(2n ** 62n);
wide.record(2n ** 63n - 1n);
show('wide', () => [wide.max, wide.maxBigInt, wide.mean, wide.stddev, wide.percentilesBigInt.size]);
const coarse = createHistogram({ lowest: 1000, highest: 1e9 });
coarse.record(5);
show('coarse', () => [coarse.min, coarse.max, coarse.mean, coarse.countAt(511), coarse.countAt(512)]);
const narrow = createHistogram({ highest: 10 });
narrow.record(11);
show('exceeds', () => [narrow.count, narrow.exceeds]);

const averaged = createHistogram({ halfLife: 5, threshold: 3 });
averaged.record(5);
averaged.record(1);
show('ewma', () => [averaged.ewmaMean, averaged.ewmaStddev, averaged.ewmaErrorRate, averaged.burnRate(0.99)]);
const bytes = averaged.export();
show('export', () => Buffer.from(bytes).toString('hex'));
show('import', () => importHistogram(bytes));
for (const cut of [0, 1, 7, bytes.length - 1]) show('cut ' + cut, () => importHistogram(bytes.subarray(0, cut)));
for (const at of [0, 1, 4, 20, 27]) {
  const damaged = Uint8Array.from(bytes);
  damaged[at] ^= 0xff;
  show('damaged ' + at, () => importHistogram(damaged));
}

const before = some.snapshot();
some.record(1000);
some.record(2000);
show('diff', () => some.diff(before));
show('not earlier', () => before.diff(some));
show('other options', () => some.diff(narrow));
some.subtract(others);
show('subtract', () => some);
show('removed', () => some.diff(before));
some.recordCorrected(1000, 100);
show('corrected', () => [some.count, some.max]);
show('out of range', () => some.record(2n ** 64n));
show('bad options', () => createHistogram({ lowest: 2n ** 45n, highest: 2n ** 46n, figures: 5 }));

const window = createSlidingWindowHistogram({ chunks: 2, recordsPerChunk: 2 });
for (let i = 1; i <= 5; i++) window.record(i);
show('window', () => window.snapshot());
window.reset();
show('reset', () => window.snapshot().count);
show('clone', () => structuredClone(window));
console.log(structuredClone(others).constructor.name, structuredClone(before).constructor.name, others);

const timing = Object.entries({ ...performance.nodeTiming });
console.log(timing.map(([name]) => name).join());
console.log(Object.entries(Object.getOwnPropertyDescriptors(perfHooks.constants)).map(([name, { value, enumerable }]) => `${name}=${value}${enumerable ? '' : '*'}`).join('\n'));
show('observed', () => PerformanceObserver.supportedEntryTypes);

(async () => {
  for (const dequantize of ['none', 'hdr', 'all']) {
    const { quantiles, densities, ...rest } = await others.qrde({ bins: 4, dequantize });
    show('qrde ' + dequantize, () => [[...quantiles], [...densities], { ...rest, probabilities: [...rest.probabilities] }]);
  }

  // The clone that a port gives is the same histogram.
  const { port1, port2 } = new MessageChannel();
  const received = new Promise((resolve) => port1.once('message', resolve));
  port2.postMessage(others);
  (await received).record(9e6);
  show('shared', () => [others.count, others.max]);
  port1.close();

  const seen = [];
  const observer = new PerformanceObserver((list) => seen.push(...list.getEntries()));
  observer.observe({ entryTypes: ['function', 'measure'] });
  class Point {
    constructor(x) {
      this.x = x;
    }
  }
  const made = createHistogram();
  const TimedPoint = timerify(Point, { histogram: made });
  const point = new TimedPoint(7);
  console.log(point, point instanceof Point, TimedPoint.name, TimedPoint.length, made.count);
  await timerify(async function later(a) { return a; })(1);
  performance.mark('a', { startTime: 1 });
  performance.measure('m', { start: 'a', end: 5, detail: { why: 'test' } });
  for (const call of [
    () => performance.mark('nodeStart'), () => performance.mark('b', { startTime: -1 }), () => performance.measure('n', 'missing'),
    () => performance.measure('n', { start: 1, end: 2, duration: 3 }), () => performance.measure('n', { start: 1 }, 'a'),
  ]) show('refused', call);
  await new Promise(setImmediate);
  await new Promise(setImmediate);
  observer.disconnect();
  for (const { name, entryType, detail } of seen) console.log(name, entryType, detail);

  const server = createServer((request, response) => {
    if (request.url === '/moved') return response.writeHead(302, { location: '/text' }).end('to');
    if (request.url === '/none') return response.writeHead(204).end();
    if (request.url === '/lost') return request.socket.destroy();
    response.setHeader('content-encoding', 'gzip');
    response.end(gzipSync('a'.repeat(1000)));
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const base = `http://127.0.0.1:${server.address().port}`;
  for (const path of ['/text#part', '/moved', '/none', '/lost']) {
    performance.clearResourceTimings();
    await fetch(base + path).then((response) => response.text()).catch((error) => console.log(error.message));
    await new Promise((resolve) => setTimeout(resolve, 20));
    for (const entry of performance.getEntriesByType('resource')) {
      console.log(entry.name.slice(base.length), entry.initiatorType, entry.responseStatus, entry.encodedBodySize > 0, entry.decodedBodySize,
                  entry.transferSize - entry.encodedBodySize, entry.redirectStart > 0, entry.responseStart > 0, entry.responseEnd > entry.startTime,
                  entry.fetchStart === entry.connectEnd);
    }
  }
  server.close();
  server.closeAllConnections();

  // One that is enabled keeps nothing alive.
  const delay = monitorEventLoopDelay({ resolution: 1 });
  console.log(delay.enable(), delay.enable());
  await new Promise((resolve) => setTimeout(resolve, 50));
  console.log(delay.count > 0, delay.disable(), delay.disable(), delay.resetCount);
  monitorEventLoopDelay({ samplePerIteration: true }).enable();
  monitorEventLoopDelay().enable();
})();
