// Ported from Node.js v26.12.1, lib/internal/process/per_thread.js (MIT: see crates/vela-node/LICENSE).
// Vela: the parts `process` has so far (exit, hrtime, CPU and resource usage). Node's C++ binding is the
// `vela:node/process` host module; hrtime gives its two numbers instead of filling a
// shared buffer.

const {
  BigInt,
  NumberMAX_SAFE_INTEGER,
  ErrorCaptureStackTrace,
} = primordials;

import { codes, ErrnoException } from 'node:internal/errors';
import { signals as osSignals } from 'vela:node/os';
import { validateArray, validateNumber, validateObject } from 'node:internal/validators';
import {
  heapStatistics,
  hrtime as hostHrtime,
  reallyExit,
  residentMemory,
  resourceUsage as hostResourceUsage,
  threadCpuUsage as hostThreadCpuUsage,
} from 'vela:node/process';

const { ERR_INVALID_ARG_TYPE, ERR_INVALID_ARG_VALUE, ERR_OUT_OF_RANGE, ERR_UNKNOWN_SIGNAL } = codes;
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

interface CpuUsage {
  user: number;
  system: number;
}

// Ensure that a previously passed in value is valid. Currently, the native
// implementation always returns numbers <= Number.MAX_SAFE_INTEGER.
function previousValueIsValid(num: unknown): boolean {
  return typeof num === 'number' &&
      num <= NumberMAX_SAFE_INTEGER &&
      num >= 0;
}

// The checks Node's cpuUsage and threadCpuUsage each spell out.
function validatePreviousValue(prevValue: CpuUsage): void {
  if (!previousValueIsValid(prevValue.user)) {
    validateObject(prevValue, 'prevValue');

    validateNumber(prevValue.user, 'prevValue.user');
    throw new ERR_INVALID_ARG_VALUE.RangeError('prevValue.user',
                                               prevValue.user);
  }

  if (!previousValueIsValid(prevValue.system)) {
    validateNumber(prevValue.system, 'prevValue.system');
    throw new ERR_INVALID_ARG_VALUE.RangeError('prevValue.system',
                                               prevValue.system);
  }
}

function cpuUsage(prevValue?: CpuUsage): CpuUsage {
  // If a previous value was passed in, ensure it has the correct shape.
  if (prevValue) {
    validatePreviousValue(prevValue);
  }

  const { 0: user, 1: system } = hostResourceUsage();

  // If a previous value was passed in, return diff of current from previous.
  if (prevValue) {
    return { user: user - prevValue.user, system: system - prevValue.system };
  }

  // If no previous value passed in, return current value.
  return { user, system };
}

function threadCpuUsage(prevValue?: CpuUsage): CpuUsage {
  // If a previous value was passed in, ensure it has the correct shape.
  if (prevValue) {
    validatePreviousValue(prevValue);
  }

  const { 0: user, 1: system } = hostThreadCpuUsage();

  // If a previous value was passed in, return diff of current from previous.
  if (prevValue) {
    return { user: user - prevValue.user, system: system - prevValue.system };
  }

  // If no previous value passed in, return current value.
  return { user, system };
}

function memoryUsage(): { rss: number; heapTotal: number; heapUsed: number; external: number; arrayBuffers: number } {
  const { 0: heapTotal, 1: heapUsed, 2: external, 3: arrayBuffers } = heapStatistics();
  return { rss: residentMemory(), heapTotal, heapUsed, external, arrayBuffers };
}
memoryUsage.rss = function rss(): number {
  return residentMemory();
};

function resourceUsage(): Record<string, number> {
  const resourceValues = hostResourceUsage();
  return {
    userCPUTime: resourceValues[0],
    systemCPUTime: resourceValues[1],
    maxRSS: resourceValues[2],
    sharedMemorySize: resourceValues[3],
    unsharedDataSize: resourceValues[4],
    unsharedStackSize: resourceValues[5],
    minorPageFault: resourceValues[6],
    majorPageFault: resourceValues[7],
    swappedOut: resourceValues[8],
    fsRead: resourceValues[9],
    fsWrite: resourceValues[10],
    ipcSent: resourceValues[11],
    ipcReceived: resourceValues[12],
    signalsCount: resourceValues[13],
    voluntaryContextSwitches: resourceValues[14],
    involuntaryContextSwitches: resourceValues[15],
  };
}

/** `process.reallyExit`: ends the run with `code`, after nothing else. */
function velaReallyExit(code: number | string): never {
  const status = +code | 0;
  const { getOptionValue } = require('node:internal/options') as typeof import('node:internal/options');
  if (getOptionValue('--trace-exit')) traceExit(status);
  return reallyExit(status);
}

/** What `--trace-exit` shows (Node's `Environment::Exit`, src/env.cc). */
function traceExit(code: number): void {
  const threadId = (require('node:internal/channel') as typeof import('node:internal/channel')).told.__VELA_WORKER_THREAD_ID;
  const trace: { stack?: string } = {};
  ErrorCaptureStackTrace(trace, velaReallyExit);
  const stack = trace.stack!;
  const frames = stack.indexOf('\n');
  process._rawDebug('%s', `(node:${process.pid}${threadId ? `, thread:${threadId}` : ''}) WARNING: Exited the environment with code ${code}` +
    (frames < 0 ? '' : stack.slice(frames)));
}

export {
  cpuUsage,
  exit,
  hrtime,
  hrtimeBigInt,
  kill,
  kNoFailure,
  memoryUsage,
  velaReallyExit as reallyExit,
  resourceUsage,
  threadCpuUsage,
};
