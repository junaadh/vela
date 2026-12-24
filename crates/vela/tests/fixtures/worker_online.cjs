// A worker tells that it runs whatever its code loads, and what `terminate` gives.
const { Worker } = require('node:worker_threads');
const codes = {
  empty: '1',
  timer: 'setTimeout(() => {}, 20)',
  message: 'require("worker_threads").parentPort.postMessage("hi")',
  prints: 'console.log("one"); process.stdout.write("two\\n")',
  fails: 'process.exit(4)',
  stays: 'setInterval(() => {}, 1000)',
  busy: 'while (true);',
};
(async () => {
  for (const [name, code] of Object.entries(codes)) {
    const worker = new Worker(code, { eval: true, stdout: true });
    const told = [];
    worker.on('online', () => { told.push('online'); if (name === 'stays' || name === 'busy') worker.terminate().then((code) => told.push('terminated ' + code)); });
    worker.on('message', (value) => told.push('message ' + value));
    worker.stdout.on('data', (chunk) => told.push(JSON.stringify(String(chunk))));
    await new Promise((resolve) => worker.on('exit', (code) => { told.push('exit ' + code); resolve(); }));
    await new Promise(setImmediate);
    console.log(name, told.join(', '), '|', await worker.terminate());
  }
})();
