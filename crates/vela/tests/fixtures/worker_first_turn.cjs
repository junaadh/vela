// A worker's program runs as its loop polls, so its immediates come before the timers due.
'use strict';
const { Worker, isMainThread } = require('worker_threads');

if (isMainThread) {
  new Worker(__filename).on('exit', (code) => console.log('exit', code));
} else {
  setTimeout(() => console.log('timeout'), 0);
  setImmediate(() => {
    console.log('immediate');
    Promise.resolve().then(() => console.log('job'));
  });
  process.nextTick(() => console.log('tick'));
  const start = Date.now();
  while (Date.now() - start < 5);
}
