// Run with --expose-gc. What dies is made in functions of their own.
const addon = require('./buffers.node');
const { isMarkedAsUntransferable, MessageChannel } = require('worker_threads');
const log = (...values) => require('fs').writeSync(1, values.join(' ') + '\n');
const turn = () => new Promise((resolve) => setImmediate(resolve));
const apart = (make) => [1].map(() => { make(); })[1];
const collected = async () => { await turn(); gc(); await turn(); await turn(); };
const shown = (value) => require('util').inspect(value);
const tried = (what) => { try { return shown(what()); } catch (error) { return [error.constructor.name, error.name, error.code, error.message].join('|'); } };

const tests = {
  async memory() {
    const buffer = addon.externalBuffer(4, 'four bytes', 0);
    log(shown(buffer), Buffer.isBuffer(buffer), buffer.byteOffset, buffer.buffer.byteLength, buffer.toString('hex'));
    addon.poke(1, 200);
    buffer[2] = 77;
    log(buffer[1], addon.peek(2), addon.describe(buffer));
    const bytes = addon.externalArrayBuffer(16, 'sixteen bytes', 0);
    log(shown(bytes), addon.kinds(bytes), addon.describe(bytes));
    const doubles = new Float64Array(bytes);
    doubles[1] = 1.5;
    log(addon.peek(15), doubles[1], new DataView(bytes).getUint16(0));
    const odd = addon.externalArrayBuffer(16, 'an odd address', 3);
    const integers = new Uint32Array(odd);
    integers[1] = 0x01020304;
    log(shown(integers), addon.peek(4), new Float64Array(odd).length, integers.map((n) => n + 1).join(), integers.slice(1, 2).join());
    log(shown(addon.externalStatic()));
    log(shown(Buffer.concat([buffer, buffer])), buffer.equals(addon.externalBuffer(4, 'not equal', 0)), Buffer.from(buffer).toString('hex'));
  },
  async collects() {
    apart(() => { addon.externalBuffer(4, 'dropped buffer', 0); });
    await collected();
    apart(() => { addon.externalArrayBuffer(4, 'dropped array buffer', 0); });
    await collected();
    const box = {};
    apart(() => { box.view = new Uint8Array(addon.externalArrayBuffer(4, 'kept by its view', 0), 2); });
    await collected();
    apart(() => { log(shown(box.view)); box.view = null; });
    await collected();
    apart(() => { addon.externalShared(4, 'dropped shared'); });
    await collected();
    const nothing = addon.externalNothing('nothing');
    log(shown(nothing), nothing.buffer.detached, addon.kinds(nothing.buffer));
    await turn();
  },
  async moves() {
    const buffer = addon.externalBuffer(4, 'moved', 0);
    const bytes = buffer.buffer;
    log(isMarkedAsUntransferable(bytes), isMarkedAsUntransferable(buffer));
    log(tried(() => structuredClone(bytes, { transfer: [bytes] })));
    log(tried(() => new MessageChannel().port1.postMessage(bytes, [bytes])));
    log(shown(structuredClone(bytes)));
    const pool = Buffer.from('pooled').buffer;
    log(isMarkedAsUntransferable(pool), tried(() => structuredClone(pool, { transfer: [pool] }).byteLength));
    const moved = bytes.transfer();
    log(bytes.detached, buffer.length, shown(moved), isMarkedAsUntransferable(moved));
    addon.poke(0, 9);
    log(new Uint8Array(moved)[0]);
    await collected();
    log(shown(moved.transfer(2)), moved.detached);
    await turn();
    await turn();
  },
  async detaches() {
    const bytes = addon.externalArrayBuffer(8, 'detached', 0);
    const view = new Uint16Array(bytes, 2, 2);
    const data = new DataView(bytes, 4);
    log(addon.describe(view));
    log(addon.describe(data));
    log(addon.kinds(bytes), addon.detach(bytes), addon.kinds(bytes), bytes.byteLength, view.length);
    log(addon.describe(bytes));
    log(addon.describe(view));
    log(addon.describe(data));
    log('again', addon.detach(bytes));
    await turn();
    await turn();
    const own = new ArrayBuffer(4);
    log(addon.detach(own), own.detached, addon.kinds(new ArrayBuffer(0)));
    log(addon.detach(new SharedArrayBuffer(4)), addon.detach({}), addon.detach(new Uint8Array(2)), addon.detach(1));
    const memory = new WebAssembly.Memory({ initial: 1 });
    log(addon.detach(memory.buffer), memory.buffer.byteLength);
    log(tried(() => addon.typed(1, 1, own, 0)));
    log(tried(() => addon.view(0, own, 0)));
  },
  async shares() {
    const bytes = addon.shared(8);
    log(shown(bytes), bytes instanceof SharedArrayBuffer, Object.prototype.toString.call(bytes), addon.kinds(bytes), addon.describe(bytes));
    const view = new Int32Array(bytes);
    addon.poke(0, 5);
    log(Atomics.add(view, 0, 2), addon.peek(0), Atomics.notify(view, 0), Atomics.wait(view, 0, 0));
    const outside = addon.externalShared(8, 'shared of the addon');
    log(shown(outside), addon.kinds(outside), bytes.growable, outside.slice(6).byteLength);
    const clone = structuredClone(outside);
    new Uint8Array(clone)[0] = 99;
    log(addon.peek(0), shown(addon.typed(1, 2, outside, 6)), shown(addon.view(2, outside, 6).getUint8(1)), tried(() => addon.bufferOn(outside, 0, 1)));
    log(addon.kinds(new SharedArrayBuffer(1)), '|', addon.kinds(new ArrayBuffer(1)), '|', addon.kinds(new Uint8Array(1)), '|', addon.kinds(Buffer.alloc(1)), '|', addon.kinds(new DataView(new ArrayBuffer(1))), '|', addon.kinds({}), '|', addon.kinds(1));
    log(tried(() => Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, 'byteLength').get.call(bytes)));
  },
  async views() {
    const bytes = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8, 9]).buffer;
    for (let type = 0; type < 12; type++) log(type, tried(() => addon.typed(type, 1, bytes, 0).constructor.name));
    log(tried(() => addon.typed(5, 1, bytes, 2)));
    log(tried(() => addon.typed(5, 3, bytes, 0)));
    log(tried(() => addon.typed(1, 10, bytes, 0)));
    log(tried(() => addon.typed(1, 0, bytes, 10)));
    log(tried(() => addon.typed(20, 0, bytes, 0)));
    log(tried(() => addon.typed(1, 0, {}, 0)));
    log(tried(() => addon.view(9, bytes, 1)));
    log(tried(() => addon.view(8, bytes, 1)));
    log(tried(() => addon.view(8, new Uint8Array(1), 1)));
    log(tried(() => addon.bufferOn(bytes, 1, 3)));
    log(tried(() => addon.bufferOn(bytes, 8, 3)));
    log(tried(() => addon.bufferOn({}, 8, 3)));
    log(addon.describe({}));
    log(addon.describe(Buffer.from([7, 8, 9]).subarray(1)).replace(/ \d+ 8 1,/, ' offset 8 1,'));
    const view = new Uint16Array(bytes, 2, 1);
    Object.defineProperty(view, 'buffer', { value: 1 });
    Object.defineProperty(view, 'length', { value: 1000 });
    log(addon.describe(view));
    log(shown(addon.plain(3)), tried(() => addon.functions(3)));
  },
  async end() {
    addon.addHook();
    globalThis.kept = [addon.externalBuffer(4, 'kept one', 0), addon.externalShared(4, 'kept shared'), addon.externalBuffer(4, 'kept two', 0)];
    process.on('exit', () => log('exit'));
  },
};
(async () => { for (const name in tests) { log('-- ' + name); await tests[name](); await turn(); } })();
