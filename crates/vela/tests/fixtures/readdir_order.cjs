// Every kind of `readdir` gives the names in order of their bytes, as libuv sorts them.
const fs = require('fs'), os = require('os'), path = require('path');
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'vela-order-'));
const names = ['b', 'a', 'Z', '_x', '10', '9', 'é', 'e', '.hidden', 'a.b', 'a-b', 'aa', '日本', '~', 'z', 'B', 'c d'].filter((n, i, all) => all.findIndex((m) => m.toLowerCase() === n.toLowerCase()) === i);
for (let i = 0; i < 60; i++) names.push('n' + ((i * 37) % 60));
for (const n of names) fs.writeFileSync(path.join(dir, n), n);
for (const n of ['sub2', 'sub1', 'a-dir']) { fs.mkdirSync(path.join(dir, n)); for (const m of ['y', 'x', 'w']) fs.writeFileSync(path.join(dir, n, m), ''); }
(async () => {
  const list = (all) => all.map((e) => (typeof e === 'string' ? e : Buffer.isBuffer(e) ? e.toString() : path.relative(dir, path.join(e.parentPath, e.name)) + (e.isDirectory() ? '/' : ''))).join('|');
  console.log(list(fs.readdirSync(dir)));
  console.log(list(fs.readdirSync(dir, { withFileTypes: true })));
  console.log(list(fs.readdirSync(dir, 'buffer')));
  console.log(list(fs.readdirSync(dir, { recursive: true })));
  console.log(list(fs.readdirSync(dir, { recursive: true, withFileTypes: true })));
  console.log(list(await new Promise((r) => fs.readdir(dir, (e, all) => r(all)))));
  console.log(list(await new Promise((r) => fs.readdir(dir, { recursive: true }, (e, all) => r(all)))));
  console.log(list(await fs.promises.readdir(dir)));
  console.log(list(await fs.promises.readdir(dir, { withFileTypes: true })));
  console.log(list(await fs.promises.readdir(dir, { recursive: true })));
  const opened = []; for await (const e of await fs.promises.opendir(dir)) opened.push(e.name);
  console.log(opened.sort().join('|') === fs.readdirSync(dir).sort().join('|'));
  console.log(list(fs.globSync('**/{x,w,a*}', { cwd: dir }).sort()));
  fs.rmSync(dir, { recursive: true });
})();
