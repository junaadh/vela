// Ported from Node.js v26.12.1, lib/test/reporters.js (MIT: see crates/vela-node/LICENSE).

import dot from 'node:internal/test_runner/reporter/dot';
import junit from 'node:internal/test_runner/reporter/junit';
import LcovReporter from 'node:internal/test_runner/reporter/lcov';
import SpecReporter from 'node:internal/test_runner/reporter/spec';
import tap from 'node:internal/test_runner/reporter/tap';

const { ReflectConstruct } = primordials;

function spec(...args: unknown[]): SpecReporter {
  return ReflectConstruct(SpecReporter, args);
}

function lcov(...args: unknown[]): LcovReporter {
  return ReflectConstruct(LcovReporter, args);
}

const reporters = {
  dot,
  junit,
  spec,
  tap,
  lcov,
};

export default reporters;
export {
  reporters as 'module.exports',
  dot,
  junit,
  spec,
  tap,
  lcov,
};
