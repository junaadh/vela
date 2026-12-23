// Descriptors as the standard streams of a child, what `stdio` refuses, and what a program that
// did not start leaves. child_stdio.txt is what Node 26 prints.
'use strict';
const { fork, spawn, spawnSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'vela-stdio-'));
process.on('exit', () => fs.rmSync(dir, { recursive: true }));
const at = (name) => path.join(dir, name);
const read = (name) => JSON.stringify(fs.readFileSync(at(name), 'utf8'));
const shell = (script, stdio) => {
  const { status, output, error } = spawnSync('/bin/sh', ['-c', script], { stdio });
  console.log(status, output?.map((part) => part && String(part)), error?.message);
};

const log = fs.openSync(at('log'), 'w');
shell('echo one; echo two >&2', ['ignore', log, log]);
console.log(read('log'));
shell('cat', [fs.openSync(at('log')), 'pipe', 'pipe']);
shell('echo to the first', ['ignore', 1, 'pipe']);
shell('echo swapped >&2', ['ignore', 'pipe', 1]);
shell('echo piped', ['ignore', -1, null]);
shell('true', ['ignore', 9999, 'pipe']);

for (const stdio of ['foo', 5, ['ipc'], ['ipc', 'ipc'], [{ foo: 1 }], [() => {}]]) {
  for (const start of [spawn, spawnSync]) {
    try {
      const child = start('true', { stdio });
      console.log(start.name, 'started', typeof child.pid);
    } catch (error) {
      console.log(start.name, error.name, error.code, error.message);
    }
  }
}

for (const [file, options] of [['/no/such', {}], ['/no/such', { encoding: 'utf8' }], ['sleep', { timeout: 50 }]]) {
  const result = spawnSync(file, ['5'], options);
  console.log(Object.keys(result).join(), result.output, result.stdout, result.status, result.signal);
  console.log(result.error.message, Object.entries(result.error));
}
try {
  spawn('true', { stdio: ['ignore', 9999, 'pipe'] });
} catch (error) {
  console.log(error.message, Object.entries(error));
}
const missing = spawn('/no/such', ['a']);
missing.on('error', (error) => console.log(error.message, Object.entries(error)));
missing.on('exit', () => console.log('never'));

const stream = fs.createWriteStream(at('stream'));
try {
  spawn('true', { stdio: ['ignore', stream, stream] });
} catch (error) {
  console.log('not open yet', error.code);
}
const next = (emitter, event) => new Promise((done) => emitter.on(event, (...args) => done(args)));
Promise.all([next(missing, 'close'), next(stream, 'open')]).then(([ended]) => {
  console.log('closed', ended);
  const child = spawn('/bin/sh', ['-c', 'echo out; echo err >&2'], { stdio: ['ignore', stream, stream] });
  console.log(child.stdin, child.stdout, child.stderr);
  child.on('close', (code) => {
    console.log(code, read('stream'));
    fs.writeFileSync(at('kid.cjs'), `
      console.log('from the child');
      process.on('message', () => { console.log('answered'); process.disconnect(); });
      process.send('ready');
    `);
    const shared = fs.openSync(at('kid'), 'w');
    const kid = fork(at('kid.cjs'), { stdio: ['ignore', shared, shared, 'ipc'] });
    fs.closeSync(shared);
    console.log(kid.stdout, kid.stderr);
    kid.on('message', (message) => kid.send(message));
    kid.on('close', (end) => console.log(end, read('kid')));
  });
});
