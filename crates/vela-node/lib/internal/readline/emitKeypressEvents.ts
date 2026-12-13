// Ported from Node.js v26.12.1, lib/internal/readline/emitKeypressEvents.js (MIT: see
// crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

const {
  SafeStringIterator,
  Symbol,
} = primordials;

import {
  charLengthAt,
  CSI,
  emitKeys,
  type KeyDecoder,
} from 'node:internal/readline/utils';
import {
  kSawKeyPress,
} from 'node:internal/readline/interface';

import { clearTimeout, setTimeout } from 'node:timers';
const {
  kEscape,
} = CSI;

import { StringDecoder } from 'node:string_decoder';
import type { EventEmitter } from 'node:events';

const KEYPRESS_DECODER: unique symbol = Symbol('keypress-decoder') as typeof KEYPRESS_DECODER;
const ESCAPE_DECODER: unique symbol = Symbol('escape-decoder') as typeof ESCAPE_DECODER;

// GNU readline library - keyseq-timeout is 500ms (default)
const ESCAPE_CODE_TIMEOUT = 500;

/** A stream `emitKeypressEvents` decodes: its 'data' becomes 'keypress' events. */
export interface KeypressStream extends EventEmitter {
  [KEYPRESS_DECODER]?: InstanceType<typeof StringDecoder>;
  [ESCAPE_DECODER]?: KeyDecoder;
}

/** What `emitKeypressEvents` reads and sets on the readline interface it is given. */
export interface KeypressInterface {
  __proto__?: null;
  escapeCodeTimeout?: number;
  isCompletionEnabled?: boolean;
  [kSawKeyPress]?: boolean;
}

/**
 * accepts a readable Stream instance and makes it emit "keypress" events
 */

function emitKeypressEvents(stream: KeypressStream, iface: KeypressInterface = { __proto__: null }): void {
  if (stream[KEYPRESS_DECODER]) return;

  stream[KEYPRESS_DECODER] = new StringDecoder('utf8');

  stream[ESCAPE_DECODER] = emitKeys(stream);
  stream[ESCAPE_DECODER].next();

  const triggerEscape = () => stream[ESCAPE_DECODER]!.next('');
  const { escapeCodeTimeout = ESCAPE_CODE_TIMEOUT } = iface;
  let timeoutId: VelaTimeout | undefined;

  function onData(input: string | ArrayBufferView): void {
    if (stream.listenerCount('keypress') > 0) {
      const string = stream[KEYPRESS_DECODER]!.write(input);
      if (string) {
        clearTimeout(timeoutId);

        // This supports characters of length 2.
        iface[kSawKeyPress] = charLengthAt(string, 0) === string.length;
        iface.isCompletionEnabled = false;

        let length = 0;
        for (const character of new SafeStringIterator(string)) {
          length += character.length;
          if (length === string.length) {
            iface.isCompletionEnabled = true;
          }

          try {
            stream[ESCAPE_DECODER]!.next(character);
            // Escape letter at the tail position
            if (length === string.length && character === kEscape) {
              timeoutId = setTimeout(triggerEscape, escapeCodeTimeout);
            }
          } catch (err) {
            // If the generator throws (it could happen in the `keypress`
            // event), we need to restart it.
            stream[ESCAPE_DECODER] = emitKeys(stream);
            stream[ESCAPE_DECODER].next();
            throw err;
          }
        }
      }
    } else {
      // Nobody's watching anyway
      stream.removeListener('data', onData);
      stream.on('newListener', onNewListener);
    }
  }

  function onNewListener(event: string | symbol): void {
    if (event === 'keypress') {
      stream.on('data', onData);
      stream.removeListener('newListener', onNewListener);
    }
  }

  if (stream.listenerCount('keypress') > 0) {
    stream.on('data', onData);
  } else {
    stream.on('newListener', onNewListener);
  }
}

export default emitKeypressEvents;
export { emitKeypressEvents as 'module.exports' };
