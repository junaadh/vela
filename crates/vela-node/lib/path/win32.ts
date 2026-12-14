import { win32 } from 'node:path';

export default win32;
export { win32 as 'module.exports' };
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
  posix,
} = win32;
export { win32 };
