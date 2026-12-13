// Ported from Node.js v26.12.1, lib/internal/assert/utils.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types and ES module imports and exports in place of
// `require` and `module.exports`.

import AssertionError from 'node:internal/assert/assertion_error';
import type { DiffMode } from 'node:internal/assert/assertion_error';
import { codes, isErrorStackTraceLimitWritable } from 'node:internal/errors';
import { getErrorSourceExpression } from 'node:internal/errors/error_source';
import { isError } from 'node:internal/util';
import { format } from 'node:internal/util/inspect';

const {
  Error,
  ErrorCaptureStackTrace,
  ErrorPrototypeToString,
  StringPrototypeCharCodeAt,
  StringPrototypeReplace,
} = primordials;

const {
  ERR_AMBIGUOUS_ARGUMENT,
  ERR_INVALID_ARG_TYPE,
} = codes;

// Escape control characters but not \n and \t to keep the line breaks and
// indentation intact.
// eslint-disable-next-line no-control-regex
const escapeSequencesRegExp = /[\x00-\x08\x0b\x0c\x0e-\x1f]/g;
const meta = [
  '\\u0000', '\\u0001', '\\u0002', '\\u0003', '\\u0004',
  '\\u0005', '\\u0006', '\\u0007', '\\b', '',
  '', '\\u000b', '\\f', '', '\\u000e',
  '\\u000f', '\\u0010', '\\u0011', '\\u0012', '\\u0013',
  '\\u0014', '\\u0015', '\\u0016', '\\u0017', '\\u0018',
  '\\u0019', '\\u001a', '\\u001b', '\\u001c', '\\u001d',
  '\\u001e', '\\u001f',
];

const escapeFn = (str: string): string => meta[StringPrototypeCharCodeAt(str, 0)];

/**
 * A function that derives the failure message from the actual and expected values.
 * It is invoked only when the assertion fails.
 *
 * Other return values than a string are ignored.
 * @callback MessageFactory
 * @param {any} actual
 * @param {any} expected
 * @returns {string}
 */
type MessageFactory = (actual: unknown, expected: unknown) => unknown;

/**
 * Raw message input is always passed internally as a tuple array.
 * Accepted shapes:
 *  - []
 *  - [string]
 *  - [string, ...any[]] (printf-like substitutions)
 *  - [Error]
 *  - [MessageFactory]
 *
 * Additional elements after [Error] or [MessageFactory] are rejected with ERR_AMBIGUOUS_ARGUMENT.
 * A first element that is neither string, Error nor function is rejected with ERR_INVALID_ARG_TYPE.
 * @typedef {[] | [string] | [string, ...any[]] | [Error] | [MessageFactory]} MessageTuple
 */
// Vela: typed as what a caller passes, which innerFail checks against the shapes above.
type MessageTuple = readonly unknown[];

/**
 * Options consumed by innerFail to construct and throw the AssertionError.
 * @typedef {object} InnerFailOptions
 * @property {any} actual Actual value
 * @property {any} expected Expected value
 * @property {MessageTuple} message Message
 * @property {string} operator Operator
 * @property {Function} stackStartFn Stack start function
 * @property {'simple' | 'full'} [diff] Diff mode
 * @property {boolean} [generatedMessage] Generated message
 */
interface InnerFailOptions {
  actual: unknown;
  expected: unknown;
  message: MessageTuple;
  operator: string;
  stackStartFn: Function;
  diff?: DiffMode;
  generatedMessage?: boolean;
}

// Vela: `typeof value === 'function'`, as a guard for the types.
function isMessageFactory(value: unknown): value is MessageFactory {
  return typeof value === 'function';
}

function getErrMessage(fn: Function): string | undefined {
  const tmpLimit = Error.stackTraceLimit;
  const errorStackTraceLimitIsWritable = isErrorStackTraceLimitWritable();
  // Make sure the limit is set to 1. Otherwise it could fail (<= 0) or it
  // does to much work.
  if (errorStackTraceLimitIsWritable) Error.stackTraceLimit = 1;
  // We only need the stack trace. To minimize the overhead use an object
  // instead of an error.
  const err = {};
  ErrorCaptureStackTrace(err, fn);
  if (errorStackTraceLimitIsWritable) Error.stackTraceLimit = tmpLimit;

  let source = getErrorSourceExpression(err);
  if (source) {
    source = StringPrototypeReplace(source, escapeSequencesRegExp, escapeFn);
    return `The expression evaluated to a falsy value:\n\n  ${source}\n`;
  }
}

/**
 * @param {InnerFailOptions} obj
 */
function innerFail(obj: InnerFailOptions): never {
  // Vela: Node writes the resolved message back over `obj.message` and passes `obj` on;
  // here it has a variable of its own, being a string or undefined where `obj.message` is
  // the tuple. AssertionError reads the same values either way.
  let message: unknown;
  const first = obj.message[0];
  if (obj.message.length === 0) {
    message = undefined;
  } else if (typeof first === 'string') {
    if (obj.message.length > 1) {
      message = format(...obj.message);
    } else {
      message = first;
    }
  } else if (isError(first)) {
    if (obj.message.length > 1) {
      throw new ERR_AMBIGUOUS_ARGUMENT(
        'message',
        `The error message was passed as error object "${ErrorPrototypeToString(first)}" has trailing arguments that would be ignored.`,
      );
    }
    throw first;
  } else if (isMessageFactory(first)) {
    if (obj.message.length > 1) {
      throw new ERR_AMBIGUOUS_ARGUMENT(
        'message',
        `The error message with function "${first.name || 'anonymous'}" has trailing arguments that would be ignored.`,
      );
    }
    try {
      message = first(obj.actual, obj.expected);
      if (typeof message !== 'string') {
        message = undefined;
      }
    } catch {
      // Ignore and use default message instead
      message = undefined;
    }
  } else {
    throw new ERR_INVALID_ARG_TYPE(
      'message',
      ['string', 'function'],
      first,
    );
  }

  const error = new AssertionError({
    actual: obj.actual,
    expected: obj.expected,
    message,
    operator: obj.operator,
    stackStartFn: obj.stackStartFn,
    diff: obj.diff,
  });
  if (obj.generatedMessage !== undefined) {
    error.generatedMessage = obj.generatedMessage;
  }
  throw error;
}

/**
 * Internal ok handler delegating to innerFail for message handling.
 * @param {Function} fn
 * @param {...any} args
 */
function innerOk(fn: Function, ...args: unknown[]): void {
  if (!args[0]) {
    let generatedMessage = false;
    let messageArgs: unknown[];

    if (args.length === 0) {
      generatedMessage = true;
      messageArgs = ['No value argument passed to `assert.ok()`'];
    } else if (args.length === 1 || args[1] == null) {
      generatedMessage = true;
      const errMessage = getErrMessage(fn);
      messageArgs = errMessage === undefined ? [] : [errMessage];
    } else {
      messageArgs = args.slice(1);
    }

    innerFail({
      actual: args[0],
      expected: true,
      message: messageArgs,
      operator: '==',
      stackStartFn: fn,
      generatedMessage,
    });
  }
}

export type { InnerFailOptions, MessageFactory, MessageTuple };
export {
  innerOk,
  innerFail,
};
