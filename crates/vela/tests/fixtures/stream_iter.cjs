// node:stream/iter: sources, transforms, writers, sharing, and classic streams.
'use strict';
const iter = require('stream/iter');
const {
  array, arrayBufferSync, broadcast, Broadcast, bytes, dumpSync, duplex, from, fromReadable, fromSync, fromWritable,
  merge, ondrain, pipeTo, pipeToSync, pull, pullSync, push, share, Share, shareSync, tap, text, textSync,
  toReadable, toReadableSync, toStreamable, toWritable,
} = iter;
const { Readable, Writable } = require('stream');
const { builtinModules, isBuiltin } = require('module');

const upper = (chunks) => chunks && chunks.map((chunk) => new TextEncoder().encode(new TextDecoder().decode(chunk).toUpperCase()));
const failure = async (run) => {
  try {
    return await run();
  } catch (error) {
    return error instanceof Error || error instanceof DOMException ? `${error.name} ${error.code} ${error.message}` : error;
  }
};
const sizes = async (source) => {
  const out = [];
  for await (const batch of source) out.push(batch.map((chunk) => chunk.length));
  return JSON.stringify(out);
};

const sections = {
  async module() {
    console.log(Object.keys(iter).join());
    console.log(Object.isFrozen(iter.Stream), Object.keys(iter.Stream).length, iter === require('node:stream/iter'));
    console.log(builtinModules.filter((id) => id === 'stream/iter'), isBuiltin('stream/iter'), isBuiltin('node:stream/iter'));
    console.log(process.getBuiltinModule('stream/iter') === iter, (await import('stream/iter')).default === iter);
  },
  async sources() {
    async function* later() {
      yield 'a';
      yield [new Uint8Array(2), 'bcd'];
      yield Promise.resolve('é');
      yield { [toStreamable]: () => 'streamable' };
    }
    console.log(await sizes(from(later())));
    console.log(await sizes(from(new Array(300).fill(new Uint8Array(1)))).then((all) => all.length));
    console.log(textSync(fromSync(['x', ['y', new Uint16Array([0x7a7a])]])), arrayBufferSync('four'));
    for (const value of [null, 5, {}, Promise.resolve('p')]) {
      console.log(await failure(() => fromSync(value)), '|', await failure(() => from(value)));
    }
    console.log(await failure(() => text(from([1]))));
  },
  async transforms() {
    const rot = { transform: async function* (source, { signal }) {
      for await (const batch of source) yield batch === null ? `end ${signal.aborted}` : batch;
    } };
    console.log(await text(pull(['a', 'b'], upper, rot)));
    console.log(textSync(pullSync(['a', 'b'], upper, (chunks) => (chunks === null ? 'flushed' : chunks))));
    console.log(await failure(() => pull('a', upper, 5, upper)), await failure(() => pullSync('a', {})));
    console.log(await failure(() => text(pull('a', () => 5))));
    const seen = [];
    await text(pull(['q', 'r'], tap((chunks) => { seen.push(chunks && chunks.length); })));
    console.log(seen);
    console.log(await failure(() => text(pull('a', upper, { signal: AbortSignal.abort('why') }))));
  },
  async push() {
    const { writer, readable } = push({ budget: 4 });
    console.log(writer.canWrite, writer.writeSync('12345'), writer.canWrite, writer.writeSync('6'));
    const pending = writer.write('7');
    console.log(await failure(() => writer.write('8')));
    const drained = ondrain(writer);
    const iterator = readable[Symbol.asyncIterator]();
    console.log((await iterator.next()).value.length, await pending, await drained, writer.canWrite);
    console.log(writer.endSync(), (await iterator.next()).value.length, (await iterator.next()).done, writer.endSync(), writer.canWrite);
    for (const backpressure of ['drop-oldest', 'drop-newest']) {
      const dropping = push({ budget: 2, backpressure });
      for (const chunk of ['aa', 'bb', 'cc']) dropping.writer.writeSync(chunk);
      dropping.writer.end();
      console.log(backpressure, await text(dropping.readable));
    }
    const failing = push();
    failing.writer.fail(new RangeError('broken'));
    console.log(await failure(() => text(failing.readable)), await failure(() => failing.writer.write('x')));
    console.log(await failure(() => push({ backpressure: 'none' })), await failure(() => push({ budget: 0 })));
  },
  async consumers() {
    console.log(await bytes(['ab', 'c']), (await array(['a', 'b'])).length);
    console.log(await failure(() => bytes(['ab', 'c'], { limit: 2 })), await failure(() => dumpSync('abc', { limit: 1 })));
    console.log(await failure(() => text('x', { encoding: 'nope' })), await failure(() => text([new Uint8Array([255])])));
    console.log(await text(new Uint8Array([104, 0, 105, 0]), { encoding: 'utf-16le' }));
    async function* slow(name, ms) {
      for (let i = 0; i < 2; i++) {
        await new Promise((resolve) => setTimeout(resolve, ms));
        yield name + i;
      }
    }
    console.log(await text(merge(slow('a', 5), slow('b', 60))), await failure(() => text(merge(slow('a', 1), (async function* () { throw 'thrown'; })()))));
  },
  async pipes() {
    const got = [];
    const writer = {
      write(chunk) { got.push(`write ${chunk.length}`); },
      writev(chunks) { got.push(`writev ${chunks.length}`); },
      async end() { got.push('end'); },
      fail(reason) { got.push(`fail ${reason}`); },
    };
    console.log(await pipeTo(['abc', ['d', 'e']], upper, writer), got.splice(0));
    console.log(await pipeTo('abc', writer, { preventClose: true }), got.splice(0));
    console.log(await failure(() => pipeTo((async function* () { yield 'a'; throw 'reason'; })(), writer)), got.splice(0));
    const sync = { writeSync(chunk) { got.push(chunk.length); return chunk.length < 3; }, endSync: () => 0 };
    console.log(pipeToSync(['a', 'bb'], sync), await failure(() => pipeToSync('ccc', sync)), got.splice(0));
    console.log(await failure(() => pipeTo('a')), await failure(() => pipeTo('a', {})));
  },
  async many() {
    const { writer, broadcast: channel } = broadcast({ budget: 8 });
    const readers = [text(channel.push()), text(channel.push(upper))];
    console.log(channel.consumerCount);
    await writer.write('one ');
    await writer.writev(['two', ' three']);
    console.log(await writer.end(), await Promise.all(readers), channel.consumerCount);
    console.log(await text(Broadcast.from(['x', 'y']).broadcast.push()));
    const cancelled = broadcast();
    const waiting = text(cancelled.broadcast.push());
    cancelled.broadcast.cancel('gone');
    console.log(await failure(() => waiting), cancelled.writer.writeSync('late'));
    const shared = share(['s1 ', 's2']);
    console.log(await Promise.all([text(shared.pull()), text(shared.pull(upper))]), await text(Share.from(['u']).pull()));
    const both = shareSync(['t1 ', 't2']);
    const [first, second] = [both.pull(), both.pull()];
    console.log(textSync(first), textSync(second), await failure(() => shareSync('a', { backpressure: 'unbounded' })));
  },
  async duplex() {
    const [client, server] = duplex();
    const serving = (async () => {
      for await (const batch of server.readable) await server.writer.writev(upper(batch));
      await server.close();
    })();
    await client.writer.write('ping');
    client.writer.endSync();
    console.log(await text(client.readable), await serving, await client.close());
  },
  async classic() {
    console.log(await text(fromReadable(Readable.from(['a', { toString: () => 'b' }.toString()]))));
    console.log(await text(Readable.from([Buffer.from('via '), Buffer.from('from')])));
    const seen = [];
    const slow = new Writable({ highWaterMark: 2, write(chunk, encoding, callback) { seen.push(chunk.toString()); setImmediate(callback); } });
    const writer = fromWritable(slow, { backpressure: 'unbounded' });
    console.log(writer === fromWritable(slow, { backpressure: 'unbounded' }), writer.canWrite, writer.writeSync('never'));
    await writer.write('abc');
    await writer.writev(['d', 'e']);
    console.log(await writer.end(), seen);
    console.log(await toReadable(from(['r1', 'r2'])).setEncoding('utf8').toArray(), await toReadableSync(fromSync(['s1', 's2'])).setEncoding('utf8').toArray());
    const { writer: end, readable } = push();
    const classic = toWritable(end);
    classic.write('through ');
    classic.end('a Writable');
    console.log(await text(readable));
    console.log(await failure(() => toReadable((async function* () { throw 5; })()).toArray()), await failure(() => toReadable((async function* () { throw 0; })()).toArray()));
    console.log(await failure(() => fromWritable({})), await failure(() => fromReadable({})), await failure(() => toWritable({})), await failure(() => toReadable('a')));
    console.log(await failure(() => fromWritable(new Writable({ objectMode: true }))), await failure(() => fromWritable(new Writable(), { backpressure: 'drop-oldest' })));
  },
};
(async () => {
  for (const name in sections) {
    console.log(`# ${name}`);
    await sections[name]();
  }
})();
