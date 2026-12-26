// readFile, by callback and by promise, of every kind of file: what it gives, its Buffer, its errors and
// the resources async_hooks see.
const fs = require('fs');
const os = require('os');
const path = require('path');
const { execFileSync } = require('child_process');
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'read-file-job-'));
const at = (name) => path.join(dir, name);
const sizes = { empty: 0, one: 1, text: 1000, page: 65536, chunk: 512 * 1024, more: 512 * 1024 + 1, large: 1500000 };
for (const name in sizes) fs.writeFileSync(at(name), Buffer.alloc(sizes[name], 'ab\u{e9}c'));
fs.writeFileSync(at('secret'), 'x', { mode: 0 });
execFileSync('mkfifo', [at('fifo')]);
const sum = (b) => { let n = b.length; for (let i = 0; i < b.length; i++) n = (n * 31 + b[i]) >>> 0; return n; };
const told = (value) => typeof value === 'string' ? ['string', value.length, sum(Buffer.from(value))] :
  [value.constructor.name, value.length, sum(value), value.byteOffset, value.buffer.byteLength === value.length];
const failed = (e) => [e.name, e.code, e.errno, e.syscall, e.message.replaceAll(dir, 'DIR'), e.path === undefined ? 'no path' : path.relative(dir, e.path),
  Object.keys(e).join()];
const byCallback = (...args) => new Promise((done) => fs.readFile(...args, (e, value) => done(e ? failed(e) : told(value))));
const byPromise = (...args) => fs.promises.readFile(...args).then(told, failed);
(async () => {
  for (const read of [byCallback, byPromise]) {
    console.log(read.name);
    for (const name in sizes) {
      console.log(name, await read(at(name)));
      console.log(name, await read(at(name), 'utf8'), await read(at(name), { encoding: 'latin1' }));
    }
    for (const name of ['none', 'secret', '', 'one/x']) console.log(name, await read(at(name)));
    console.log('null device', await read('/dev/null'), await read(Buffer.from(at('text')), 'hex'));
    console.log('written', await read(at('made-' + read.name), { flag: 'w+' }), await read(at('one'), { flag: 'wx' }));
    const [piped] = await Promise.all([read(at('fifo')), fs.promises.writeFile(at('fifo'), Buffer.alloc(150000, 'xyz'))]);
    console.log('fifo', piped);
    const abort = new AbortController();
    const aborted = read(at('text'), { signal: abort.signal });
    abort.abort();
    console.log('aborted', await aborted);
  }
  const before = fs.readdirSync('/dev/fd').length;
  for (let i = 0; i < 50; i++) await byPromise(at(['text', 'none', 'large', ''][i % 4]));
  console.log('descriptors left', fs.readdirSync('/dev/fd').length - before);
  const seen = [];
  const hook = require('async_hooks').createHook({ init(id, type) { if (type !== 'PROMISE') seen.push(type); } }).enable();
  await byCallback(at('text'));
  hook.disable();
  console.log(seen.join());
  fs.rmSync(dir, { recursive: true });
})();
