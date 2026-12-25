'use strict';
// What `fs.watch` tells of each change on macOS: of one file, which is watched itself, of a
// directory, and with more watches than a pool has threads.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'fs-watch-events-')));
const wait = (ms) => new Promise((done) => setTimeout(done, ms));
const log = [];
const note = (type, name) => log.push(type + ' ' + name);

/** Makes a change, and prints what is told of it, or that nothing is. */
async function told(what, change, silent = false) {
  log.length = 0;
  change();
  for (let i = 0; i < 500 && log.length === 0 && !silent; i++) await wait(10);
  await wait(silent ? 100 : 30);
  console.log(what + ':', log.join(', ') || 'nothing');
}

async function oneFile() {
  const file = path.join(root, 'file');
  fs.writeFileSync(file, 'abc');
  const watcher = fs.watch(file, note);
  await told('written right after the watch began', () => fs.writeFileSync(file, 'q'), true);
  const fd = fs.openSync(file, 'r+');
  await told('same size', () => fs.writeSync(fd, 'z'));
  await told('longer', () => fs.writeSync(fd, 'zzz'));
  await told('shorter', () => fs.ftruncateSync(fd, 1));
  await told('twice at once', () => { fs.writeSync(fd, '12'); fs.writeSync(fd, '34'); });
  fs.closeSync(fd);
  await told('mode', () => fs.chmodSync(file, 0o600));
  await told('renamed', () => fs.renameSync(file, file + '2'));
  await told('written under its new name', () => fs.writeFileSync(file + '2', 'x'));
  await told('another file under the old name', () => fs.writeFileSync(file, 'y'), true);
  watcher.close();
  await told('closed', () => fs.writeFileSync(file + '2', 'yy'), true);

  let calls = 0;
  const own = fs.watch(file, () => { if (calls++ < 20) fs.writeFileSync(file, 'own' + calls); });
  await wait(50);
  await told('written by its own listener', () => fs.writeFileSync(file, 'go'), true);
  console.log(calls);
  own.close();

  fs.symlinkSync('file', path.join(root, 'link'));
  const link = fs.watch(path.join(root, 'link'), note);
  await wait(50);
  await told('through a link', () => fs.writeFileSync(file, '1'));
  link.close();
  for (const [name, make] of [['locked', fs.writeFileSync], ['shut', fs.mkdirSync]]) {
    const locked = path.join(root, name);
    make(locked, name === 'locked' ? '' : undefined);
    fs.chmodSync(locked, 0);
    try { fs.watch(locked).close(); console.log('watched'); } catch (e) { console.log(name, e.code, e.syscall); }
    fs.chmodSync(locked, 0o700);
  }
}

/** The different events of the files made as `name` with a number, in a watch of `dir`. */
async function kinds(dir, options, name) {
  const seen = new Set();
  const watcher = fs.watch(dir, options, (type, found) => { if (found.startsWith(name)) seen.add(type); });
  for (let i = 0; i < 500 && seen.size === 0; i++) {
    // A new one each time: macOS may tell of a file that was made before as made or as changed.
    fs.writeFileSync(path.join(dir, name + i), 'x');
    await wait(20);
  }
  await wait(100);
  watcher.close();
  console.log(name, [...seen].join());
}

async function main() {
  await oneFile();
  const dir = path.join(root, 'dir');
  fs.mkdirSync(path.join(dir, 'sub'), { recursive: true });
  await kinds(dir, {}, 'new');
  await kinds(dir, { recursive: true }, path.join('sub', 'new'));

  const many = [];
  for (let i = 0; i < 80; i++) {
    fs.mkdirSync(path.join(root, 'many' + i));
    many.push(fs.watch(path.join(root, 'many' + i), () => {}));
  }
  await kinds(path.join(root, 'many79'), {}, 'last');
  for (const watcher of many) watcher.close();
  fs.rmSync(root, { recursive: true, force: true });
}
main();
