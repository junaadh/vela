// Ported from Node.js v26.12.1, lib/internal/main/test_runner.js (MIT: see
// crates/vela-node/LICENSE): `--test`. The CLI compiles a stub as the program, which asks for
// this after the `--require` preloads; with `--test-isolation=none`, `run()` loads those.

import { exitCodes } from 'node:internal/errors';
import { unsetMain } from 'node:internal/modules/cjs/loader';
import { debuglog, type DebugImpl } from 'node:internal/util/debuglog';
import { isUsingInspector } from 'node:internal/util/inspector';
import { run } from 'node:internal/test_runner/runner';
import { parseCommandLine } from 'node:internal/test_runner/utils';

const { ArrayPrototypeSlice } = primordials;
const { kGenericUserError } = exitCodes;
let debug: DebugImpl = debuglog('test_runner', (fn) => {
  debug = fn;
});

unsetMain();
const options = { ...parseCommandLine(), inspectPort: undefined as number | undefined, globPatterns: [] as string[] };

if (isUsingInspector() && options.isolation === 'process') {
  process.emitWarning('Using the inspector with --test forces running at a concurrency of 1. ' +
  'Use the inspectPort option to run with concurrency');
  options.concurrency = 1;
  options.inspectPort = 9229;
}

options.globPatterns = ArrayPrototypeSlice(process.argv, 1);

debug('test runner configuration:', options);
run(options).on('test:summary', (data: { success: boolean }) => {
  if (!data.success) {
    process.exitCode = kGenericUserError;
  }
});
