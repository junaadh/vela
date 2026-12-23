// node:zlib as streams. Deflate's bytes are the library's own choice, so what is shown of
// them is what they inflate to; brotli's and zstd's are compared.
const zlib = require('node:zlib');
const { constants: c } = zlib;
const { once } = require('node:events');
const { createHash } = require('node:crypto');

const attempt = (f) => { try { return f(); } catch (e) { return [e.constructor.name, e.name, e.code, e.errno, e.message]; } };
const sum = (b) => b.length + ' ' + createHash('sha1').update(b).digest('hex').slice(0, 12);
const words = Array.from({ length: 4000 }, (_, i) => (i * i % 977).toString(36) + (i % 7 ? ' ' : '\n')).join('');
const big = Buffer.from(words.repeat(20));
const tick = () => new Promise(setImmediate);

(async () => {
  console.log(Object.keys(zlib).filter((k) => !/zip(file|entry|buffer|archive|content)/i.test(k)).join(' '));
  console.log(JSON.stringify(zlib.constants), Object.isFrozen(zlib.codes), JSON.stringify(zlib.codes));
  console.log(zlib.Deflate.name, zlib.Deflate.length, Object.getPrototypeOf(zlib.Deflate).name, zlib.deflate.name, zlib.deflate.length, zlib.deflateSync.name, zlib.createGzip.name,
    Object.getOwnPropertyNames(Object.getPrototypeOf(Object.getPrototypeOf(zlib.Gzip.prototype))).join(' '));

  // Every kind, whole, in both ways, and by a stream of small writes.
  const pairs = [['Deflate', 'Inflate'], ['Gzip', 'Gunzip'], ['Gzip', 'Unzip'], ['Deflate', 'Unzip'], ['DeflateRaw', 'InflateRaw'], ['BrotliCompress', 'BrotliDecompress'], ['ZstdCompress', 'ZstdDecompress']];
  const lower = (s) => s[0].toLowerCase() + s.slice(1);
  for (const [pack, unpack] of pairs) {
    const packed = zlib[lower(pack) + 'Sync'](big);
    const plain = zlib[lower(unpack) + 'Sync'](packed);
    const later = await new Promise((done) => zlib[lower(pack)](words, (e, r) => zlib[lower(unpack)](r, (e2, r2) => done([e, e2, r2.toString() === words]))));
    console.log(pack, unpack, plain.equals(big), later, /Brotli|Zstd/.test(pack) ? sum(packed) : packed.length < big.length / 3);
    const stream = zlib['create' + pack]({ chunkSize: 100 });
    const back = zlib['create' + unpack]();
    const chunks = [];
    stream.pipe(back).on('data', (d) => chunks.push(d));
    for (let i = 0; i < 3000; i += 7) stream.write(big.subarray(i, i + 7));
    stream.end();
    await once(back, 'end');
    console.log(Buffer.concat(chunks).equals(big.subarray(0, 3003)), stream.bytesWritten, back.bytesWritten > 0, stream._handle, stream._closed);
  }

  // What was flushed can be read before the end.
  for (const [pack, unpack] of pairs) {
    const stream = zlib['create' + pack]();
    const back = zlib['create' + unpack]();
    stream.on('data', (d) => back.write(d));
    const got = [];
    back.on('data', (d) => got.push(d.toString()));
    for (const word of ['one', 'two', 'three']) {
      stream.write(word);
      await new Promise((done) => stream.flush(done));
      while (got.join('') !== ['one', 'onetwo', 'onetwothree'][['one', 'two', 'three'].indexOf(word)]) await tick();
      console.log(pack, unpack, got.length);
    }
    stream.close();
    back.close();
    await Promise.all([once(stream, 'close'), once(back, 'close')]);
  }

  // Order of what a program sees.
  const order = [];
  const deflate = zlib.createDeflate();
  for (const name of ['data', 'end', 'finish', 'close', 'drain', 'readable'].slice(0, 5)) deflate.on(name, () => order.push(name));
  deflate.write('a', () => order.push('wrote a'));
  deflate.flush(() => order.push('flushed'));
  deflate.write('b', () => order.push('wrote b'));
  deflate.end('c', () => order.push('ended'));
  await once(deflate, 'close');
  console.log(order.join(', '));
  await new Promise((done) => deflate.flush(done));

  // Options.
  const dictionary = Buffer.from('the quick brown fox jumps over the lazy dog');
  const text = 'the lazy dog jumps over the quick brown fox';
  for (const [pack, unpack] of pairs.filter((p) => p[0] !== 'Gzip')) {
    const packed = zlib[lower(pack) + 'Sync'](text, { dictionary });
    console.log(pack, packed.length < zlib[lower(pack) + 'Sync'](text).length, zlib[lower(unpack) + 'Sync'](packed, { dictionary }).toString(),
      /Brotli|Zstd/.test(pack) ? packed.toString('hex') : '', attempt(() => zlib[lower(unpack) + 'Sync'](packed).toString().length), attempt(() => zlib[lower(unpack) + 'Sync'](packed, { dictionary: Buffer.from('other') }).toString().length));
  }
  for (const level of [0, 1, 6, 9]) console.log('level', level, zlib.inflateSync(zlib.deflateSync(big, { level, memLevel: 9, windowBits: 12, strategy: c.Z_FILTERED })).equals(big));
  console.log(zlib.deflateSync(big, { level: 0 }).length > big.length, zlib.deflateSync(big, { strategy: c.Z_HUFFMAN_ONLY }).length > zlib.deflateSync(big).length * 2);
  for (const level of [-5, 1, 3, 12, 19]) console.log('zstd', level, sum(zlib.zstdCompressSync(big, { params: { [c.ZSTD_c_compressionLevel]: level, [c.ZSTD_c_checksumFlag]: 1 } })));
  for (const quality of [0, 1, 4, 5, 9, 11]) console.log('brotli', quality, sum(zlib.brotliCompressSync(words, { params: { [c.BROTLI_PARAM_QUALITY]: quality, [c.BROTLI_PARAM_LGWIN]: 18, [c.BROTLI_PARAM_MODE]: c.BROTLI_MODE_TEXT } })));
  const info = zlib.deflateSync('abc', { info: true });
  console.log(Object.keys(info), info.engine.constructor.name, info.engine.bytesWritten, info.engine._handle);

  // params() and reset().
  const changing = zlib.createDeflate({ level: 0 });
  const parts = [];
  changing.on('data', (d) => parts.push(d));
  changing.write(big.subarray(0, 40000));
  await new Promise((done) => changing.params(9, c.Z_DEFAULT_STRATEGY, done));
  const before = Buffer.concat(parts).length;
  changing.end(big.subarray(0, 40000));
  await once(changing, 'end');
  const all = Buffer.concat(parts);
  console.log(before > 40000, all.length - before < 20000, zlib.inflateSync(all).length, changing._level);
  const again = zlib.createDeflateRaw();
  again.write('abc');
  await new Promise((done) => again.flush(done));
  console.log(again.reset(), attempt(() => again.params(10, 0)), attempt(() => again.params(1, 9)));
  again.close();
  const gzip = zlib.createGzip();
  gzip.on('error', (e) => console.log(e.code, e.errno, e.message));
  gzip.write('abc');
  await new Promise((done) => gzip.flush(done));
  gzip.reset();

  // Members after each other, and what is not one.
  const [one, two] = ['one ', 'two'].map((s) => zlib.gzipSync(s));
  console.log(zlib.gunzipSync(Buffer.concat([one, two])).toString(), zlib.gunzipSync(Buffer.concat([one, Buffer.alloc(9)])).toString(),
    attempt(() => zlib.gunzipSync(Buffer.concat([one, Buffer.from([1, 2, 3])]))), attempt(() => zlib.gunzipSync(Buffer.concat([one, two]), { rejectGarbageAfterEnd: true })),
    attempt(() => zlib.inflateSync(Buffer.concat([zlib.deflateSync('x'), Buffer.from('rest')])).toString()));
  const [a, b] = ['one ', 'two'].map((s) => zlib.zstdCompressSync(s));
  console.log(zlib.zstdDecompressSync(Buffer.concat([a, b])).toString(), zlib.zstdDecompressSync(Buffer.concat([a, Buffer.from('rest')])).toString(),
    attempt(() => zlib.zstdDecompressSync(Buffer.concat([a, Buffer.from('rest')]), { rejectGarbageAfterEnd: true })));
  const unzip = zlib.createUnzip();
  const bytes = [];
  unzip.on('data', (d) => bytes.push(d));
  for (const byte of Buffer.concat([one, two])) unzip.write(Buffer.from([byte]));
  unzip.end();
  await once(unzip, 'end');
  console.log(Buffer.concat(bytes).toString());

  // Errors.
  for (const [pack, unpack] of pairs) {
    const packed = zlib[lower(pack) + 'Sync'](words);
    const bad = Buffer.from(packed);
    bad.fill(0xff, 20, 60);
    console.log(unpack, attempt(() => zlib[lower(unpack) + 'Sync'](packed.subarray(0, 50))), attempt(() => zlib[lower(unpack) + 'Sync']('nonsense, plainly')));
    if (!/Brotli/.test(pack)) console.log(attempt(() => zlib[lower(unpack) + 'Sync'](bad)).slice(0, 4));
    console.log(await new Promise((done) => zlib[lower(unpack)](packed.subarray(0, 50), (e, r) => done([e.code, e.errno, e.message, r]))),
      zlib[lower(unpack) + 'Sync'](packed.subarray(0, 50), { finishFlush: /Brotli|Zstd/.test(pack) ? 1 : c.Z_SYNC_FLUSH }).length >= 0,
      attempt(() => zlib[lower(unpack) + 'Sync'](packed, { maxOutputLength: 100 })));
  }
  for (const f of [
    () => zlib.deflateSync(5), () => zlib.deflateSync(), () => zlib.deflate(5, () => {}), () => zlib.deflate('a'), () => zlib.createDeflate({ level: 10 }), () => zlib.createDeflate({ level: 'x' }), () => zlib.createDeflate({ level: Infinity }),
    () => zlib.createDeflate({ chunkSize: 1 }), () => zlib.createDeflate({ chunkSize: Infinity }), () => zlib.createGzip({ windowBits: 8 }), () => zlib.createDeflate({ memLevel: 0 }), () => zlib.createDeflate({ strategy: 5 }),
    () => zlib.createDeflate({ flush: 9 }), () => zlib.createDeflate({ dictionary: 5 }), () => zlib.createDeflate({ rejectGarbageAfterEnd: 1 }), () => zlib.createDeflate({ maxOutputLength: 0 }), () => zlib.createBrotliCompress({ params: { 99: 1 } }),
    () => zlib.createBrotliCompress({ params: { 1: 'x' } }), () => zlib.createBrotliCompress({ flush: 4 }), () => zlib.createZstdCompress({ params: { 9999: 1 } }), () => zlib.createZstdCompress({ params: { 101: 99 } }), () => zlib.createZstdDecompress({ params: { 5: 5 } }),
    () => zlib.zstdCompressSync('abc', { pledgedSrcSize: 5 }).length, () => zlib.ZstdCompress(), () => zlib.crc32(), () => zlib.crc32('a', -1), () => zlib.createDeflate().flush(9), () => zlib.deflateRawSync('x', { windowBits: 8 }).length]) console.log(attempt(f));
  console.log(await new Promise((done) => { const z = zlib.createZstdCompress({ pledgedSrcSize: 5 }); z.on('error', (e) => done([e.code, e.message])); z.resume(); z.write('ab'); z.end('c'); }));
  console.log(zlib.crc32('hello'), zlib.crc32(Buffer.from('lo'), zlib.crc32('hel')), zlib.crc32(new Uint16Array([1, 2])), zlib.crc32(''));
  for (const input of [null, undefined, new Uint16Array([1, 2]), new DataView(new ArrayBuffer(3)), new Uint8Array([7]).buffer, '\u{e9}']) {
    console.log(await new Promise((done) => zlib.gzip(input, (e, r) => done(zlib.gunzipSync(r)))), attempt(() => zlib.gunzipSync(zlib.gzipSync(input))));
  }

  // What packages reach for: a synchronous _processChunk on a stream, writeSync.
  const inner = zlib.createInflate({ finishFlush: c.Z_SYNC_FLUSH });
  const { _handle: handle } = inner;
  handle.close = () => {};
  const packedWords = zlib.deflateSync(words);
  console.log(inner._processChunk(packedWords, c.Z_SYNC_FLUSH).toString() === words);
  const direct = zlib.createInflate();
  direct._handle.writeSync(c.Z_FINISH, packedWords, 0, packedWords.length, direct._outBuffer, 0, 1000);
  console.log([...direct._writeState].map((n) => n > 0), direct._outBuffer.subarray(0, 1000).toString() === words.slice(0, 1000));

  // Slow readers get no more than they take, and a destroyed stream ends quietly.
  const slow = zlib.createInflate({ highWaterMark: 1000, chunkSize: 1000 });
  slow.end(zlib.deflateSync(big));
  await once(slow, 'readable');
  await new Promise((done) => setTimeout(done, 20));
  console.log(slow.readableLength);
  let total = 0;
  for await (const chunk of slow) total += chunk.length;
  console.log(total === big.length);
  const gone = zlib.createGzip();
  gone.write(big);
  gone.destroy();
  await once(gone, 'close');
  console.log(gone.destroyed, gone._handle);
  process.on('uncaughtException', (e) => console.log('uncaught', e.message));
  zlib.deflate('x', () => { throw new Error('from the callback'); });
  process.on('warning', (w) => console.log(w.name, w.code, w.message));
  zlib.Inflate();
})();
