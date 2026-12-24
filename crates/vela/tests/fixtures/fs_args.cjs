'use strict';
// What `node:fs` checks of `access` and `copyFile`, recursive `readdir` with an encoding, and the
// call a write names when it fails.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'fs-args-'));
process.chdir(root);
fs.writeFileSync('file', 'x');

const said = (e) => `${e.name} ${e.code} ${e.message}`;
const show = (label, run) => {
  try {
    run();
    console.log(label, 'ok');
  } catch (e) {
    console.log(label, said(e));
  }
};

async function main() {
  for (const mode of ['r', {}, true, 2n, -1, -1.5, -0.5, 1.5, 7.9, 8, 2 ** 32 + 1, NaN, Infinity, null, undefined, 4]) {
    const name = String(mode);
    show(`access ${name}`, () => fs.accessSync('file', mode));
    fs.rmSync('copy', { force: true });
    show(`copy ${name}`, () => fs.copyFileSync('file', 'copy', mode));
    show(`access callback ${name}`, () => fs.access('file', mode, () => {}));
    await fs.promises.access('file', mode).then(() => console.log('promise ok'), (e) => console.log('promise', said(e)));
  }

  fs.mkdirSync('tree/a/b', { recursive: true });
  fs.writeFileSync('tree/a/b/c', '');
  for (const encoding of ['utf8', 'buffer', 'hex', 'base64']) {
    const options = { recursive: true, encoding };
    console.log(encoding, fs.readdirSync('tree', options));
    console.log(encoding, await fs.promises.readdir('tree', options));
    console.log(encoding, await new Promise((done) => fs.readdir('tree', options, (error, names) => done(names))));
  }
  for (const entry of fs.readdirSync('tree', { recursive: true, encoding: 'buffer', withFileTypes: true })) {
    console.log(entry.name, String(entry.parentPath), Buffer.isBuffer(entry.parentPath));
  }

  const write = "try { require('node:fs').writeFileSync('big', 'x'.repeat(65536)); } catch (e) { console.log(e.message); }";
  const child = spawnSync('/bin/sh', ['-c', `ulimit -f 1 && "$0" -e "$1"`, process.execPath, write], { encoding: 'utf8' });
  console.log(child.stdout.trim());
  show('missing', () => { try { fs.writeFileSync('none/file', 'x'); } catch (e) { e.message = e.message.replace(root, ''); throw e; } });
  process.chdir(os.tmpdir());
  fs.rmSync(root, { recursive: true, force: true });
}

main();
