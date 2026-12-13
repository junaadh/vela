// Ported from Node.js v26.12.1, lib/internal/errors/error_source.js (MIT: see crates/vela-node/LICENSE).
// Vela's changes are types, ES module imports and exports, and host functions for V8's
// source positions and acorn's tokenizer. Vela has no source maps yet.

import { tokenize } from 'node:internal/vela/tokenizer';
import type { SourceToken } from 'node:internal/vela/tokenizer';
import { sourceLine as readSourceLine } from 'vela:node/errors';

const {
  ReflectGet,
  RegExpPrototypeExec,
  StringPrototypeSlice,
  StringPrototypeSplit,
  StringPrototypeStartsWith,
} = primordials;

/** Where the top frame of a captured stack trace is, as V8's message for it gives it. */
interface ErrorSourcePositions {
  /** The whole source line of the frame's position, or undefined when it has no source. */
  sourceLine: string | undefined;
  /** The script's name (its path or URL) as in stack traces. */
  scriptResourceName: string;
  /** 1-based. */
  lineNumber: number;
  /** 0-based column (UTF-16 units) of the call or `new` that made the frame. */
  startColumn: number;
}

/**
 * Node's `internalBinding('errors').getErrorSourcePositions`: where the first frame of
 * `error`'s captured stack is. Vela: read from the frames of its `stack` text
 * (`    at f (file:line:column)`), the line from the file.
 */
function getErrorSourcePositions(error: object): ErrorSourcePositions {
  const stack: unknown = ReflectGet(error, 'stack');
  const lines = typeof stack === 'string' ? StringPrototypeSplit(stack, '\n') : [];
  for (let i = 0; i < lines.length; i++) {
    const frame = RegExpPrototypeExec(/^\s+at (?:.* \()?(.+):(\d+):(\d+)\)?$/, lines[i]);
    if (frame === null) continue;
    const scriptResourceName = frame[1];
    // Vela: Error.captureStackTrace does not trim up to constructorOpt yet, so skip
    // built-in `host:` frames to land on the caller's source frame.
    if (StringPrototypeStartsWith(scriptResourceName, 'host:')) continue;
    const lineNumber = +frame[2];
    return {
      sourceLine: readSourceLine(scriptResourceName, lineNumber),
      scriptResourceName,
      lineNumber,
      startColumn: +frame[3] - 1,
    };
  }
  return { sourceLine: undefined, scriptResourceName: '', lineNumber: 0, startColumn: 0 };
}

/** Where an error was made: the source line, and the column in it. */
interface ErrorSourceLocation {
  sourceLine: string;
  startColumn: number;
}

/**
 * Get the source location of an error. If source map is enabled, resolve the source location
 * based on the source map.
 *
 * The `error.stack` must not have been accessed. The resolution is based on the structured
 * error stack data.
 * @param {Error|object} error An error object, or an object being invoked with ErrorCaptureStackTrace
 * @returns {{sourceLine: string, startColumn: number}|undefined}
 */
function getErrorSourceLocation(error: object): ErrorSourceLocation | undefined {
  const pos = getErrorSourcePositions(error);
  const {
    sourceLine,
    startColumn,
  } = pos;

  if (!sourceLine) {
    return;
  }

  // Source map is not enabled. Return the source line directly.
  // Vela: there are no source maps (--enable-source-maps) yet, so it is always this.
  return { sourceLine, startColumn };
}

const memberAccessTokens = [ '.', '?.', '[', ']' ];
const memberNameTokens = [ 'name', 'string', 'num' ];
/**
 * Get the first expression in a code string at the startColumn.
 * @param {string} code source code line
 * @param {number} startColumn which column the error is constructed
 * @returns {string}
 */
function getFirstExpression(code: string, startColumn: number): string {
  // Vela: the tokens come from the host, where Node lazy-loads acorn's tokenizer. The host
  // gives the tokens up to the first it cannot read, and the error acorn throws there;
  // it is thrown below if the loop gets that far, as acorn's iterator would throw it.
  const { tokens, error } = tokenize(code);

  let lastToken: SourceToken | undefined;
  let firstMemberAccessNameToken: SourceToken | null | undefined;
  let terminatingCol: number | undefined;
  let terminated = false;
  let parenLvl = 0;
  // Tokenize the line to locate the expression at the startColumn.
  // The source line may be an incomplete JavaScript source, so do not parse the source line.
  for (const token of tokens) {
    // Peek before the startColumn.
    if (token.start < startColumn) {
      // There is a semicolon. This is a statement before the startColumn, so reset the memo.
      if (token.label === ';') {
        firstMemberAccessNameToken = null;
        continue;
      }
      // Try to memo the member access expressions before the startColumn, so that the
      // returned source code contains more info:
      //   assert.ok(value)
      //          ^ startColumn
      // The member expression can also be like
      //   assert['ok'](value) or assert?.ok(value)
      //               ^ startColumn      ^ startColumn
      if (memberAccessTokens.includes(token.label) && lastToken?.label === 'name') {
        // First member access name token must be a 'name'.
        firstMemberAccessNameToken ??= lastToken;
      } else if (!memberAccessTokens.includes(token.label) &&
        !memberNameTokens.includes(token.label)) {
        // Reset the memo if it is not a simple member access.
        // For example: assert[(() => 'ok')()](value)
        //                                    ^ startColumn
        firstMemberAccessNameToken = null;
      }
      lastToken = token;
      continue;
    }
    // Now after the startColumn, this must be an expression.
    if (token.label === '(') {
      parenLvl++;
      continue;
    }
    if (token.label === ')') {
      parenLvl--;
      if (parenLvl === 0) {
        // A matched closing parenthesis found after the startColumn,
        // terminate here. Include the token.
        //   (assert.ok(false), assert.ok(true))
        //           ^ startColumn
        terminatingCol = token.start + 1;
        terminated = true;
        break;
      }
      continue;
    }
    if (token.label === ';') {
      // A semicolon found after the startColumn, terminate here.
      //   assert.ok(false); assert.ok(true));
      //          ^ startColumn
      // Vela: Node stores the token object here, which the slice below reads as NaN, so 0:
      // the same end, written as the number it becomes.
      terminatingCol = 0;
      terminated = true;
      break;
    }
    // If no semicolon found after the startColumn. The string after the
    // startColumn must be the expression.
    //   assert.ok(false)
    //          ^ startColumn
  }
  if (!terminated && error !== undefined) {
    throw error;
  }
  const start = firstMemberAccessNameToken?.start ?? startColumn;
  return StringPrototypeSlice(code, start, terminatingCol);
}

/**
 * Get the source expression of an error. If source map is enabled, resolve the source location
 * based on the source map.
 *
 * The `error.stack` must not have been accessed, or the source location may be incorrect. The
 * resolution is based on the structured error stack data.
 * @param {Error|object} error An error object, or an object being invoked with ErrorCaptureStackTrace
 * @returns {string|undefined}
 */
function getErrorSourceExpression(error: object): string | undefined {
  const loc = getErrorSourceLocation(error);
  if (loc === undefined) {
    return;
  }
  const { sourceLine, startColumn } = loc;
  return getFirstExpression(sourceLine, startColumn);
}

export type { ErrorSourceLocation };
export {
  getErrorSourceLocation,
  getErrorSourceExpression,
};
