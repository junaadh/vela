// The working directory is gone: what process.cwd() throws, and that --require still works.
const fs = require('fs');
const path = require('path');
const { spawnSync } = require('child_process');
const dir = fs.mkdtempSync(path.join(require('os').tmpdir(), 'cwd-removed-'));
const first = path.join(dir, 'first.js');
fs.writeFileSync(first, "console.log('first', module.parent.paths, module.parent.id, module.parent.filename);");
const gone = path.join(dir, 'gone');
fs.mkdirSync(gone);
const before = process.cwd();
process.chdir(gone);
fs.rmdirSync(gone);
for (const f of [() => process.cwd(), () => path.resolve('a')]) {
  try {
    console.log(f());
  } catch (error) {
    console.log(error.name, error.message);
    console.log(Object.keys(error).join(), error.errno, error.code, error.syscall, error instanceof Error);
  }
}
const child = spawnSync(process.execPath, ['--require', first, '-e', "console.log('main')"], { encoding: 'utf8' });
console.log(child.status, child.stdout);
process.chdir(before);
console.log(process.cwd() === before);
fs.rmSync(dir, { recursive: true });
