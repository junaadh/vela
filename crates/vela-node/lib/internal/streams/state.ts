// Ported from Node.js v26.12.1, lib/internal/streams/state.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

const {
  MathFloor,
  NumberIsInteger,
} = primordials;
import { validateInteger } from 'node:internal/validators';

import { codes } from 'node:internal/errors';
const { ERR_INVALID_ARG_VALUE } = codes;

/** The high water mark options a stream's constructor takes. */
export interface HighWaterMarkOptions {
  highWaterMark?: number | null;
  readableHighWaterMark?: number | null;
  writableHighWaterMark?: number | null;
}

/** Which side's option a duplex stream reads when `highWaterMark` is not given. */
export type DuplexHighWaterMarkKey = 'readableHighWaterMark' | 'writableHighWaterMark';

// TODO (fix): For some reason Windows CI fails with bigger hwm.
let defaultHighWaterMarkBytes = process.platform === 'win32' ? 16 * 1024 : 64 * 1024;
let defaultHighWaterMarkObjectMode = 16;

function highWaterMarkFrom(options: HighWaterMarkOptions, isDuplex: boolean,
                           duplexKey: DuplexHighWaterMarkKey): number | null | undefined {
  return options.highWaterMark != null ? options.highWaterMark :
    isDuplex ? options[duplexKey] : null;
}

function getDefaultHighWaterMark(objectMode?: boolean): number {
  return objectMode ? defaultHighWaterMarkObjectMode : defaultHighWaterMarkBytes;
}

function setDefaultHighWaterMark(objectMode: boolean, value: number): void {
  validateInteger(value, 'value', 0);
  if (objectMode) {
    defaultHighWaterMarkObjectMode = value;
  } else {
    defaultHighWaterMarkBytes = value;
  }
}

function getHighWaterMark(state: { objectMode: boolean }, options: HighWaterMarkOptions,
                          duplexKey: DuplexHighWaterMarkKey, isDuplex: boolean): number {
  const hwm = highWaterMarkFrom(options, isDuplex, duplexKey);
  if (hwm != null) {
    if (!NumberIsInteger(hwm) || hwm < 0) {
      const name = isDuplex ? `options.${duplexKey}` : 'options.highWaterMark';
      throw new ERR_INVALID_ARG_VALUE(name, hwm);
    }
    return MathFloor(hwm);
  }

  // Default value
  return getDefaultHighWaterMark(state.objectMode);
}

export default {
  getHighWaterMark,
  getDefaultHighWaterMark,
  setDefaultHighWaterMark,
};
export {
  getHighWaterMark,
  getDefaultHighWaterMark,
  setDefaultHighWaterMark,
};
