'use strict';
// What `fs.rmSync` fails with, and what it leaves, when something cannot be removed.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'fs-rm-'));
process.chdir(root);

function removes(name, files, target, [folder, mode]) {
  for (const file of files) {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, '');
  }
  fs.chmodSync(folder, mode);
  try {
    fs.rmSync(target, { recursive: true, force: true });
    console.log(name, 'removed');
  } catch (e) {
    console.log(name, e.code, e.syscall, e.path, e.message);
  }
  fs.chmodSync(folder, 0o755);
  console.log(fs.readdirSync('.', { recursive: true }).sort());
  fs.rmSync(target.split('/')[0], { recursive: true, force: true });
}

removes('read-only folder', ['a/f'], 'a', ['a', 0o555]);
removes('read-only below', ['b/c/f', 'b/z'], 'b', ['b/c', 0o555]);
removes('unreadable below', ['d/e/f'], 'd', ['d/e', 0o000]);
removes('read-only parent', ['j/f'], 'j/f', ['j', 0o555]);

process.chdir(os.tmpdir());
fs.rmSync(root, { recursive: true, force: true });
