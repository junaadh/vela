// Ported from Node.js v26.12.1, lib/internal/timers.js (MIT: see crates/vela-node/LICENSE), the parts
// the ported modules use. The timers themselves are the prelude's
// (crates/vela-front/src/builtins/timers.ts), with Node's fields.

import { enabledHooksExist } from 'node:internal/async_hooks';
import { codes } from 'node:internal/errors';
import { validateFunction, validateNumber } from 'node:internal/validators';

const {
  NumberIsFinite,
  Symbol,
} = primordials;

const { ERR_OUT_OF_RANGE } = codes;

// Timeout values > TIMEOUT_MAX are set to 1.
const TIMEOUT_MAX = 2 ** 31 - 1;

/** Where a socket, or what times something out, has its timer. */
const kTimeout: unique symbol = Symbol('timeout') as typeof kTimeout;

function setUnrefTimeout(callback: (...args: unknown[]) => void, after?: number, ...args: unknown[]): VelaTimeout {
  validateFunction(callback, 'callback');
  const timer = setTimeout(callback, after, ...args);
  timer.unref();
  return timer;
}

/** An unref'd timer that calls `callback(arg)`: `timer` once more if it is over, else a new one. */
function reuseOrCreateUnrefTimeout<Arg>(
  timer: VelaTimeout | null | undefined,
  callback: (arg: Arg) => void,
  after: number,
  arg: Arg,
): VelaTimeout {
  // Vela: hooks are to see another resource, so there a new timer is made.
  if (timer !== undefined && timer !== null && timer._destroyed && timer._repeat === null &&
      !enabledHooksExist()) {
    timer._idleTimeout = after;
    timer._onTimeout = callback;
    const args = timer._timerArgs;
    if (args === undefined) {
      timer._timerArgs = [arg];
    } else {
      args[0] = arg;
    }
    return timer.refresh();
  }

  timer = setTimeout(callback, after, arg);
  timer.unref();
  return timer;
}

// Type checking used by timers.enroll() and Socket#setTimeout()
function getTimerDuration(msecs: number, name: string): number {
  validateNumber(msecs, name);
  if (msecs < 0 || !NumberIsFinite(msecs)) {
    throw new ERR_OUT_OF_RANGE(name, 'a non-negative finite number', msecs);
  }

  // Ensure that msecs fits into signed int32
  if (msecs > TIMEOUT_MAX) {
    process.emitWarning(`${msecs} does not fit into a 32-bit signed integer.` +
                        `\nTimer duration was truncated to ${TIMEOUT_MAX}.`,
                        'TimeoutOverflowWarning');
    return TIMEOUT_MAX;
  }

  return msecs;
}

export { TIMEOUT_MAX, kTimeout, setUnrefTimeout, reuseOrCreateUnrefTimeout, getTimerDuration };
