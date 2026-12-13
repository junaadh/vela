// Ported from Node.js v26.12.1, lib/internal/readline/callbacks.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

const {
  NumberIsNaN,
} = primordials;

import { codes } from 'node:internal/errors';
import { validateFunction } from 'node:internal/validators';
import { CSI } from 'node:internal/readline/utils';

const {
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_CURSOR_POS,
} = codes;

const {
  kClearLine,
  kClearScreenDown,
  kClearToLineBeginning,
  kClearToLineEnd,
} = CSI;

/** Called once the stream has taken the data (with the error when it could not). */
export type WriteCallback = (error?: Error | null) => void;

/** What these functions write to: a writable stream, as far as they use one. */
export interface CursorStream {
  write(data: string, callback?: WriteCallback): boolean;
}

/**
 * moves the cursor to the x and y coordinate on the given stream
 */

function cursorTo(
  stream: CursorStream | null | undefined,
  x: number | undefined,
  y?: number | WriteCallback,
  callback?: WriteCallback,
): boolean {
  if (callback !== undefined) {
    validateFunction(callback, 'callback');
  }

  if (typeof y === 'function') {
    callback = y;
    y = undefined;
  }

  if (NumberIsNaN(x)) throw new ERR_INVALID_ARG_VALUE('x', x);
  if (NumberIsNaN(y)) throw new ERR_INVALID_ARG_VALUE('y', y);

  if (stream == null || (typeof x !== 'number' && typeof y !== 'number')) {
    if (typeof callback === 'function') process.nextTick(callback, null);
    return true;
  }

  if (typeof x !== 'number') throw new ERR_INVALID_CURSOR_POS();

  const data = typeof y !== 'number' ? CSI`${x + 1}G` : CSI`${y + 1};${x + 1}H`;
  return stream.write(data, callback);
}

/**
 * moves the cursor relative to its current location
 */

function moveCursor(
  stream: CursorStream | null | undefined,
  dx: number,
  dy: number,
  callback?: WriteCallback,
): boolean {
  if (callback !== undefined) {
    validateFunction(callback, 'callback');
  }

  if (stream == null || !(dx || dy)) {
    if (typeof callback === 'function') process.nextTick(callback, null);
    return true;
  }

  let data = '';

  if (dx < 0) {
    data += CSI`${-dx}D`;
  } else if (dx > 0) {
    data += CSI`${dx}C`;
  }

  if (dy < 0) {
    data += CSI`${-dy}A`;
  } else if (dy > 0) {
    data += CSI`${dy}B`;
  }

  return stream.write(data, callback);
}

/**
 * clears the current line the cursor is on:
 *   -1 for left of the cursor
 *   +1 for right of the cursor
 *    0 for the entire line
 */

function clearLine(stream: CursorStream | null | undefined, dir: number, callback?: WriteCallback): boolean {
  if (callback !== undefined) {
    validateFunction(callback, 'callback');
  }

  if (stream === null || stream === undefined) {
    if (typeof callback === 'function') process.nextTick(callback, null);
    return true;
  }

  const type =
    dir < 0 ? kClearToLineBeginning : dir > 0 ? kClearToLineEnd : kClearLine;
  return stream.write(type, callback);
}

/**
 * clears the screen from the current position of the cursor down
 */

function clearScreenDown(stream: CursorStream | null | undefined, callback?: WriteCallback): boolean {
  if (callback !== undefined) {
    validateFunction(callback, 'callback');
  }

  if (stream === null || stream === undefined) {
    if (typeof callback === 'function') process.nextTick(callback, null);
    return true;
  }

  return stream.write(kClearScreenDown, callback);
}

export {
  clearLine,
  clearScreenDown,
  cursorTo,
  moveCursor,
};
