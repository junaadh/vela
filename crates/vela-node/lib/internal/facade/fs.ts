// What an ES module may import from `node:fs` by name beyond its own exports: members it
// loads only when asked for (see `builtin_facade` in vela-front). Node's facade reads all.
import builtin from 'node:fs';

export * from 'node:fs';
export { default } from 'node:fs';
export const {
  Dir,
  FileReadStream,
  FileWriteStream,
  ReadStream,
  WriteStream,
  _toUnixTimestamp,
  opendir,
  opendirSync,
} = builtin;
