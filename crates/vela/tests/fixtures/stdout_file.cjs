'use strict';
// `process.stdout` sent to a file is a `stream.Writable`, and the console keeps its order with it.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const stream = require('node:stream');
const { spawnSync } = require('node:child_process');

function child() {
  console.log('before the stream');
  console.log('formatted', 1, { a: 2 });
  const out = process.stdout;
  console.log(out instanceof stream.Writable, out.readable, out.writable, out.fd, out.writableLength);
  out.write('by write\n', () => console.log('written'));
  out.cork();
  out.write('corked\n');
  console.log('behind the cork');
  out.uncork();
  const write = out.write;
  out.write = function(text) {
    return write.call(this, `replaced: ${text}`);
  };
  console.log('through the replacement');
  out.write = write;
  console.log('direct again');
  console.log(out.write('short\n'), out.write('é'.repeat(5000).length + '\n'), out.write('x'.repeat(70000) + '\n'), out.writableNeedDrain);
  out.once('drain', () => console.log('drained'));
  stream.Readable.from(['piped\n']).on('end', () => process.nextTick(() => {
    console.log('after the pipe', out.writableEnded);
    out.on('close', () => console.error('closed'));
    out.on('finish', () => console.error('finished'));
    out.end('last\n');
  })).pipe(out, { end: false });
}

function parent() {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'stdout-file-'));
  const file = path.join(root, 'out');
  const fd = fs.openSync(file, 'w');
  const ran = spawnSync(process.execPath, [__filename, 'child'], { stdio: ['ignore', fd, 'pipe'], encoding: 'utf8' });
  fs.closeSync(fd);
  console.log(fs.readFileSync(file, 'utf8'));
  console.log(ran.status, ran.stderr);
  fs.rmSync(root, { recursive: true, force: true });
}

if (process.argv[2] === 'child') child();
else parent();
