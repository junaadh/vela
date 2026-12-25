// node:zlib's limits and the errors of node_zlib.cc, against Node.
const buffer = require('buffer');
const kept = buffer.kMaxLength;
buffer.kMaxLength = 64;
const zlib = require('zlib');
buffer.kMaxLength = kept;

function caught(label, run) {
  try {
    run();
    console.log(label, 'ok');
  } catch (e) {
    console.log(label, e.name, e.code, e.message);
  }
}

const large = Buffer.from('H4sIAAAAAAAAA0tMHFgAAIw2K/GAAAAA', 'base64');
caught('large', () => zlib.gunzipSync(large));
zlib.gunzip(large, (e) => console.log('large async', e.name, e.code));

const spoofed = new Uint8Array(1).fill(0x41);
Object.defineProperty(spoofed, 'length', { get: () => 5000 });
Object.defineProperty(spoofed, 'byteLength', { get: () => 5000 });
for (const name of ['deflateSync', 'gunzipSync', 'brotliCompressSync', 'zstdDecompressSync']) {
  caught(name, () => zlib[name](spoofed));
}
const deflate = zlib.createDeflate();
deflate._outOffset = deflate._chunkSize + 1;
caught('out', () => deflate._processChunk(Buffer.alloc(1), zlib.constants.Z_FINISH));

caught('brotli', () => zlib.createBrotliCompress({ params: { [zlib.constants.BROTLI_PARAM_DISABLE_LITERAL_CONTEXT_MODELING]: 42 } }));
for (const pledgedSrcSize of ['1', null, NaN, 1.9, -1, 5]) {
  caught(`pledged ${String(pledgedSrcSize)}`, () => zlib.createZstdCompress({ pledgedSrcSize }));
}
