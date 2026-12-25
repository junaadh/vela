// Details of node:fs that Node's own suite reads.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const root = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'vela-fs-details-'));
const at = (...names) => path.join(root, ...names);
fs.mkdirSync(at('a', 'b'), { recursive: true });
fs.writeFileSync(at('a', 'b', 'c'), 'c');

const entries = fs.readdirSync(Buffer.from(at('a')), { recursive: true, withFileTypes: true, encoding: 'buffer' });
for (const { name, parentPath } of entries) {
  console.log(Buffer.isBuffer(name), `${name}`, Buffer.isBuffer(parentPath), path.relative(root, `${parentPath}`));
}

const attempt = (name, run) => {
  try {
    run();
    console.log(name, 'done');
  } catch (error) {
    console.log(name, error.code, error.syscall);
  }
};
attempt('exclusive, no source', () => fs.copyFileSync(at('none'), at('a', 'b', 'c'), fs.constants.COPYFILE_EXCL));
attempt('exclusive, both', () => fs.copyFileSync(at('a', 'b', 'c'), at('a', 'b', 'c'), fs.constants.COPYFILE_EXCL));

const made = fs.mkdtempDisposableSync(at('made-'));
fs.mkdirSync(path.join(made.path, 'kept'));
fs.writeFileSync(path.join(made.path, 'kept', 'file'), '');
fs.chmodSync(path.join(made.path, 'kept'), 0o555);
if (process.getuid() !== 0) attempt('remove', () => made.remove());
fs.chmodSync(path.join(made.path, 'kept'), 0o755);
attempt('remove again', () => made.remove());
console.log(fs.existsSync(made.path));

fs.rmSync(root, { recursive: true });
