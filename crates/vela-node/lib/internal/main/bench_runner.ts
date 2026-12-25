// Ported from Node.js v26.12.1, lib/internal/main/bench_runner.js (MIT: see
// crates/vela-node/LICENSE): `--bench`. The CLI compiles a stub as the program, which asks for
// this after the `--require` preloads; it loads what `--import` names itself.

import { exitCodes } from 'node:internal/errors';
import { unsetMain } from 'node:internal/modules/cjs/loader';
import { emitExperimentalWarning } from 'node:internal/util';
import { run } from 'node:internal/bench_runner/cli';

const {
  ArrayPrototypeSlice,
  PromisePrototypeThen,
} = primordials;
const { triggerUncaughtException } = internalBinding('errors');
const { kGenericUserError } = exitCodes;

unsetMain();
if (process.env.NODE_BENCH_CONTEXT !== 'child' ||
    typeof process.send !== 'function') {
  emitExperimentalWarning('Benchmarks');
}

const patterns: string[] = ArrayPrototypeSlice(process.argv, 1);

PromisePrototypeThen(run(patterns), ({ success }: { success: boolean }) => {
  if (!success) process.exitCode = kGenericUserError;
}, (error: unknown) => {
  triggerUncaughtException(error, true /* fromPromise */);
});
