// What the library does after the program replaced the built-ins it could call by name.
'use strict';
const fs = require('fs'), path = require('path'), util = require('util'), events = require('events');
const crypto = require('crypto'), zlib = require('zlib'), stream = require('stream'), url = require('url'), qs = require('querystring');
const SO = process.stdout, W = SO.write;
process.chdir(fs.mkdtempSync(require('os').tmpdir() + '/vela-rg-'));
const out = (s) => apply(W, SO, [s + '\n']);
const G = globalThis, apply = Reflect.apply, names = Object.getOwnPropertyNames, desc = Object.getOwnPropertyDescriptor, def = Object.defineProperty;
const test = [
  ['require new', () => require('./replaced_globals/dep.js')], ['require cached', () => require('./replaced_globals/dep.js')], ['require json', () => require('./replaced_globals/dep.json')],
  ['require builtin', () => require('os')], ['require.resolve', () => require.resolve('./replaced_globals/dep2.js')], ['require esm', () => require('./replaced_globals/dep.mjs')],
  ['require missing', () => { try { require('./nope'); } catch (e) { if (e.code !== 'MODULE_NOT_FOUND') throw e; } }],
  ['env get', () => process.env.HOME], ['env set', () => { process.env.A = 1; delete process.env.A; 'A' in process.env; }],
  ['console.log', () => console.log({ a: [1, 'x', 2n], m: new Mp([[1, 2]]) }, '%s', 3)], ['console.error', () => console.error(new Er('boom').message)],
  ['util.format', () => util.format('%s %d %i %j %o', {}, 1, '2', [1], 'x')], ['inspect', () => util.inspect([1, { b: null }], { colors: true })],
  ['events', () => { const e = new events(); e.on('a', () => {}); e.once('a', () => {}); e.emit('a', 1); e.removeAllListeners(); }],
  ['buffer', () => { const b = Buffer.from('héllo'); b.toString('base64'); b.toString('hex'); b.slice(1).toString(); Buffer.concat([b, b]); Buffer.alloc(4).readUInt32LE(0); Buffer.byteLength('é'); b.indexOf('l'); b.equals(b); }],
  ['fs sync', () => { fs.writeFileSync('w.txt', 'x'); fs.readFileSync('w.txt', 'utf8'); fs.existsSync('w.txt'); fs.statSync('w.txt').isFile(); fs.readdirSync('.'); fs.mkdirSync('d1', { recursive: true }); fs.unlinkSync('w.txt'); fs.rmSync('d1', { recursive: true }); }],
  ['path', () => { path.join('a', 'b'); path.resolve('a'); path.relative('/a/b', '/a/c'); path.parse('/a/b.c'); path.normalize('a//b'); path.extname('a.b'); }],
  ['url', () => { new URL_('http://a/b?c=1').searchParams.get('c'); url.parse('http://a/b?c=1'); url.pathToFileURL('/a'); qs.parse('a=1&b=2'); qs.stringify({ a: [1, 2] }); }],
  ['crypto', () => { crypto.randomUUID(); crypto.createHash('sha256').update('x').digest('hex'); crypto.randomBytes(4); crypto.createHmac('sha1', 'k').update('x').digest(); }],
  ['zlib', () => zlib.gunzipSync(zlib.gzipSync('abc'))],
  ['cwd etc', () => { process.cwd(); process.hrtime(); process.hrtime.bigint(); process.memoryUsage(); process.uptime(); }],
  ['emitWarning', () => process.emitWarning('w')],
  ['decodeURIComponent path', () => require('module').createRequire(url.pathToFileURL(__filename).href)('./replaced_globals/dep.js')],
  ['nextTick', (done) => process.nextTick(done)], ['timeout', (done) => setTimeout(done, 1)], ['immediate', (done) => setImmediate(done)],
  ['interval', (done) => { const i = setInterval(() => { clearInterval(i); done(); }, 1); }],
  ['timers/promises', (done) => require('timers/promises').setTimeout(1).then(done)],
  ['microtask', (done) => queueMicrotask(done)],
  ['fs.readFile', (done) => fs.readFile(__filename, done)], ['fs.promises', (done) => fs.promises.readFile(__filename, 'utf8').then(() => fs.promises.stat(__filename)).then(() => done())],
  ['fs streams', (done) => { const w = fs.createWriteStream('s.txt'); w.end('abc', () => { fs.createReadStream('s.txt').on('data', () => {}).on('end', done); }); }],
  ['stream', (done) => { stream.pipeline(stream.Readable.from(['a']), new stream.PassThrough(), new stream.Writable({ write(c, e, cb) { cb(); } }), done); }],
  ['events.once', (done) => { const e = new events(); events.once(e, 'x').then(() => done()); e.emit('x'); }],
  ['import()', (done) => import('./replaced_globals/dep2.mjs').then(() => done())],
  ['stdout', (done) => process.stdout.write('', done)],
  ['abort', () => { const c = new AC(); c.signal.addEventListener('abort', () => {}); c.abort(); }],
];
const Mp = Map, Er = Error, JSON_ = JSON, URL_ = URL, AC = AbortController, P = process;
const failed = new Mp();
const where = (e) => { const lines = `${e && e.stack}`.split('\n'); return lines[0] + ' @ ' + (lines.find((l) => l.includes('node:') || l.includes('vela:')) || lines[1] || '').trim(); };
let current = '';
P.on('uncaughtException', (e) => { out('UNCAUGHT ' + current + ': ' + where(e)); step(); });
let at = 0, over = false;
function step() {
  if (at >= test.length) { over = true; out(current); out('END'); return P.reallyExit(0); }
  const [name, run] = test[at++];
  if (current) out(current);
  current = name;
  try {
    if (run.length === 0) { run(); apply(later, undefined, [step]); }
    else run((e) => { if (e) out('FAIL ' + name + ': ' + where(e)); apply(later, undefined, [step]); });
  } catch (e) { out('FAIL ' + name + ': ' + where(e)); apply(later, undefined, [step]); }
}
const later = setImmediate;
const guard = setTimeout;
guard(() => { out('HUNG at ' + current); P.reallyExit(1); }, 5000);
P.on('exit', () => { if (!over) out('EXIT at ' + current); });
const bad = (n) => function () { throw new Er('program ' + n); };
for (const n of ['String','Number','Boolean','Object','Array','Symbol','Map','Set','WeakMap','WeakSet','RegExp','Date','Function','Promise','TypeError','RangeError','Error','Uint8Array','ArrayBuffer','DataView','BigInt','Proxy','JSON','Math','Reflect','parseInt','parseFloat','isNaN','isFinite','encodeURIComponent','decodeURIComponent']) G[n] = bad(n);
for (const owner of [Object, Array, String, Number, JSON, Math, Reflect, Promise, Symbol, ArrayBuffer, Date, BigInt]) for (const n of names(owner)) { const d = desc(owner, n); if (typeof d.value === 'function' && d.configurable && n !== 'constructor') def(owner, n, { value: bad(owner.name + '.' + n), configurable: true, writable: true }); }
step();
