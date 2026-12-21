// What the loop and the process say they did: asleep, busy, and at exit.
const { performance, eventLoopUtilization } = require('node:perf_hooks');
const { nodeTiming } = performance;
console.log('before', nodeTiming.loopStart, nodeTiming.loopExit, nodeTiming.idleTime, eventLoopUtilization());

const error = (f) => { try { f(); } catch (e) { return `${e.name} ${e.code}`; } };
for (const usage of [process.cpuUsage, process.threadCpuUsage]) {
  console.log(usage.name, error(() => usage(1)), error(() => usage({ user: -1 })), error(() => usage({ user: 0, system: 'a' })));
}

const cpu = process.cpuUsage();
const thread = process.threadCpuUsage();
const spent = ({ user, system }) => (user + system) / 1000;
setTimeout(() => {
  const slept = eventLoopUtilization();
  console.log('asleep', slept.idle > 200, slept.utilization < 0.5, slept.idle === nodeTiming.idleTime, nodeTiming.loopStart > 0);
  console.log('cpu', spent(process.cpuUsage(cpu)) < 200, spent(process.threadCpuUsage(thread)) < 200);
  const busy = process.cpuUsage();
  const busyThread = process.threadCpuUsage();
  const from = performance.now();
  while (performance.now() - from < 50);
  const worked = eventLoopUtilization(slept);
  console.log('busy', worked.idle, worked.active >= 50, worked.utilization, spent(process.cpuUsage(busy)) > 0, spent(process.threadCpuUsage(busyThread)) > 0);
  const { userCPUTime, maxRSS } = process.resourceUsage();
  console.log('usage', userCPUTime > 0, maxRSS > 1000 && maxRSS < 4e6);
}, 400);
process.on('exit', () => console.log('exit', nodeTiming.loopExit > nodeTiming.loopStart));
