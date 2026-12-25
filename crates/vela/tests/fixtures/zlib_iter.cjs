// node:zlib/iter: the transforms, what they refuse, and how they stop.
'use strict';
const iter = require('zlib/iter');
const { bytes, bytesSync, from, fromSync, pull, pullSync, text, textSync } = require('stream/iter');
const zlib = require('zlib');
const { builtinModules, isBuiltin } = require('module');

const failure = async (run) => {
  try {
    return await run();
  } catch (error) {
    return error instanceof Error || error instanceof DOMException ? `${error.name} ${error.code} ${error.errno} ${error.message}` : error;
  }
};
const plain = 'the quick brown fox jumps over the lazy dog. '.repeat(9000);
const kinds = ['Gzip', 'Deflate', 'Brotli', 'Zstd'];
const classic = { Gzip: 'gunzipSync', Deflate: 'inflateSync', Brotli: 'brotliDecompressSync', Zstd: 'zstdDecompressSync' };

const sections = {
  async module() {
    console.log(Object.keys(iter).join());
    console.log(builtinModules.filter((id) => id.endsWith('/iter')), isBuiltin('zlib/iter'), isBuiltin('node:zlib/iter'));
    console.log(process.getBuiltinModule('zlib/iter') === iter, (await import('zlib/iter')).default === iter, iter === require('node:zlib/iter'));
  },
  async roundTrips() {
    for (const kind of kinds) {
      const [on, off] = [iter[`compress${kind}`], iter[`decompress${kind}`]];
      const [onSync, offSync] = [iter[`compress${kind}Sync`], iter[`decompress${kind}Sync`]];
      const packed = await bytes(pull(from([plain, 'end']), on()));
      console.log(kind, packed.length < plain.length / 10, zlib[classic[kind]](packed).toString() === `${plain}end`);
      console.log(await text(pull(from(packed), off())) === `${plain}end`, textSync(pullSync(fromSync(packed), offSync({ chunkSize: 100 }))) === `${plain}end`);
      const small = bytesSync(pullSync(fromSync(['a', 'b']), onSync({ chunkSize: 64 })));
      console.log(await text(pull(from(small), off())), await text(pull(from(['c', 'd']), on(), off(), on(), off())));
      console.log((await bytes(pull(from([]), on()))).length > 0, await text(pull(from([]), on(), off())) === '');
    }
  },
  async options() {
    const dictionary = Buffer.from('the quick brown fox');
    const packed = await bytes(pull(from(plain), iter.compressDeflate({ dictionary, level: 9, windowBits: 12, memLevel: 3, strategy: 2 })));
    console.log(await text(pull(from(packed), iter.decompressDeflate({ dictionary }))) === plain);
    console.log(await failure(() => text(pull(from(packed), iter.decompressDeflate()))));
    const { BROTLI_PARAM_QUALITY, ZSTD_c_checksumFlag } = zlib.constants;
    console.log(await text(pull(from('x'), iter.compressBrotli({ params: { [BROTLI_PARAM_QUALITY]: 1 } }), iter.decompressBrotli())));
    console.log(await text(pull(from('x'), iter.compressZstd({ params: { [ZSTD_c_checksumFlag]: true }, pledgedSrcSize: 1 }), iter.decompressZstd())));
    for (const options of [{ level: 10 }, { level: 'a' }, { chunkSize: 63 }, { chunkSize: NaN }, { windowBits: 7 }, { memLevel: 0 }, { strategy: 5 }, { dictionary: 'a' }]) {
      const { compressGzip, compressGzipSync } = iter;
      console.log(await failure(() => bytes(pull(from('x'), compressGzip(options))).then((all) => all.length > 0)));
      console.log(await failure(() => bytesSync(pullSync(fromSync('x'), compressGzipSync(options))).length > 0));
    }
    for (const params of [5, { a: 1 }, { 999: 1 }, { 1: 'a' }]) {
      console.log(await failure(() => bytes(pull(from('x'), iter.compressBrotli({ params })))));
      console.log(await failure(() => bytes(pull(from('x'), iter.compressZstd({ params })))));
    }
    console.log(await failure(() => iter.compressGzip(null)), await failure(() => iter.decompressZstdSync(5)));
  },
  async pledgedSizes() {
    for (const pledgedSrcSize of ['1', null, -1, 1.5, NaN, Infinity, 2 ** 53]) {
      console.log(await failure(() => bytes(pull(from('x'), iter.compressZstd({ pledgedSrcSize })))));
      console.log(await failure(() => zlib.createZstdCompress({ pledgedSrcSize })));
      console.log(await failure(() => zlib.zstdCompressSync('x', { pledgedSrcSize })));
    }
    console.log(await failure(() => bytes(pull(from('x'), iter.compressZstd({ pledgedSrcSize: 5 })))));
  },
  async failures() {
    for (const kind of kinds) {
      console.log(await failure(() => text(pull(from('not compressed'), iter[`decompress${kind}`]()))));
      console.log(await failure(() => textSync(pullSync(fromSync('not compressed'), iter[`decompress${kind}Sync`]()))));
    }
    const packed = zlib.gzipSync(plain);
    console.log(await failure(() => text(pull(from(packed.subarray(0, 100)), iter.decompressGzip()))));
    console.log(await text(pull(from(Buffer.concat([zlib.gzipSync('one '), zlib.gzipSync('two')])), iter.decompressGzip())));
    console.log(await failure(() => text(pull((async function* () { yield 'a'; throw 'from the source'; })(), iter.compressGzip()))));
  },
  async stops() {
    const closed = [];
    async function* endless() {
      try {
        for (;;) yield plain;
      } finally {
        closed.push('source');
      }
    }
    for await (const batch of pull(endless(), iter.compressGzip())) {
      closed.push(batch.length > 0);
      break;
    }
    const controller = new AbortController();
    const read = failure(() => bytes(pull(endless(), iter.compressBrotli(), { signal: controller.signal })));
    setImmediate(() => controller.abort('stop'));
    console.log(await read, closed);
    console.log(await failure(() => bytes(pull(from('a'), iter.compressGzip(), { signal: AbortSignal.abort() }))));
  },
};
(async () => {
  for (const name in sections) {
    console.log(`# ${name}`);
    await sections[name]();
  }
})();
