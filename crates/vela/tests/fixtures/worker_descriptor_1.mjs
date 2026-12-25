import { Worker, isMainThread, parentPort, workerData } from 'node:worker_threads';
import { writeSync } from 'node:fs';
import { execFileSync, spawnSync } from 'node:child_process';
if (isMainThread) {
  const lock = new Int32Array(new SharedArrayBuffer(4));
  const w = new Worker(new URL(import.meta.url), { workerData: lock, stdout: true });
  w.stdout.on('data', (d) => process.stdout.write('from stdout: ' + d));
  writeSync(1, 'main waits\n');
  Atomics.wait(lock, 0, 0);
  writeSync(1, 'main goes on\n');
  w.on('message', (m) => console.log('message', m));
  w.on('exit', (c) => console.log('exit', c));
} else {
  writeSync(1, 'worker, straight\n');
  spawnSync(process.execPath, ['-e', 'console.log("its child")'], { stdio: 'inherit' });
  Atomics.store(workerData, 0, 1); Atomics.notify(workerData, 0);
  process.stdout.write('streamed\n');
  parentPort.postMessage([process.stdout.isTTY, 'x'.repeat(300000).length]);
}
