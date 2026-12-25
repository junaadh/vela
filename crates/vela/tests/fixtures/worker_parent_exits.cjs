// Workers end with a parent that exits while they start, which it does at any moment of that.
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const { Worker, isMainThread, workerData } = require('node:worker_threads');

const size = (file) => (fs.existsSync(file) ? fs.statSync(file).size : 0);
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function main() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'worker-parent-exits-'));
  const file = path.join(dir, 'beats');
  const codes = [];
  for (let i = 0; i < 10; i++) codes.push(spawnSync(process.execPath, [__filename, file], { stdio: 'inherit' }).status);
  let stopped = false;
  for (let tries = 0; !stopped && tries < 20; tries++) {
    const before = size(file);
    await pause(250);
    stopped = size(file) === before;
  }
  console.log(codes.join(), 'stopped:', stopped);
  // A worker that is left cannot write any more, and ends.
  fs.rmSync(dir, { recursive: true });
}

if (!isMainThread) {
  setInterval(() => fs.appendFileSync(workerData, '.'), 5);
} else if (process.argv.length > 2) {
  for (let i = 0; i < 9; i++) new Worker(__filename, { workerData: process.argv[2] });
  new Worker(__filename, { workerData: process.argv[2] }).on('online', () => process.exit(0));
} else {
  main();
}
