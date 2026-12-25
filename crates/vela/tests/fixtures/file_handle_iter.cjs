// FileHandle's pull(), pullSync() and writer().
'use strict';
const fs = require('fs');
const { open } = require('fs/promises');
const { join } = require('path');
const { bytes, pipeTo, pipeToSync, text, textSync } = require('stream/iter');

const dir = fs.mkdtempSync(join(require('os').tmpdir(), 'vela-iter-'));
const path = join(dir, 'file');
const failure = async (run) => {
  try {
    return await run();
  } catch (error) {
    return error instanceof Error || error instanceof DOMException ? `${error.name} ${error.code} ${error.syscall} ${error.message}` : error;
  }
};
const upper = (chunks) => chunks && chunks.map((chunk) => Buffer.from(Buffer.from(chunk).toString().toUpperCase()));
const sizes = (batches) => batches.map((batch) => batch.map((chunk) => chunk.length).join('+')).join();

const sections = {
  async shape() {
    const handle = await open(path, 'w+');
    const { prototype } = handle.constructor;
    for (const name of ['pull', 'pullSync', 'writer']) {
      const { value, ...rest } = Object.getOwnPropertyDescriptor(prototype, name);
      console.log(value.name, value.length, JSON.stringify(rest));
    }
    const writer = handle.writer();
    console.log(Object.keys(writer).join(), Object.getPrototypeOf(writer));
    writer.fail();
    await handle.close();
  },
  async pull() {
    fs.writeFileSync(path, 'abcdefghij');
    const handle = await open(path);
    console.log(await text(handle.pull({ start: 0 })), await text(handle.pull(upper, { start: 2, limit: 5 })));
    console.log(sizes(await Array.fromAsync(handle.pull({ start: 0, chunkSize: 4 }))), sizes([...handle.pullSync({ start: 1, chunkSize: 4, limit: 6 })]));
    console.log(await text(handle.pull({ limit: 3 })), textSync(handle.pullSync(upper, { limit: 3 })), await text(handle.pull()), await text(handle.pull()));
    for (const options of [{ start: -1 }, { start: -2 }, { start: 1.5 }, { limit: 0 }, { chunkSize: 0 }, { autoClose: 1 }, { signal: 1 }, 5]) {
      console.log(await failure(() => typeof handle.pull(options)), '|', await failure(() => typeof handle.pullSync(options)));
    }
    const controller = new AbortController();
    const seen = [];
    console.log(await failure(async () => {
      for await (const [chunk] of handle.pull({ start: 0, chunkSize: 3, signal: controller.signal })) {
        seen.push(chunk.toString());
        controller.abort('stop');
      }
    }), seen);
    console.log(await text(handle.pull({ start: 0, autoClose: true })), handle.fd, await failure(() => handle.pull()));
  },
  async locks() {
    const handle = await open(path);
    const unread = handle.pull({ start: 0 });
    const one = handle.pull({ start: 0, chunkSize: 2 })[Symbol.asyncIterator]();
    await one.next();
    for (const method of ['pull', 'pullSync', 'writer']) console.log(await failure(() => handle[method]()));
    console.log(await failure(() => text(unread)));
    await one.return();
    const two = handle.pullSync({ start: 0, chunkSize: 2 })[Symbol.iterator]();
    two.next();
    console.log(await failure(() => textSync(handle.pullSync())), two.return(), two.next());
    console.log(await text(unread));
    const closing = handle.close();
    for (const method of ['pull', 'pullSync', 'writer']) console.log(await failure(() => handle[method]()));
    await closing;
    console.log(await failure(() => text(unread)));
  },
  async writer() {
    let handle = await open(path, 'w+');
    let writer = handle.writer();
    const writes = [writer.write('one '), writer.writev(['two ', Buffer.from('three ')]), writer.write('four ')];
    console.log(writer.writeSync('no'), writer.endSync());
    console.log(await Promise.all(writes), writer.writeSync('five '), writer.writevSync(['six ', 'seven']), await writer.end(), await writer.end(), writer.endSync());
    console.log(await failure(() => writer.write('a')), writer.writeSync('a'));
    console.log(fs.readFileSync(path, 'utf8'));
    writer = handle.writer({ start: 4, limit: 6, chunkSize: 4 });
    console.log(writer.writeSync('TWO'), writer.writeSync('-----'), await failure(() => writer.write('-----')), await writer.write('...'), writer.writeSync('!'), writer.endSync());
    console.log(fs.readFileSync(path, 'utf8'));
    for (const options of [{ start: -2 }, { limit: 0 }, { chunkSize: 0 }, { autoClose: 1 }, null]) console.log(await failure(() => typeof handle.writer(options)));
    writer = handle.writer({ autoClose: true });
    const end = writer.end();
    console.log(await failure(() => writer.write('a')), writer.writeSync('a'), await end, handle.fd);

    handle = await open(path, 'w');
    writer = handle.writer({ autoClose: true });
    const written = failure(() => writer.write('a'));
    writer.fail(new Error('given up'));
    console.log(await written, await failure(() => writer.write('b')), await failure(() => writer.end()), writer.endSync());

    handle = await open(path, 'r');
    writer = handle.writer();
    console.log(writer.writeSync('a'), writer.writevSync(['a', 'b']), await failure(() => writer.write('a')), await failure(() => writer.writev(['a', 'b'])));
    await writer.end();
    writer = handle.writer();
    console.log(await failure(() => writer.write('a', { signal: AbortSignal.abort('early') })), await failure(() => writer.write(5)), await failure(() => writer.writev('a')));
    await writer[Symbol.asyncDispose]();
    handle.writer()[Symbol.dispose]();
    await handle.close();
  },
  async pipes() {
    const big = Buffer.alloc(300_000, 'xyz');
    fs.writeFileSync(path, big);
    const copy = join(dir, 'copy');
    let [from, to] = await Promise.all([open(path), open(copy, 'w')]);
    console.log(await pipeTo(from.pull({ autoClose: true }), to.writer({ autoClose: true })), from.fd, to.fd, fs.readFileSync(copy).equals(big));
    [from, to] = await Promise.all([open(path), open(copy, 'w+')]);
    console.log(pipeToSync(from.pullSync({ autoClose: true }), to.writer()), from.fd, (await bytes(to.pull({ start: 0 }))).length);
    await to.close();
  },
};
(async () => {
  for (const name in sections) {
    console.log(`# ${name}`);
    await sections[name]();
  }
  fs.rmSync(dir, { recursive: true });
})();
