// Ported from Node.js v26.12.1, lib/internal/assert.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and host functions where Node calls into C++.

import { codes } from 'node:internal/errors';

function lazyError(): new (message?: string) => Error {
  return codes.ERR_INTERNAL_ASSERTION;
}

interface Assert {
  (value: unknown, message?: string): asserts value;
  fail(message?: string): never;
}

const assert: Assert = function assert(value: unknown, message?: string): asserts value {
  if (!value) {
    const ERR_INTERNAL_ASSERTION = lazyError();
    throw new ERR_INTERNAL_ASSERTION(message);
  }
} as Assert;

function fail(message?: string): never {
  const ERR_INTERNAL_ASSERTION = lazyError();
  throw new ERR_INTERNAL_ASSERTION(message);
}

assert.fail = fail;

export default assert;
