// Ported from Node.js v26.12.1, lib/bench.js (MIT: see crates/vela-node/LICENSE).

import { emitExperimentalWarning } from 'node:internal/util';
import {
  after,
  afterEach,
  before,
  beforeEach,
  bench,
  suite,
} from 'node:internal/bench_runner/harness';
import {
  createRunner,
  run,
  runFile,
} from 'node:internal/bench_runner/runner';

const {
  ObjectAssign,
} = primordials;

if (process.env.NODE_BENCH_CONTEXT !== 'child' ||
    typeof process.send !== 'function') {
  emitExperimentalWarning('Benchmarks');
}

const describe = suite;
const { only, skip } = bench;

ObjectAssign(bench, {
  after,
  afterEach,
  before,
  beforeEach,
  bench,
  createRunner,
  describe,
  run,
  runFile,
  suite,
});

export default bench;
export {
  bench as 'module.exports',
  after,
  afterEach,
  before,
  beforeEach,
  bench,
  createRunner,
  describe,
  only,
  run,
  runFile,
  skip,
  suite,
};
