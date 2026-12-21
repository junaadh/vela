// Ported from Node.js v26.12.1, lib/repl.js (MIT: see crates/vela-node/LICENSE).
// The public module is the REPL implementation's exports.

import replExports, {
  start,
  writer,
  REPLServer,
  REPL_MODE_SLOPPY,
  REPL_MODE_STRICT,
  Recoverable,
  isValidSyntax,
} from 'node:internal/repl/server';

export default replExports;
export { replExports as 'module.exports' };
export {
  start,
  writer,
  REPLServer,
  REPL_MODE_SLOPPY,
  REPL_MODE_STRICT,
  Recoverable,
  isValidSyntax,
};
