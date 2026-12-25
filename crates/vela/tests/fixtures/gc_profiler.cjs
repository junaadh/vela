// v8.GCProfiler, alone and beside another and an observer of 'gc'.
const v8 = require('node:v8');
const { PerformanceObserver } = require('node:perf_hooks');
if (globalThis.gc === undefined) {
  const { spawnSync } = require('node:child_process');
  const { status } = spawnSync(process.execPath, ['--expose-gc', __filename], { stdio: 'inherit' });
  process.exit(status);
}
const collect = globalThis.gc;

const { GCProfiler } = v8;
console.log(GCProfiler.name, GCProfiler.length, new GCProfiler());
console.log(Object.getOwnPropertyDescriptors(GCProfiler.prototype));

// Only collections asked for are whole ones for sure.
const whole = (profile) => profile.statistics.filter(({ gcType }) => gcType === 'MarkSweepCompact');

const outer = new GCProfiler();
console.log(outer.stop());
const before = Date.now();
outer.start();
outer.start();
collect();
const inner = new GCProfiler();
inner.start();
collect();
const nested = inner.stop();
collect();
const profile = outer.stop();
console.log(outer.stop(), inner[Symbol.dispose]());
console.log(whole(profile).length >= 3, whole(nested).length >= 1, whole(profile).length > whole(nested).length);
console.log(Object.keys(profile), profile.version);
console.log(profile.startTime >= before, profile.endTime >= profile.startTime, profile.endTime <= Date.now());

const [one] = whole(profile);
console.log(Object.keys(one), one.cost > 0);
for (const heap of [one.beforeGC, one.afterGC]) {
  console.log(Object.keys(heap));
  console.log(Object.keys(heap.heapStatistics), Object.values(heap.heapStatistics).every(Number.isSafeInteger));
  console.log(heap.heapStatistics.usedHeapSize > 0, heap.heapStatistics.totalHeapSize >= heap.heapStatistics.usedHeapSize);
  console.log(heap.heapSpaceStatistics.map(({ spaceName }) => spaceName));
  console.log(Object.keys(heap.heapSpaceStatistics[0]));
}

// What a collection frees shows.
const hold = () => Array.from({ length: 1e5 }, (_, i) => ({ i })).length;
outer.start();
collect();
const held = hold();
collect();
const [, freed] = whole(outer.stop()).slice(-2);
console.log(held, freed.beforeGC.heapStatistics.usedHeapSize - freed.afterGC.heapStatistics.usedHeapSize > 1e6);

// An observer hears of a collection though a profiler was told of it first, and after this turn.
let heard = 0;
const waiting = setInterval(() => {}, 1000);
const observer = new PerformanceObserver((list) => {
  heard += list.getEntries().filter(({ detail }) => detail.flags !== 0).length;
  if (heard < 2) return;
  observer.disconnect();
  clearInterval(waiting);
  console.log('observed');
});
observer.observe({ entryTypes: ['gc'] });
outer.start();
collect();
console.log(whole(outer.stop()).length >= 1, heard);
collect();
