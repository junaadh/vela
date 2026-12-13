// Ported from Node.js v26.12.1, lib/internal/process/per_thread.js (MIT: see crates/vela-node/LICENSE).
// Vela: the parts `process` has so far (exit, hrtime). Node's C++ binding is the
// `vela:node/process` host module; hrtime gives its two numbers instead of filling a
// shared buffer.

const {
  BigInt,
} = primordials;

import { codes, ErrnoException } from 'node:internal/errors';
import { signals as osSignals } from 'vela:node/os';
import { validateArray } from 'node:internal/validators';
import { hrtime as hostHrtime, reallyExit } from 'vela:node/process';

const { ERR_INVALID_ARG_TYPE, ERR_OUT_OF_RANGE, ERR_UNKNOWN_SIGNAL } = codes;
// Node's `internalBinding('constants').os.signals`.
const signals: Record<string, number> = osSignals();

const kNoFailure = 0;

function exit(code?: number | string | null): never {
  if (arguments.length !== 0) {
    process.exitCode = code;
  }

  if (!process._exiting) {
    process._exiting = true;
    process.emit('exit', process.exitCode || kNoFailure);
  }
  // FIXME(joyeecheung): This is an undocumented API that gets monkey-patched
  // in the user land. Either document it, or deprecate it in favor of a
  // better public alternative.
  return process.reallyExit(process.exitCode || kNoFailure);
}

function kill(pid: number, sig?: string | number): true {
  let err: number;

  // eslint-disable-next-line eqeqeq
  if (pid != (pid | 0)) {
    throw new ERR_INVALID_ARG_TYPE('pid', 'number', pid);
  }

  // Preserve null signal
  if (sig === ((sig as number) | 0)) {
    // XXX(joyeecheung): we have to use process._kill here because
    // it's monkey-patched by tests.
    err = process._kill(pid, sig as number);
  } else {
    sig ||= 'SIGTERM';
    const number = signals[sig];
    if (number) {
      err = process._kill(pid, number);
    } else {
      throw new ERR_UNKNOWN_SIGNAL(sig);
    }
  }

  if (err)
    throw new ErrnoException(err, 'kill');

  return true;
}

function hrtime(time?: [number, number]): [number, number] {
  const [seconds, nanoseconds] = hostHrtime();

  if (time !== undefined) {
    validateArray(time, 'time');
    if (time.length !== 2) {
      throw new ERR_OUT_OF_RANGE('time', 2, time.length);
    }

    const sec = seconds - time[0];
    const nsec = nanoseconds - time[1];
    const needsBorrow = nsec < 0;
    return [needsBorrow ? sec - 1 : sec, needsBorrow ? nsec + 1e9 : nsec];
  }

  return [seconds, nanoseconds];
}

function hrtimeBigInt(): bigint {
  const [seconds, nanoseconds] = hostHrtime();
  return BigInt(seconds) * 1000000000n + BigInt(nanoseconds);
}

/** `process.reallyExit`: ends the run with `code`, after nothing else. */
function velaReallyExit(code: number | string): never {
  return reallyExit(+code | 0);
}

export {
  exit,
  hrtime,
  hrtimeBigInt,
  kill,
  kNoFailure,
  velaReallyExit as reallyExit,
};
