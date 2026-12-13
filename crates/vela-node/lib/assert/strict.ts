// Ported from Node.js v26.12.1, lib/assert/strict.js (MIT: see crates/vela-node/LICENSE).
// Vela's changes are ES module imports and exports in place of `require` and `module.exports`.

import assert from 'node:assert';

const strict = assert.strict;

// Vela: Node's ES module facade for a built-in, written out: `module.exports` as the
// default and `"module.exports"` export, and each of its properties by name.
export default strict;
export { strict as 'module.exports' };
export const {
  AssertionError,
  ok,
  fail,
  equal,
  notEqual,
  deepEqual,
  notDeepEqual,
  deepStrictEqual,
  notDeepStrictEqual,
  strictEqual,
  notStrictEqual,
  partialDeepStrictEqual,
  match,
  doesNotMatch,
  throws,
  rejects,
  doesNotThrow,
  doesNotReject,
  ifError,
  Assert,
} = strict;
export { strict };
