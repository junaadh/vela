// Ported from Node.js v26.12.1, lib/internal/process/warning.js (MIT: see crates/vela-node/LICENSE).
// Vela: no command-line options yet, so no --redirect-warnings file and no
// --disable-warning list: warnings go to stderr through the global console.

const {
  ArrayIsArray,
  Error,
  ErrorCaptureStackTrace,
  ErrorPrototypeToString,
  String,
} = primordials;

import assert from 'node:internal/assert';
import { codes, isErrorStackTraceLimitWritable } from 'node:internal/errors';
import { validateString } from 'node:internal/validators';

const { ERR_INVALID_ARG_TYPE } = codes;

/** A warning `process.emitWarning` makes: an `Error` with these. */
interface ProcessWarning extends Error {
  code?: string;
  detail?: string;
}

/** The options form of `process.emitWarning(warning, options)`. */
interface EmitWarningOptions {
  type?: string;
  code?: string;
  detail?: string;
  ctor?: Function;
}

let traceWarningHelperShown = false;

function resetForSerialization(): void {
  traceWarningHelperShown = false;
}

// If we can't write to stderr, we'd like to make this a noop,
// so use console.error.
let error: ((...args: unknown[]) => void) | undefined;
function writeOut(message: string): void {
  const write = error ??= require('node:internal/console/global').default.error;
  write(message);
}

function doEmitWarning(warning: ProcessWarning): void {
  process.emit('warning', warning);
}

function onWarning(warning: unknown): void {
  if (!(warning instanceof Error)) return;
  const processWarning: ProcessWarning = warning;

  const isDeprecation = processWarning.name === 'DeprecationWarning';
  if (isDeprecation && process.noDeprecation) return;
  const trace = process.traceProcessWarnings ||
                (isDeprecation && process.traceDeprecation);
  let msg = `(${process.release.name}:${process.pid}) `;
  if (processWarning.code)
    msg += `[${processWarning.code}] `;
  if (trace && processWarning.stack) {
    msg += `${processWarning.stack}`;
  } else {
    msg +=
      typeof processWarning.toString === 'function' ?
        `${processWarning.toString()}` :
        ErrorPrototypeToString(processWarning);
  }
  if (typeof processWarning.detail === 'string') {
    msg += `\n${processWarning.detail}`;
  }
  if (!trace && !traceWarningHelperShown) {
    const flag = isDeprecation ? '--trace-deprecation' : '--trace-warnings';
    const argv0 = require('node:path').basename(process.argv0 || 'node', '.exe');
    msg += `\n(Use \`${argv0} ${flag} ...\` to show where the warning ` +
           'was created)';
    traceWarningHelperShown = true;
  }
  writeOut(msg);
}

// process.emitWarning(error)
// process.emitWarning(str[, type[, code]][, ctor])
// process.emitWarning(str[, options])
function emitWarning(
  warning: string | Error,
  type?: string | EmitWarningOptions | Function,
  code?: string | Function,
  ctor?: Function,
): void {
  // Fast path to avoid memory allocation,
  // this doesn't eliminate the other if a few lines below
  if (process.noDeprecation && type === 'DeprecationWarning') {
    return;
  }
  let detail: string | undefined;
  let typeName: unknown = type;
  if (type !== null && typeof type === 'object' && !ArrayIsArray(type)) {
    ctor = type.ctor;
    code = type.code;
    if (typeof type.detail === 'string')
      detail = type.detail;
    typeName = type.type || 'Warning';
  } else if (typeof type === 'function') {
    ctor = type;
    code = undefined;
    typeName = 'Warning';
  }
  if (typeName !== undefined)
    validateString(typeName, 'type');
  if (typeof code === 'function') {
    ctor = code;
    code = undefined;
  } else if (code !== undefined) {
    validateString(code, 'code');
  }
  let error: ProcessWarning;
  if (typeof warning === 'string') {
    error = createWarningObject(warning, typeName as string | undefined, code, ctor, detail);
  } else if (!(warning instanceof Error)) {
    throw new ERR_INVALID_ARG_TYPE('warning', ['Error', 'string'], warning);
  } else {
    error = warning;
  }
  if (error.name === 'DeprecationWarning') {
    if (process.noDeprecation)
      return;
    if (process.throwDeprecation) {
      // Delay throwing the error to guarantee that all former warnings were
      // properly logged.
      return process.nextTick(() => {
        throw error;
      });
    }
  }
  process.nextTick(doEmitWarning, error);
}

function emitWarningSync(warning: string, type?: string, code?: string, ctor?: Function): void {
  process.emit('warning', createWarningObject(warning, type, code, ctor));
}

function createWarningObject(
  warning: string,
  type: string | undefined,
  code: string | undefined,
  ctor: Function | undefined,
  detail?: string,
): ProcessWarning {
  assert(typeof warning === 'string');
  // Improve error creation performance by skipping the error frames.
  // They are added in the `captureStackTrace()` function below.
  const tmpStackLimit = Error.stackTraceLimit;
  if (isErrorStackTraceLimitWritable()) Error.stackTraceLimit = 0;
  // eslint-disable-next-line no-restricted-syntax
  const error: ProcessWarning = new Error(warning);
  if (isErrorStackTraceLimitWritable()) Error.stackTraceLimit = tmpStackLimit;
  error.name = String(type || 'Warning');
  if (code !== undefined) error.code = code;
  if (detail !== undefined) error.detail = detail;
  ErrorCaptureStackTrace(error, ctor || process.emitWarning);
  return error;
}

export {
  emitWarning,
  emitWarningSync,
  onWarning,
  resetForSerialization,
};
export type { EmitWarningOptions, ProcessWarning };
