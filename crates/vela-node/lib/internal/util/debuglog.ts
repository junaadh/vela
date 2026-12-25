// Ported from Node.js v26.12.1, lib/internal/util/debuglog.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.
// So far the timers `console.time` and its kin use (`time`, `timeLog`, `timeEnd`,
// `formatTime` and the flags), and `debuglog` and `initializeDebugEnv` (node:util's);
// `debugWithTimer` comes with the modules that use it.

const {
  MathFloor,
  Number,
  NumberPrototypeToFixed,
  ObjectCreate,
  ObjectDefineProperty,
  RegExp,
  RegExpPrototypeExec,
  SafeArrayIterator,
  StringPrototypePadStart,
  StringPrototypeSplit,
  StringPrototypeToLowerCase,
  StringPrototypeToUpperCase,
  StringPrototypeTrim,
} = primordials;
import { inspect, format, formatWithOptions } from 'node:internal/util/inspect';
import {
  trace,
  kAsyncBegin,
  kAsyncEnd,
  kTraceInstant,
} from 'node:internal/trace_events';

/** `process.hrtime()`: seconds and the nanoseconds past them. */
export type HrTime = [seconds: number, nanoseconds: number];

/** The start of each running timer, by its label. */
export type TimesStore = Map<string, HrTime>;

/** Writes a timer's label, its time so far, formatted, and the data `timeLog` was given. */
export type LogImpl = (label: string, timeFormatted: string, args?: unknown[]) => void;

/** A section's logger as `debuglog` makes it: writes to stderr when NODE_DEBUG names the section. */
export type DebugImpl = (...args: unknown[]) => void;

/** What `debuglog` returns: a logger, with `enabled` telling whether it logs. */
export interface DebugLogger extends DebugImpl {
  /** Undefined only until the logger first logs or is asked (as in Node). */
  readonly enabled: boolean | undefined;
}

/** `debuglog`'s callback: given the section's logger the first time it logs. */
export type DebugLoggerCallback = (debug: DebugImpl) => void;

// `debugImpls` and `testEnabled` are deliberately not initialized so any call
// to `debuglog()` before `initializeDebugEnv()` is called will throw.
let debugImpls: Record<string, DebugImpl>;
let testEnabled: (str: string) => boolean;


/** Whether Node's C++ would write what it does about `category`: `NODE_DEBUG_NATIVE` names it. */
function isNativeDebug(category: string): boolean {
  const names = StringPrototypeSplit(StringPrototypeToLowerCase(process.env.NODE_DEBUG_NATIVE ?? ''), ',');
  for (let i = 0; i < names.length; i++) {
    if (StringPrototypeTrim(names[i]) === category) return true;
  }
  return false;
}

// `debugEnv` is initial value of process.env.NODE_DEBUG
function initializeDebugEnv(debugEnv: string | undefined): void {
  // Vela: Node's `{ __proto__: null }`, the same null-prototype object.
  debugImpls = ObjectCreate(null);
  if (debugEnv) {
    // This is run before any user code, it's OK not to use primordials.
    debugEnv = debugEnv.replace(/[|\\{}()[\]^$+?.]/g, '\\$&')
      .replaceAll('*', '.*')
      .replaceAll(',', '$|^');
    const debugEnvRegex = new RegExp(`^${debugEnv}$`, 'i');
    testEnabled = (str) => RegExpPrototypeExec(debugEnvRegex, str) !== null;
  } else {
    testEnabled = () => false;
  }
}

// Emits warning when user sets
// NODE_DEBUG=http or NODE_DEBUG=http2.
function emitWarningIfNeeded(set: string): void {
  if ('HTTP' === set || 'HTTP2' === set) {
    process.emitWarning('Setting the NODE_DEBUG environment variable ' +
      'to \'' + StringPrototypeToLowerCase(set) + '\' can expose sensitive ' +
      'data (such as passwords, tokens and authentication headers) ' +
      'in the resulting log.');
  }
}

const noop = (): void => {};

let utilColors: typeof import('node:internal/util/colors').default | undefined;
function lazyUtilColors(): typeof import('node:internal/util/colors').default {
  utilColors ??= require('node:internal/util/colors').default;
  return utilColors;
}

