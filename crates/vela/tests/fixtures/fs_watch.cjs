'use strict';
// `fs.watch` and `fs.watchFile`, their options and what they throw.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'fs-watch-')));
process.chdir(root);
fs.mkdirSync('d/sub', { recursive: true });
// Nothing is written there: macOS also tells a watch of what happened just before it.
fs.mkdirSync('quiet');
fs.writeFileSync('f', 'one');

function fails(fn) {
  try {
    fn();
    console.log('no error');
  } catch (e) {
    console.log(e.name, e.code, e.message.replace(root, ''), e.syscall ?? '', (e.filename ?? '').replace(root, ''));
  }
}

for (const ignore of ['', [1], 1, [''], [{}]]) {
  fails(() => fs.watch('d', { ignore }));
  fails(() => fs.watch('d', { recursive: true, ignore }));
}
fails(() => fs.watch('missing'));
fails(() => fs.watch('missing', { recursive: true }));
fails(() => fs.watch('missing', { throwIfNoEntry: false }).close());
fails(() => fs.watchFile('f'));
fails(() => fs.watchFile('f', {}, 'bad'));

function polled() {
  return new Promise((done) => {
    let calls = 0;
    const watcher = fs.watchFile('later', { interval: 0 }, (curr, prev) => {
      console.log('stat', ++calls, curr.size, prev.size, curr.ino > 0, prev.ino > 0, curr.mtimeMs > 0);
      if (calls === 1) fs.writeFileSync('later', 'abc');
      else {
        fs.unwatchFile('later');
        done();
      }
    });
    watcher.on('stop', () => console.log('stopped'));
  });
}

async function watched(target, options, touch) {
  let timer;
  await new Promise((done) => {
    const watcher = fs.watch(target, options, (type, filename) => {
      if (String(filename) !== touch.name) return;
      clearInterval(timer);
      console.log('event', Buffer.isBuffer(filename), String(filename), ['rename', 'change'].includes(type));
      watcher.on('close', () => done(console.log('closed')));
      watcher.close();
      watcher.close();
    });
    timer = setInterval(() => fs.writeFileSync(touch.path, 'x'), 20);
  });
}

async function main() {
  await polled();
  await watched('d', {}, { name: 'a', path: 'd/a' });
  await watched('d', { encoding: 'buffer' }, { name: 'b', path: 'd/b' });
  await watched('d', { ignore: ['*.log', /skip/, (n) => n === 'no'] }, { name: 'e', path: 'd/e' });
  await watched('d', { recursive: true }, { name: 'sub/c', path: 'd/sub/c' });

  const abort = new AbortController();
  setTimeout(() => abort.abort(), 30);
  try {
    for await (const event of fs.promises.watch('quiet', { signal: abort.signal })) console.log(typeof event.eventType);
  } catch (e) {
    console.log(e.name, e.code);
  }
  await fs.promises.watch('d', { maxQueue: 'x' }).next().catch((e) => console.log(e.code));

  fs.watchFile('f', { persistent: false }, () => {});
  process.chdir(os.tmpdir());
  fs.rmSync(root, { recursive: true, force: true });
}
main();
