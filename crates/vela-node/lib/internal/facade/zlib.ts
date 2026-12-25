// What an ES module may import from `node:zlib` by name beyond its own exports: the ZIP archive
// API, loaded only when asked for (see `builtin_facade` in vela-front). Node's facade reads all.
import builtin from 'node:zlib';

export * from 'node:zlib';
export { default } from 'node:zlib';
export const {
  ZipEntry,
  ZipFile,
  ZipBuffer,
  createZipArchive,
  createZipArchiveSync,
  zipFiles,
  getMaxZipContentSize,
  setMaxZipContentSize,
} = builtin;