function debuglogImpl(enabled: boolean | undefined, set: string): DebugImpl {
  if (debugImpls[set] === undefined) {
    if (enabled) {
      const pid = process.pid;
      emitWarningIfNeeded(set);
      debugImpls[set] = function debug(...args: unknown[]): void {
        const colors = lazyUtilColors().shouldColorize(process.stderr);
        const msg = formatWithOptions({ colors }, ...args);
        const coloredPID = inspect(pid, { colors });
        process.stderr.write(format('%s %s: %s\n', set, coloredPID, msg));
      };
    } else {
      debugImpls[set] = noop;
    }
  }
  return debugImpls[set];
}

// debuglogImpl depends on process.pid and process.env.NODE_DEBUG,
// so it needs to be called lazily in top scopes of internal modules
// that may be loaded before these run time states are allowed to
// be accessed.
function debuglog(set: string, cb?: DebugLoggerCallback): DebugLogger {
  function init(): void {
    // Vela: Node calls initializeDebugEnv during pre-execution; initialize lazily on first
    // use so startup pays nothing when no debug logger is called.
    if (testEnabled === undefined) {
      initializeDebugEnv(process.env.NODE_DEBUG);
    }
    set = StringPrototypeToUpperCase(set);
    enabled = testEnabled(set);
  }
  let debug: DebugImpl = (...args) => {
    init();
    // Only invokes debuglogImpl() when the debug function is
    // called for the first time.
    debug = debuglogImpl(enabled, set);
    if (typeof cb === 'function') {
      ObjectDefineProperty(debug, 'enabled', {
        __proto__: null,
        get() {
          return enabled;
        },
        configurable: true,
        enumerable: true,
      });
      cb(debug);
    }
    switch (args.length) {
      case 1: return debug(args[0]);
      case 2: return debug(args[0], args[1]);
      default: return debug(...new SafeArrayIterator(args));
    }
  };
  let enabled: boolean | undefined;
  let test = (): boolean | undefined => {
    init();
    test = () => enabled;
    return enabled;
  };
  const logger = (...args: unknown[]): void => {
    // Improve performance when debug is disabled, avoid calling `new SafeArrayIterator(args)`
    if (enabled === false) return;
    switch (args.length) {
      case 1: return debug(args[0]);
      case 2: return debug(args[0], args[1]);
      default: return debug(...new SafeArrayIterator(args));
    }
  };
  return ObjectDefineProperty(logger, 'enabled', {
    __proto__: null,
    get() {
      return test();
    },
    configurable: true,
    enumerable: true,
  });
}

function pad(value: number | string): string {
  return StringPrototypePadStart(`${value}`, 2, '0');
}

const kNone = 1 << 0;
const kSkipLog = 1 << 1;
const kSkipTrace = 1 << 2;

const kSecond = 1000;
const kMinute = 60 * kSecond;
const kHour = 60 * kMinute;

function formatTime(ms: number): string {
  let hours = 0;
  let minutes = 0;
  let seconds = 0;

  if (ms >= kSecond) {
    if (ms >= kMinute) {
      if (ms >= kHour) {
        hours = MathFloor(ms / kHour);
        ms = ms % kHour;
      }
      minutes = MathFloor(ms / kMinute);
      ms = ms % kMinute;
    }
    seconds = ms / kSecond;
  }

  if (hours !== 0 || minutes !== 0) {
    // Vela: Node assigns the two halves back to `seconds` and `ms`; here they are strings
    // of their own.
    const { 0: secondsText, 1: msText } = StringPrototypeSplit(
      NumberPrototypeToFixed(seconds, 3),
      '.',
      2,
    );
    const res = hours !== 0 ? `${hours}:${pad(minutes)}` : minutes;
    return `${res}:${pad(secondsText)}.${msText} (${hours !== 0 ? 'h:m' : ''}m:ss.mmm)`;
  }

  if (seconds !== 0) {
    return `${NumberPrototypeToFixed(seconds, 3)}s`;
  }

  return `${Number(NumberPrototypeToFixed(ms, 3))}ms`;
}

function safeTraceLabel(label: string): string {
  return label.replaceAll('\\', '\\\\').replaceAll('"', '\\"');
}

/**
 * Returns true if label was found
 * @param {string} timesStore
 * @param {string} implementation
 * @param {LogImpl} logImp
 * @param {string} label
 * @param {any} args
 * @returns {void}
 */
