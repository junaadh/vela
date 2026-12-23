// A SharedArrayBuffer between workers: the same memory, Atomics.wait, notify and waitAsync.
const { Worker, isMainThread, parentPort, workerData } = require('node:worker_threads');
if (!isMainThread) {
  const { sab, step } = workerData, a = new Int32Array(sab);
  if (step === 'add') { for (let i = 0; i < 20000; i++) Atomics.add(a, 1, 1); Atomics.add(a, 0, 1); Atomics.notify(a, 0); return; }
  if (step === 'wait') { Atomics.store(a, 0, 1); Atomics.notify(a, 0); parentPort.postMessage(Atomics.wait(a, 2, 0)); return; }
  if (step === 'echo') { parentPort.once('message', (m) => { m.view[1] = 9; parentPort.postMessage({ back: m.view.buffer, same: m.view.buffer === m.again, len: m.view.length, off: m.view.byteOffset }); }); return; }
  if (step === 'async') { Atomics.waitAsync(a, 3, 0).value.then((r) => { clearInterval(busy); parentPort.postMessage(r); }); const busy = setInterval(() => {}, 1000); Atomics.store(a, 0, 1); Atomics.notify(a, 0); return; }
}
const start = (step, sab, n = 1) => Array.from({ length: n }, () => new Worker(__filename, { workerData: { sab, step } }));
const message = (w) => new Promise((done, no) => { w.once('message', done); w.once('error', no); });
const exit = (w) => new Promise((done) => w.once('exit', done));
(async () => {
  const busy = setInterval(() => {}, 1000);
  let sab = new SharedArrayBuffer(16), a = new Int32Array(sab);
  a[3] = 77;
  const adders = start('add', sab, 3);
  // Blocks this thread until all three are done.
  for (let n; (n = Atomics.load(a, 0)) < 3;) Atomics.wait(a, 0, n, 20000);
  console.log('added', a[1], a[3]);
  await Promise.all(adders.map(exit));

  sab = new SharedArrayBuffer(16); a = new Int32Array(sab);
  const waiter = start('wait', sab)[0], said = message(waiter);
  Atomics.wait(a, 0, 0, 20000);
  let woken = 0;
  while ((woken = Atomics.notify(a, 2)) === 0) await new Promise((r) => setTimeout(r, 1));
  console.log('woken', woken, await said);

  sab = new SharedArrayBuffer(16);
  const echo = start('echo', sab)[0], view = new Uint8Array(sab, 4, 8);
  echo.postMessage({ view, again: sab });
  const { back, same, len, off } = await message(echo);
  view[0] = 5;
  console.log('echo', same, len, off, view[1], new Uint8Array(back)[4], back === sab, back instanceof SharedArrayBuffer);

  sab = new SharedArrayBuffer(16); a = new Int32Array(sab);
  const later = start('async', sab)[0], heard = message(later);
  Atomics.wait(a, 0, 0, 20000);
  console.log('waitAsync', Atomics.notify(a, 3), await heard);

  const own = Atomics.waitAsync(a, 1, 0), late = Atomics.waitAsync(a, 1, 0, 10);
  console.log('timed out', await late.value, Atomics.notify(a, 1), await own.value);
  // Does not keep the program running.
  clearInterval(busy);
  Atomics.waitAsync(a, 1, 0);
})();
