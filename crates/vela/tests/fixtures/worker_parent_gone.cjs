// A worker ends with its parent, however that goes and whatever the worker is doing.
const { spawn } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const { Worker, isMainThread, parentPort, workerData } = require('node:worker_threads');

const beat = (file) => fs.appendFileSync(file, '.');
const works = {
  timer: (file) => setInterval(beat, 5, file),
  busy(file) {
    for (;;) beat(file);
  },
  // Its own worker is what writes.
  nested(file) {
    new Worker(__filename, { workerData: ['busy', file] });
    setInterval(() => {}, 1000);
  },
};
const ends = {
  exit: () => process.exit(),
  killed: () => process.kill(process.pid, 'SIGKILL'),
  unref: (worker) => worker.unref(),
};

const size = (file) => (fs.existsSync(file) ? fs.statSync(file).size : 0);
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function main() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'worker-parent-gone-'));
  for (const work of Object.keys(works)) {
    for (const end of Object.keys(ends)) {
      const file = path.join(dir, `${work}-${end}`);
      const child = spawn(process.execPath, [__filename, work, end, file], { stdio: ['ignore', 'pipe', 'inherit'] });
      let output = '';
      child.stdout.on('data', (chunk) => { output += chunk; });
      const [code, signal] = await new Promise((resolve) => child.on('exit', (...how) => resolve(how)));
      let stopped = false;
      for (let tries = 0; !stopped && tries < 40; tries++) {
        const before = size(file);
        await pause(250);
        stopped = size(file) === before;
      }
      console.log(work, end, code, signal, 'worked:', size(file) > 0, 'stopped:', stopped, JSON.stringify(output));
    }
  }
  fs.rmSync(dir, { recursive: true });
}

if (!isMainThread) {
  const [work, file] = workerData;
  works[work](file);
} else if (process.argv.length > 2) {
  const [, , work, end, file] = process.argv;
  const worker = new Worker(__filename, { workerData: [work, file] });
  worker.on('exit', () => console.log('exit event'));
  const wait = setInterval(() => {
    if (size(file) === 0) return;
    clearInterval(wait);
    ends[end](worker);
  }, 5);
} else {
  main();
}
