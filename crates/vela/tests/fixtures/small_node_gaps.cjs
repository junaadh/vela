// Small differences from Node that its own tests found.
const util = require('util');
const assert = require('assert');
const { Readable, Writable } = require('stream');
const { text, blob } = require('stream/consumers');
const say = (n, f) => { try { console.log(n, util.inspect(f(), { depth: 1 })); } catch (e) { console.log(n, e.name, e.code, e.message); } };

// Code points of a joined emoji take their own columns, as Node counts them.
console.table([['\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f466}', '\u{1f600}'], ['e\u{301}', '\u{3042}']]);

say('decoder hidden', () => util.inspect(new TextDecoder('utf-8', { ignoreBOM: true }), { showHidden: true }));
for (const name of ['encoding', 'fatal', 'ignoreBOM']) {
  say(name, () => Object.getOwnPropertyDescriptor(TextDecoder.prototype, name).get.call({}));
}
say('decode', () => TextDecoder.prototype.decode.call(new TextEncoder()));
say('encode', () => TextEncoder.prototype.encode.call({}));
say('headers', () => Headers.prototype.get.call(null, 'a'));
say('headers 1', () => Headers.prototype.has.call(1, 'a'));

const trapped = new Proxy([1, 2, 3], { ownKeys() { return []; } });
say('proxy keys', () => assert.deepStrictEqual(trapped, [1, 2, 3]));
say('proxy same', () => assert.deepStrictEqual(new Proxy([1, 2], {}), [1, 2]));

// A direct eval of expressions sees the scope it is in.
(() => {
  let q = 1;
  say('eval typeof', () => eval('typeof assert'));
  say('eval two', () => eval('q = 5;\nq + 1'));
  say('eval update', () => [eval('q++'), q, eval('q > 5 ? [q, `${q}!`] : null')]);
  say('eval call', () => eval('assert.ok(true);\nassert.strictEqual(q, 6)'));
})();

new Writable({ objectMode: true, write(chunk, encoding, cb) { console.log(chunk, encoding); cb(); } }).write({ a: 1 });
text(Readable.from([{ a: 1 }])).catch((e) => console.log(e.code))
  .then(() => text(Readable.from([Buffer.from([0xe2, 0x82]), Buffer.from([0xac]), 'x']))).then(console.log)
  .then(() => blob(Readable.from(['ab', Buffer.from('c')]))).then((b) => b.text()).then(console.log);
