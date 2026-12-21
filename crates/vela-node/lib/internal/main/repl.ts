// Ported from Node.js v26.12.1, lib/internal/main/repl.js (MIT: see crates/vela-node/LICENSE).
// Create the REPL if `-i` or `--interactive` is passed, or if the main module is not
// specified and stdin is a TTY. Vela's bootstrap runs this before the entry, which is the
// `-e` source when one was given: Node's `evalScript` after the REPL starts.

import { getOptionValue } from 'node:internal/options';
import { exitCodes } from 'node:internal/errors';
import { createInternalRepl } from 'node:internal/repl';
import { Module } from 'node:internal/modules/cjs/loader';

const { kInvalidCommandLineArgument } = exitCodes;

/** What this module uses of the REPL server `createInternalRepl` started. */
interface CliRepl {
  on(event: 'exit', listener: () => void): unknown;
  once(event: 'flushHistory', listener: () => void): unknown;
  historyManager?: { isFlushing: boolean };
}

if (process.env.NODE_REPL_EXTERNAL_MODULE) {
  // Node's `wrapModuleLoad` is `Module._load` inside trace events.
  Module._load(process.env.NODE_REPL_EXTERNAL_MODULE, undefined, true);
} else {
  // --input-type flag not supported in REPL
  if (getOptionValue('--input-type')) {
    // If we can't write to stderr, we'd like to make this a noop,
    // so use console.error.
    console.error('Cannot specify --input-type for REPL');
    process.exit(kInvalidCommandLineArgument);
  }

  console.log(`Welcome to Node.js ${process.version}.\n` +
    'Type ".help" for more information.');

  createInternalRepl(process.env, (err: Error | null, repl: CliRepl) => {
    if (err) {
      throw err;
    }
    repl.on('exit', () => {
      if (repl.historyManager?.isFlushing) {
        return repl.once('flushHistory', () => {
          process.exit();
        });
      }
      process.exit();
    });
  });
}