function timeLogImpl(timesStore: TimesStore, implementation: string, logImp: LogImpl, label: string, args?: unknown[]): void {
  const time = timesStore.get(label);
  if (time === undefined) {
    process.emitWarning(`No such label '${label}' for ${implementation}`);
    return;
  }

  const duration = process.hrtime(time);
  const ms = duration[0] * 1000 + duration[1] / 1e6;

  const formatted = formatTime(ms);

  if (args === undefined) {
    logImp(label, formatted);
  } else {
    logImp(label, formatted, args);
  }
}

/**
 * @param {SafeMap} timesStore
 * @param {string} traceCategory
 * @param {string} implementation
 * @param {number} timerFlags
 * @param {string} logLabel
 * @param {string} traceLabel
 * @returns {void}
 */
function time(
  timesStore: TimesStore,
  traceCategory: string,
  implementation: string,
  timerFlags: number,
  logLabel: unknown = 'default',
  traceLabel: unknown = undefined,
): void {
  // Coerces everything other than Symbol to a string
  const logLabelText = `${logLabel}`;

  let traceLabelText: string;
  if (traceLabel !== undefined) {
    traceLabelText = `${traceLabel}`;
  } else {
    traceLabelText = logLabelText;
  }

  if (timesStore.has(logLabelText)) {
    process.emitWarning(`Label '${logLabelText}' already exists for ${implementation}`);
    return;
  }

  if ((timerFlags & kSkipTrace) === 0) {
    traceLabelText = safeTraceLabel(traceLabelText);
    trace(kAsyncBegin, traceCategory, traceLabelText, 0);
  }

  timesStore.set(logLabelText, process.hrtime());
}

/**
 * @param {SafeMap} timesStore
 * @param {string} traceCategory
 * @param {string} implementation
 * @param {number} timerFlags
 * @param {LogImpl} logImpl
 * @param {string} logLabel
 * @param {string} traceLabel
 * @returns {void}
 */
function timeEnd(
  timesStore: TimesStore,
  traceCategory: string,
  implementation: string,
  timerFlags: number,
  logImpl: LogImpl,
  logLabel: unknown = 'default',
  traceLabel: unknown = undefined,
): void {
  // Coerces everything other than Symbol to a string
  const logLabelText = `${logLabel}`;

  let traceLabelText: string;
  if (traceLabel !== undefined) {
    traceLabelText = `${traceLabel}`;
  } else {
    traceLabelText = logLabelText;
  }

  if ((timerFlags & kSkipLog) === 0) {
    timeLogImpl(timesStore, implementation, logImpl, logLabelText);
  }

  if ((timerFlags & kSkipTrace) === 0) {
    traceLabelText = safeTraceLabel(traceLabelText);
    trace(kAsyncEnd, traceCategory, traceLabelText, 0);
  }

  timesStore.delete(logLabelText);
}

/**
 * @param {SafeMap} timesStore
 * @param {string} traceCategory
 * @param {string} implementation
 * @param {number} timerFlags
 * @param {LogImpl} logImpl
 * @param {string} logLabel
 * @param {string} traceLabel
 * @param {any[]} args
 * @returns {void}
 */
function timeLog(
  timesStore: TimesStore,
  traceCategory: string,
  implementation: string,
  timerFlags: number,
  logImpl: LogImpl,
  logLabel: unknown = 'default',
  traceLabel: unknown = undefined,
  args?: unknown[],
): void {
  // Coerces everything other than Symbol to a string
  const logLabelText = `${logLabel}`;

  let traceLabelText: string;
  if (traceLabel !== undefined) {
    traceLabelText = `${traceLabel}`;
  } else {
    traceLabelText = logLabelText;
  }

  if ((timerFlags & kSkipLog) === 0) {
    timeLogImpl(timesStore, implementation, logImpl, logLabelText, args);
  }

  if ((timerFlags & kSkipTrace) === 0) {
    traceLabelText = safeTraceLabel(traceLabelText);
    trace(kTraceInstant, traceCategory, traceLabelText, 0);
  }
}

export {
  debuglog,
  initializeDebugEnv,
  isNativeDebug,
  kNone,
  kSkipLog,
  kSkipTrace,
  formatTime,
  time,
  timeEnd,
  timeLog,
};
