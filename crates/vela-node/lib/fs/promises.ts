// Ported from Node.js v26.12.1, lib/fs/promises.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types and ES module imports and exports.

import { exports as fsPromises } from 'node:internal/fs/promises';

export default fsPromises;
export { fsPromises as 'module.exports' };
export const {
  access,
  copyFile,
  cp,
  glob,
  open,
  opendir,
  rename,
  truncate,
  rm,
  rmdir,
  mkdir,
  readdir,
  readlink,
  symlink,
  lstat,
  stat,
  statfs,
  link,
  unlink,
  chmod,
  lchmod,
  lchown,
  chown,
  utimes,
  lutimes,
  realpath,
  mkdtemp,
  mkdtempDisposable,
  writeFile,
  appendFile,
  readFile,
  watch,
  constants,
} = fsPromises;
