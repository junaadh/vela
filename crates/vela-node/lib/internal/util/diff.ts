// Ported from Node.js v26.12.1, lib/internal/util/diff.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types and ES module imports and exports.

import { myersDiff } from 'node:internal/assert/myers_diff';
import { validateString, validateStringArray } from 'node:internal/validators';

const {
  ArrayIsArray,
  ArrayPrototypeReverse,
} = primordials;

function validateInput(value: unknown, name: string): asserts value is string | string[] {
  if (!ArrayIsArray(value)) {
    validateString(value, name);
    return;
  }

  validateStringArray(value, name);
}

/**
 * Generate a difference report between two values
 * @param actual - The first value to compare
 * @param expected - The second value to compare
 * @returns An array of differences between the two values.
 *   The returned data is an array of arrays, where each sub-array has two elements:
 *   1. The operation to perform: -1 for delete, 0 for no-op, 1 for insert
 *   2. The value to perform the operation on
 */
function diff(actual: unknown, expected: unknown): Array<[-1 | 0 | 1, string]> {
  if (actual === expected) {
    return [];
  }

  validateInput(actual, 'actual');
  validateInput(expected, 'expected');

  return ArrayPrototypeReverse(myersDiff(actual, expected));
}

export {
  diff,
};
