'use strict';
// `fs.Dir` reads its folder through a handle, as Node's does.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'fs-dir-'));
process.chdir(root);
fs.mkdirSync('a/b/c', { recursive: true });
for (const name of ['a/1', 'a/b/2', 'a/b/c/3']) fs.writeFileSync(name, '');

function fails(fn) {
  try {
    fn();
    console.log('no error');
  } catch (e) {
    console.log(e.name, e.code, e.message.replace(root, ''), e.syscall ?? '', e.path ?? '');
  }
}

fs.opendir('missing', (e) => console.log(e.message, e.syscall, e.path));
fails(() => new fs.Dir());
fails(() => fs.opendir('a'));
fails(() => fs.opendir('a', {}));
fails(() => fs.opendirSync('missing'));
fails(() => fs.opendirSync('a/1'));
fails(() => fs.opendirSync('a', { bufferSize: 0 }));
fails(() => fs.opendirSync(1));

const show = (entry) => entry && `${entry.parentPath}/${entry.name}:${entry.isDirectory()}`;

const dir = fs.opendirSync('a', { bufferSize: 1 });
console.log(dir.path, show(dir.readSync()));
fs.writeFileSync('a/z', '');
const rest = [];
for (let entry; (entry = dir.readSync()) !== null;) rest.push(show(entry));
console.log(rest.sort(), dir.readSync());
dir.closeSync();
fails(() => dir.readSync());
fails(() => dir.closeSync());
fails(() => dir.read(() => {}));
dir.read().catch((e) => console.log('read after close', e.code));
dir.close((e) => console.log('closed again', e.code));
dir.close().catch((e) => console.log('closed promise', e.code));

async function main() {
  const all = [];
  for await (const entry of await fs.promises.opendir('a', { recursive: true })) all.push(show(entry));
  console.log(all.sort());
  console.log(fs.opendirSync('a', { recursive: true, encoding: 'buffer' }).readSync().name.length);

  const two = await fs.promises.opendir('a');
  const first = two.read();
  fails(() => two.readSync());
  fails(() => two.closeSync());
  console.log(typeof (await first).name);
  await two.close();

  fs.opendir('a', (error, three) => {
    let sync = true;
    three.read((e, entry) => {
      console.log('read', e, typeof entry.name, sync);
      three.close((closed) => {
        console.log('closed', closed);
        process.chdir(os.tmpdir());
        fs.rmSync(root, { recursive: true, force: true });
      });
    });
    sync = false;
  });
}
main();
