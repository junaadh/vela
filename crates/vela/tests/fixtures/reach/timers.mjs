import { setTimeout, setImmediate, setInterval } from 'node:timers/promises';
process.nextTick(() => console.log('tick'));
queueMicrotask(() => console.log('micro'));
console.log(await setTimeout(1, 'timeout'), await setImmediate('immediate'));
let left = 2;
for await (const value of setInterval(1, 'interval')) { console.log(value); if (--left === 0) break; }
const timer = globalThis.setInterval(() => {}, 1000);
timer.unref().ref();
clearInterval(timer);
