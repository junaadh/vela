// Ported from Node.js v26.12.1, lib/bench/reporters.js (MIT: see crates/vela-node/LICENSE).

import { emitExperimentalWarning } from 'node:internal/util';
import json from 'node:internal/bench_runner/reporter/json';
import SpecReporter from 'node:internal/bench_runner/reporter/spec';

const { ReflectConstruct } = primordials;

emitExperimentalWarning('Benchmarks');

function spec(...args: unknown[]): SpecReporter {
  return ReflectConstruct(SpecReporter, args);
}

const reporters = {
  json,
  spec,
};

export default reporters;
export {
  reporters as 'module.exports',
  json,
  spec,
};
