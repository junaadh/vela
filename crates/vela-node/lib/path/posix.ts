import { posix } from 'node:path';

export default posix;
export { posix as 'module.exports' };
export const {
  resolve,
  normalize,
  isAbsolute,
  join,
  relative,
  toNamespacedPath,
  dirname,
  basename,
  extname,
  format,
  parse,
  matchesGlob,
  sep,
  delimiter,
  win32,
} = posix;
export { posix };
