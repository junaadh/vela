// Vela's own: Node's `internalBinding('string_decoder')` (src/string_decoder.cc), its
// DecodeData and FlushData line for line. The decoder's state is the Buffer node:string_decoder
// keeps (kSize bytes): up to four bytes of an incomplete character, how many are missing,
// how many are buffered, and the encoding. Node's MakeString is Buffer's `toString`.

import { Buffer } from 'node:buffer';
import { encodingsMap } from 'node:internal/util';

const {
  Error,
  ObjectAssign,
  TypedArrayPrototypeSet,
  Uint8Array,
} = primordials;

// V8's `v8::String::kMaxLength` on 64-bit hosts.
const kStringMaxLength = 2 ** 29 - 24;

export const kIncompleteCharactersStart = 0;
export const kIncompleteCharactersEnd = 4;
export const kMissingBytes = 4;
export const kBufferedBytes = 5;
export const kEncodingField = 6;
export const kNumFields = 7;
/** sizeof(StringDecoder): its fields, one byte each. */
export const kSize = 7;

const UTF8 = encodingsMap.utf8;
const UCS2 = encodingsMap.utf16le;
const BASE64 = encodingsMap.base64;
const BASE64URL = encodingsMap.base64url;

/** The encodings by number, as src/node.h numbers them. */
const names = ['ascii', 'utf8', 'base64', 'utf16le', 'latin1', 'hex', 'buffer', 'base64url'];

function makeString(bytes: Uint8Array, start: number, end: number, encoding: number): string {
  // Node's MakeString: UTF-8 input longer than V8's longest string is ERR_STRING_TOO_LONG,
  // as this decoder has always reported it.
  if (encoding === UTF8 && end - start > kStringMaxLength) {
    throw ObjectAssign(new Error(`Cannot create a string longer than 0x${kStringMaxLength.toString(16)} characters`),
                       { code: 'ERR_STRING_TOO_LONG' });
  }
  return Buffer.from(bytes.buffer, bytes.byteOffset + start, end - start).toString(names[encoding]);
}

/** Node's StringDecoder::DecodeData of all of `chunk`. */
export function decode(state: Uint8Array, chunk: ArrayBufferView): string {
  const data = chunk instanceof Uint8Array ? chunk : new Uint8Array(chunk.buffer, chunk.byteOffset, chunk.byteLength);
  const encoding = state[kEncodingField];
  let at = 0;
  let nread = data.length;
  if (encoding !== UTF8 && encoding !== UCS2 && encoding !== BASE64 && encoding !== BASE64URL) {
    return makeString(data, 0, nread, encoding);
  }
  let prepend: string | undefined;
  let body: string;
  // See if we want bytes to finish a character from the previous chunk; if so, copy the
  // new bytes to the missing bytes buffer and make a small string of them to prepend.
  if (state[kMissingBytes] > 0) {
    if (encoding === UTF8) {
      // To align with V8's decoder: an incomplete character's remainder goes to it as is.
      for (let i = 0; i < nread && i < state[kMissingBytes]; ++i) {
        if ((data[at + i] & 0xC0) !== 0x80) {
          // Not a continuation byte though it should have been: the incomplete character
          // ends here, and this byte starts a new one.
          state[kMissingBytes] = 0;
          TypedArrayPrototypeSet(state, data.subarray(at, at + i), state[kBufferedBytes]);
          state[kBufferedBytes] += i;
          at += i;
          nread -= i;
          break;
        }
      }
    }
    const found = nread < state[kMissingBytes] ? nread : state[kMissingBytes];
    TypedArrayPrototypeSet(state, data.subarray(at, at + found), state[kBufferedBytes]);
    at += found;
    nread -= found;
    state[kMissingBytes] -= found;
    state[kBufferedBytes] += found;
    if (state[kMissingBytes] === 0) {
      prepend = makeString(state, kIncompleteCharactersStart, state[kBufferedBytes], encoding);
      state[kBufferedBytes] = 0;
    }
  }

  if (nread === 0) {
    // Finishing the previous chunk took all of this one.
    body = prepend ?? '';
    prepend = undefined;
  } else {
    // See whether there is a character to cut off and finish with the next chunk.
    if (encoding === UTF8 && (data[at + nread - 1] & 0x80)) {
      // Ended on a non-ASCII byte: find where its character begins.
      for (let i = nread - 1; ; --i) {
        state[kBufferedBytes]++;
        if ((data[at + i] & 0xC0) === 0x80) {
          // A trailing byte. Four of them, or no start in this chunk: invalid UTF-8,
          // which the engine's decoder handles.
          if (state[kBufferedBytes] >= 4 || i === 0) {
            state[kBufferedBytes] = 0;
            break;
          }
        } else {
          // The first byte of a character: its upper bits say how long it should be.
          const lead = data[at + i];
          if ((lead & 0xE0) === 0xC0) {
            state[kMissingBytes] = 2;
          } else if ((lead & 0xF0) === 0xE0) {
            state[kMissingBytes] = 3;
          } else if ((lead & 0xF8) === 0xF0) {
            state[kMissingBytes] = 4;
          } else {
            // A lead byte for a character outside the representable range.
            state[kBufferedBytes] = 0;
            break;
          }
          if (state[kBufferedBytes] >= state[kMissingBytes]) {
            // As many trailing bytes as the lead says (valid), or more (invalid anyway).
            state[kMissingBytes] = 0;
            state[kBufferedBytes] = 0;
          }
          state[kMissingBytes] -= state[kBufferedBytes];
          break;
        }
      }
    } else if (encoding === UCS2) {
      if (nread % 2 === 1) {
        // Half a code unit: the next byte finishes it.
        state[kBufferedBytes] = 1;
        state[kMissingBytes] = 1;
      } else if ((data[at + nread - 1] & 0xFC) === 0xD8) {
        // Half a surrogate pair.
        state[kBufferedBytes] = 2;
        state[kMissingBytes] = 2;
      }
    } else if (encoding === BASE64 || encoding === BASE64URL) {
      state[kBufferedBytes] = nread % 3;
      if (state[kBufferedBytes] > 0) state[kMissingBytes] = 3 - state[kBufferedBytes];
    }

    if (state[kBufferedBytes] > 0) {
      // Keep the incomplete end for the next chunk.
      nread -= state[kBufferedBytes];
      TypedArrayPrototypeSet(state, data.subarray(at + nread, at + nread + state[kBufferedBytes]),
                             kIncompleteCharactersStart);
    }
    body = nread > 0 ? makeString(data, at, at + nread, encoding) : '';
  }
  return prepend === undefined ? body : prepend + body;
}

/** Node's StringDecoder::FlushData: what is buffered, as a string; the state is reset. */
export function flush(state: Uint8Array): string {
  const encoding = state[kEncodingField];
  if (encoding === UCS2 && state[kBufferedBytes] % 2 === 1) {
    // A single trailing byte is dropped, as the JS decoder did.
    state[kMissingBytes]--;
    state[kBufferedBytes]--;
  }
  if (state[kBufferedBytes] === 0) return '';
  const text = makeString(state, kIncompleteCharactersStart, state[kBufferedBytes], encoding);
  state[kMissingBytes] = 0;
  state[kBufferedBytes] = 0;
  return text;
}
