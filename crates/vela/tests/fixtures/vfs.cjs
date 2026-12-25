// node:vfs under --experimental-vfs: a mounted file system through node:fs. The expected output is Node's.
const vfs = require('node:vfs');
const fs = require('node:fs');
const path = require('node:path');

console.log(Object.keys(vfs).join());
console.log(require('node:module').builtinModules.includes('node:vfs'), require('node:module').isBuiltin('vfs'));

const v = vfs.create();
v.mkdirSync('/dir/sub', { recursive: true });
v.writeFileSync('/dir/a.txt', 'alpha');
const root = v.mount();
const at = (p) => path.join(root, p);
const show = (e) => console.log(e.name, e.code, e.syscall, e.message.replaceAll(root, '<root>'));

console.log(fs.readFileSync(at('dir/a.txt'), 'utf8'), fs.existsSync(at('dir/a.txt')), fs.existsSync(at('nope')));
fs.appendFileSync(at('dir/a.txt'), ' beta');
fs.copyFileSync(at('dir/a.txt'), at('dir/b.txt'));
fs.renameSync(at('dir/b.txt'), at('dir/sub/c.txt'));
console.log(fs.readdirSync(at('dir')), fs.readdirSync(at('dir'), { recursive: true }));
console.log(fs.statSync(at('dir/a.txt')).size, fs.statSync(at('dir')).isDirectory());

const fd = fs.openSync(at('dir/a.txt'), 'r+');
const buffer = Buffer.alloc(5);
console.log(fs.readSync(fd, buffer, 0, 5, 6), JSON.stringify(String(buffer)));
console.log(fs.writeSync(fd, 'ALPHA', 0), fs.fstatSync(fd).size);
console.log(fs.readvSync(fd, [Buffer.alloc(2), Buffer.alloc(2)], 0));
fs.closeSync(fd);

const dir = fs.opendirSync(at('dir'));
for (let entry = dir.readSync(); entry !== null; entry = dir.readSync()) console.log(entry.name, entry.isFile());
dir.closeSync();

fs.symlinkSync('a.txt', at('dir/link'));
console.log(fs.readlinkSync(at('dir/link')), fs.realpathSync(at('dir/link')).replace(root, '<root>'));
try { fs.readFileSync(at('nope')); } catch (e) { show(e); }
try { fs.mkdirSync(at('dir')); } catch (e) { show(e); }
try { fs.rmdirSync(at('dir')); } catch (e) { show(e); }

async function main() {
  await new Promise((resolve) => fs.readFile(at('dir/a.txt'), 'utf8', (e, data) => resolve(console.log('cb', e, data))));
  await new Promise((resolve) => fs.readdir(at('dir'), (e, names) => resolve(console.log('cb', e, names))));
  await new Promise((resolve) => fs.stat(at('nope'), (e) => resolve(show(e))));
  await new Promise((resolve) => fs.opendir(at('dir/sub'), (e, d) => resolve(console.log('cb', e, d.readSync().name))));
  await new Promise((resolve) => fs.open(at('dir/a.txt'), 'r', (e, f) => {
    const target = Buffer.alloc(5);
    fs.read(f, target, 0, 5, 0, (error, n) => fs.close(f, () => resolve(console.log('cb', error, n, String(target)))));
  }));

  const handle = await fs.promises.open(at('dir/p.txt'), 'w+');
  console.log(handle.constructor.name, (await handle.write(Buffer.from('promised'), 0, 8, 0)).bytesWritten);
  const got = await handle.read(Buffer.alloc(8), 0, 8, 0);
  console.log(got.bytesRead, JSON.stringify(String(got.buffer)));
  await handle.close();
  await fs.promises.writeFile(at('dir/w.txt'), 'written');
  await fs.promises.appendFile(at('dir/w.txt'), '!');
  console.log(await fs.promises.readFile(at('dir/w.txt'), 'utf8'), await fs.promises.readdir(at('dir')));
  await fs.promises.rm(at('dir/sub'), { recursive: true });
  console.log(fs.existsSync(at('dir/sub')));

  const chunks = [];
  for await (const chunk of fs.createReadStream(at('dir/w.txt'), { encoding: 'utf8' })) chunks.push(chunk);
  console.log(chunks.join(''));
  await new Promise((resolve) => fs.createWriteStream(at('dir/s.txt')).end('streamed', resolve));
  console.log(fs.readFileSync(at('dir/s.txt'), 'utf8'));
  v.unmount();
  console.log(fs.existsSync(at('dir/a.txt')));

  const real = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'vfs-'));
  fs.writeFileSync(path.join(real, 'r.txt'), 'on disk');
  const disk = vfs.create(new vfs.RealFSProvider(real));
  console.log(disk.readFileSync('/r.txt', 'utf8'), disk.readdirSync('/'));
  try { disk.readFileSync('/../../etc/hosts'); } catch (e) { console.log(e.code); }
  fs.rmSync(real, { recursive: true });

  const zlib = require('node:zlib');
  const entry = await zlib.ZipEntry.create('z/in.txt', Buffer.from('zipped'));
  const parts = [];
  for await (const part of zlib.createZipArchive([entry])) parts.push(part);
  const zip = vfs.create(new vfs.ZipProvider(new zlib.ZipBuffer(Buffer.concat(parts))));
  console.log(zip.readFileSync('/z/in.txt', 'utf8'), zip.readdirSync('/'), zip.statSync('/z').isDirectory());
}
main();
