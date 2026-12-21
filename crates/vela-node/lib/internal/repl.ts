// Ported from Node.js v26.12.1, lib/internal/repl.js (MIT: see crates/vela-node/LICENSE).
// The standalone REPL (`node` with no script) starts here. The public `repl` module is
// the prototype, so `require('internal/repl').start` is `require('repl').start`.

const {
  Number,
  NumberIsNaN,
  NumberParseInt,
} = primordials;

import repl, {
  start,
  REPL_MODE_SLOPPY,
  REPL_MODE_STRICT,
} from 'node:repl';
import { kStandaloneREPL } from 'node:internal/repl/utils';

/** Environment variables the standalone REPL reads. */
interface ReplEnv {
  NODE_NO_READLINE?: string;
  NODE_REPL_MODE?: string;
  NODE_REPL_HISTORY_SIZE?: string;
  NODE_REPL_HISTORY?: string;
}

/** Options `createInternalRepl` fills in before `repl.start`. */
interface InternalReplOptions {
  [kStandaloneREPL]?: boolean;
  ignoreUndefined?: boolean;
  useGlobal?: boolean;
  breakEvalOnSigint?: boolean;
  terminal?: boolean;
  replMode?: symbol;
  size?: number;
  filePath?: string;
}

type HistoryLoadedCallback = () => void;

interface StandaloneRepl {
  setupHistory(options: { filePath?: string; size?: number; onHistoryFileLoaded?: HistoryLoadedCallback }, callback?: HistoryLoadedCallback): void;
}

/**
 * Node's `createInternalRepl`: start the process REPL and load its history file.
 * `opts` may be the history callback.
 */
function createRepl(
  env: ReplEnv,
  opts?: InternalReplOptions | HistoryLoadedCallback | null,
  cb?: HistoryLoadedCallback,
): void {
  if (typeof opts === 'function') {
    cb = opts;
    opts = null;
  }
  const options: InternalReplOptions = {
    [kStandaloneREPL]: true,
    ignoreUndefined: false,
    useGlobal: true,
    breakEvalOnSigint: true,
    ...opts,
  };

  if (NumberParseInt(env.NODE_NO_READLINE ?? '')) {
    options.terminal = false;
  }

  if (env.NODE_REPL_MODE) {
    const modes: Record<string, symbol> = {
      strict: REPL_MODE_STRICT,
      sloppy: REPL_MODE_SLOPPY,
    };
    options.replMode = modes[env.NODE_REPL_MODE.toLowerCase().trim()];
  }

  if (options.replMode === undefined) {
    options.replMode = REPL_MODE_SLOPPY;
  }

  const size = Number(env.NODE_REPL_HISTORY_SIZE);
  if (!NumberIsNaN(size) && size > 0) {
    options.size = size;
  } else {
    options.size = 1000;
  }

  const term = 'terminal' in options ? options.terminal : process.stdout.isTTY;
  options.filePath = term ? env.NODE_REPL_HISTORY : '';

  const replServer = start(options) as StandaloneRepl;

  replServer.setupHistory({
    filePath: options.filePath,
    size: options.size,
    onHistoryFileLoaded: cb,
  });
}

const internalRepl = { __proto__: repl, createInternalRepl: createRepl };

export default internalRepl;
export { internalRepl as 'module.exports', createRepl as createInternalRepl };
