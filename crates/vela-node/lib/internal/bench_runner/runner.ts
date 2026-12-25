// Ported from Node.js v26.12.1, lib/internal/bench_runner/runner.js
// (MIT: see crates/vela-node/LICENSE).

import { kEmptyObject } from 'node:internal/util';
import type { Given } from 'node:internal/bench_runner/benchmark';
import type { BenchmarksStream } from 'node:internal/bench_runner/benchmarks_stream';
import {
  createRunner,
  runBenchmarks,
} from 'node:internal/bench_runner/harness';

function run(options: Given = kEmptyObject as Given): BenchmarksStream {
  return runBenchmarks(options);
}

function runFile(path: unknown, options: Given = kEmptyObject as Given): BenchmarksStream {
  return (require('node:internal/bench_runner/cli') as typeof import('node:internal/bench_runner/cli')).runFile(path, options);
}

export {
  createRunner,
  run,
  runFile,
};
