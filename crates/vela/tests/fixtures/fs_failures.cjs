'use strict';
// What a sync fs call that fails throws, that the next one is not told of it, and what paths may be.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { pathToFileURL } = require('node:url');

const dir = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'vela-failures-'));
const file = path.join(dir, 'file');
const none = path.join(dir, 'none');
fs.writeFileSync(file, 'abcdef');

const shown = (text) => String(text).replaceAll(dir, 'DIR');
const attempt = (name, f) => {
  try {
    const value = f();
    console.log(name, 'gave', typeof value === 'object' && value !== null ? Object.prototype.toString.call(value) : shown(value));
  } catch (error) {
    const { errno, code, syscall, path, dest } = error;
    console.log(name, error.name, shown(error.message), errno, code, syscall, shown(path), shown(dest), Object.keys(error).sort().join());
  }
  // A failure is not told of twice.
  if (!fs.existsSync(file) || fs.statSync(file).size !== 6) console.log(name, 'left something behind');
};

for (const [name, ...args] of [
  ['accessSync'], ['openSync'], ['statSync'], ['lstatSync'], ['readFileSync'], ['readFileSync', 'utf8'], ['readdirSync'],
  ['readlinkSync'], ['realpathSync'], ['unlinkSync'], ['rmdirSync'], ['chmodSync', 0o600], ['chownSync', 1, 1],
  ['utimesSync', 1, 1], ['lutimesSync', 1, 1], ['truncateSync'], ['opendirSync'], ['statfsSync'],
]) {
  attempt(name, () => fs[name](none, ...args));
}
attempt('realpathSync.native', () => fs.realpathSync.native(none));
attempt('renameSync', () => fs.renameSync(none, file));
attempt('linkSync', () => fs.linkSync(none, path.join(dir, 'other')));
attempt('symlinkSync', () => fs.symlinkSync('target', file));
attempt('copyFileSync', () => fs.copyFileSync(none, file));
attempt('mkdirSync', () => fs.mkdirSync(file));
attempt('mkdirSync recursive', () => fs.mkdirSync(path.join(file, 'below'), { recursive: true }));
attempt('mkdtempSync', () => fs.mkdtempSync(path.join(none, 'x')));
attempt('writeFileSync', () => fs.writeFileSync(path.join(none, 'x'), 'text'));
attempt('readFileSync of a folder', () => fs.readFileSync(dir, 'utf8'));
attempt('readdirSync of a file', () => fs.readdirSync(file));
attempt('statSync quiet', () => fs.statSync(none, { throwIfNoEntry: false }));
attempt('statSync quiet below a file', () => fs.statSync(path.join(file, 'x'), { throwIfNoEntry: false }));
attempt('lstatSync quiet bigint', () => fs.lstatSync(none, { throwIfNoEntry: false, bigint: true }));
attempt('existsSync', () => fs.existsSync(none));

const fd = fs.openSync(file, 'r');
attempt('writeSync', () => fs.writeSync(fd, 'x'));
attempt('ftruncateSync', () => fs.ftruncateSync(fd, 1));
fs.closeSync(fd);
for (const [name, ...args] of [
  ['closeSync'], ['fstatSync'], ['readSync', Buffer.alloc(1)], ['readvSync', [Buffer.alloc(1)]], ['writevSync', [Buffer.alloc(1)]],
  ['fsyncSync'], ['fdatasyncSync'], ['fchmodSync', 0o600], ['futimesSync', 1, 1], ['readFileSync', 'utf8'],
]) {
  attempt(name + ' closed', () => fs[name](fd, ...args));
}

// The kinds of path, and what is none.
const wide = path.join(dir, 'ünï 文 \u{1f600}');
fs.writeFileSync(wide, 'w');
for (const [name, value] of Object.entries({
  string: file, wide, buffer: Buffer.from(file), bytes: new Uint8Array(Buffer.from(wide)), url: pathToFileURL(file),
  wideUrl: pathToFileURL(wide), like: { href: 'file:///x', protocol: 'file:' }, web: new URL('http://a/b'),
  nul: file + '\0', number: 5, none: undefined, object: {}, boxed: new String(file), array: [file],
})) {
  try {
    console.log(name, fs.existsSync(value), fs.statSync(value).size);
  } catch (error) {
    console.log(name, error.name, error.code, shown(error.message));
  }
}
// A string is asked for its properties as a string, not as an object of its characters.
const asked = [];
Object.defineProperty(String.prototype, 'href', { configurable: true, get() { 'use strict'; asked.push(typeof this); return undefined; } });
fs.existsSync(file);
delete String.prototype.href;
console.log(asked[0]);
Object.defineProperty(Object.prototype, 'errno', { configurable: true, value: 1 });
const read = [fs.statSync(file).size, fs.readFileSync(file, 'utf8')];
delete Object.prototype.errno;
console.log(...read);

// readSync and readvSync read into what they are given.
{
  const fd = fs.openSync(file, 'r');
  const a = Buffer.alloc(4), b = new Uint8Array(4);
  console.log(fs.readSync(fd, a, 1, 2, 0), a, fs.readvSync(fd, [a, b], 0), a, b, fs.readSync(fd, a, 0, 4, 100));
  fs.closeSync(fd);
}
fs.rmSync(dir, { recursive: true });
