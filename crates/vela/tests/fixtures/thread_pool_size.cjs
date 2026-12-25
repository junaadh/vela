'use strict';
// Files, names and ciphers share libuv's few threads, and a program sees it by what ends first.
const { spawnSync } = require('node:child_process');
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const slow = (done) => crypto.pbkdf2('secret', 'salt', 300_000, 32, 'sha512', done);

function order(ciphers) {
  const ended = [];
  const end = (name) => () => {
    ended.push(name);
    if (ended.length === ciphers + 1) console.log(ended.indexOf('stat') === 0 ? 'the file was first' : 'the file waited');
  };
  for (let i = 0; i < ciphers; i++) slow(end('cipher'));
  fs.stat(__filename, end('stat'));
}

const [, , mode] = process.argv;
if (mode === 'order') {
  order(Number(process.argv[3]));
} else if (mode === 'set') {
  process.env.UV_THREADPOOL_SIZE = process.argv[4];
  order(Number(process.argv[3]));
} else if (mode === 'watch') {
  // What waits for a change holds none of them.
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'vela-pool-'));
  const watchers = Array.from({ length: 6 }, () => fs.watch(dir, () => {}));
  fs.readFile(__filename, 'utf8', (error, text) => {
    console.log(error, text.length > 0);
    for (const watcher of watchers) watcher.close();
    fs.rmdirSync(dir);
  });
} else {
  const run = (args, size) => {
    const env = { ...process.env };
    delete env.UV_THREADPOOL_SIZE;
    if (size !== undefined) env.UV_THREADPOOL_SIZE = size;
    const { stdout, stderr } = spawnSync(process.execPath, [__filename, ...args], { env, encoding: 'utf8' });
    console.log(args.join(' '), size, stdout.trim(), stderr);
  };
  run(['order', '3']);
  run(['order', '4']);
  run(['order', '4'], '5');
  run(['order', '1'], '1');
  run(['order', '1'], '0');
  run(['order', '1'], 'many');
  run(['set', '1', '1']);
  run(['set', '4', '8']);
  run(['watch']);
}
