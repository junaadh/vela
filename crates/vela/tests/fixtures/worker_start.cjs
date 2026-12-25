// What a program gives a worker is not where other processes, or those the worker starts, find it:
// its environment, its arguments, the temporary files.
const { execFileSync, spawnSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { Worker, isMainThread, parentPort, workerData, getEnvironmentData, setEnvironmentData } = require('node:worker_threads');

// Made of two parts, so that this file does not have them.
const secret = (name) => ['given', name].join('~');
const NAMES = ['data', 'environment', 'argument', 'variable', 'code'];
const found = (text) => NAMES.filter((name) => text.includes(secret(name)));

function filesUnder(dir) {
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const file = path.join(dir, entry.name);
    return entry.isDirectory() ? filesUnder(file) : [fs.readFileSync(file, 'latin1')];
  }).join('\n');
}

function look() {
  const report = {};
  const own = JSON.stringify(process.env);
  report.env = found(own);
  report.internal = Object.keys(process.env).filter((name) => /VELA|CHANNEL/.test(name));
  const child = execFileSync(process.execPath, ['-p', 'JSON.stringify(process.env)'], { encoding: 'utf8' });
  report.childEnv = found(child);
  report.childInternal = Object.keys(JSON.parse(child)).filter((name) => /VELA|CHANNEL/.test(name));
  // As any process of this user sees this one: its arguments and the environment it started with.
  report.system = found(execFileSync('/bin/ps', ['eww', '-o', 'command=', '-p', String(process.pid)], { encoding: 'utf8' }));
  report.files = found(filesUnder(process.env.TMPDIR));
  return report;
}
module.exports = look;

if (process.argv[2] === 'child') {
  setEnvironmentData(secret('environment'), { a: [1n, new Date(0)] });
  const run = (what, options) => new Promise((resolve) => {
    const worker = new Worker(what, options);
    const lines = [];
    worker.on('message', (message) => lines.push(message));
    worker.on('exit', (code) => {
      for (const line of lines) console.log(line);
      console.log('exit', code);
      resolve();
    });
  });
  (async () => {
    const given = { workerData: { [secret('data')]: new Uint8Array([1, 0, 2]) }, argv: [secret('argument'), 'a b', ''] };
    await run(__filename, { ...given, env: { ...process.env, GIVEN: secret('variable'), EMPTY: '' } });
    await run(__filename, given);
    const code = `
      const { parentPort, workerData } = require('worker_threads');
      const name = '${secret('code')}';
      parentPort.postMessage([name, workerData, process.argv.slice(1), require(${JSON.stringify(__filename)})()]);`;
    await run(code, { ...given, eval: true });
    const url = `data:text/javascript,import { parentPort } from 'node:worker_threads';
      parentPort.postMessage(['${secret('code')}', process.argv.slice(1), typeof process._eval]);`;
    await run(new URL(url), given);
    // More than a socket holds, to a worker whose parent waits for it at once.
    const large = 'x'.repeat(5e6);
    const flag = new Int32Array(new SharedArrayBuffer(4));
    const waited = new Worker(
      `const { workerData: { flag, large } } = require('worker_threads');
       Atomics.store(flag, 0, large.length); Atomics.notify(flag, 0);`,
      { eval: true, workerData: { flag, large } });
    console.log(Atomics.wait(flag, 0, 0, 20000), flag[0]);
    waited.on('exit', (code) => console.log('exit', code));
  })();
} else if (isMainThread) {
  // A temporary folder of its own, to look through.
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'worker-start-'));
  const { stdout, stderr, status } = spawnSync(process.execPath, [__filename, 'child'], { env: { ...process.env, TMPDIR: dir }, encoding: 'utf8' });
  console.log(stdout, stderr, status);
  console.log('left', fs.readdirSync(dir));
  fs.rmSync(dir, { recursive: true });
} else if (parentPort && workerData) {
  parentPort.postMessage([workerData, getEnvironmentData(secret('environment')), process.argv.slice(2), process.env.GIVEN, process.env.EMPTY, look()]);
}
