// Ported from Node.js v26.12.1's undici, lib/zlib.js (MIT: see crates/vela-node/LICENSE). The streams are in
// `internal/zlib`. As in Node, the constants are only properties of the default export.


import zlib from 'node:internal/zlib';

export const {
  crc32,
  Deflate,
  Inflate,
  Gzip,
  Gunzip,
  DeflateRaw,
  InflateRaw,
  Unzip,
  BrotliCompress,
  BrotliDecompress,
  ZstdCompress,
  ZstdDecompress,
  deflate,
  deflateSync,
  gzip,
  gzipSync,
  deflateRaw,
  deflateRawSync,
  unzip,
  unzipSync,
  inflate,
  inflateSync,
  gunzip,
  gunzipSync,
  inflateRaw,
  inflateRawSync,
  brotliCompress,
  brotliCompressSync,
  brotliDecompress,
  brotliDecompressSync,
  zstdCompress,
  zstdCompressSync,
  zstdDecompress,
  zstdDecompressSync,
  createDeflate,
  createInflate,
  createDeflateRaw,
  createInflateRaw,
  createGzip,
  createGunzip,
  createUnzip,
  createBrotliCompress,
  createBrotliDecompress,
  createZstdCompress,
  createZstdDecompress,
  constants,
  codes,
} = zlib;
export type { CompressCallback, InputType, ZlibBase, ZlibOptions } from 'node:internal/zlib';
export default zlib;
export { zlib as 'module.exports' };
