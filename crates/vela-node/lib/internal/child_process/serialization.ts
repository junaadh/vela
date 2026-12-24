// Ported from Node.js v26.12.1, lib/internal/child_process/serialization.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import { Buffer } from 'node:buffer';
import { StringDecoder } from 'node:string_decoder';
import type { Pipe } from 'vela:node/pipe_wrap';
import { kLastWriteWasAsync, streamBaseState, type WriteWrap } from 'vela:node/stream_wrap';

const {
  ArrayPrototypePush,
  JSONParse,
  JSONStringify,
  StringPrototypeSplit,
  Symbol,
  TypedArrayPrototypeSubarray,
} = primordials;

const kMessageBuffer: unique symbol = Symbol('kMessageBuffer') as typeof kMessageBuffer;
const kMessageBufferSize: unique symbol = Symbol('kMessageBufferSize') as typeof kMessageBufferSize;
const kJSONBuffer: unique symbol = Symbol('kJSONBuffer') as typeof kJSONBuffer;
const kStringDecoder: unique symbol = Symbol('kStringDecoder') as typeof kStringDecoder;

/** The pipe messages go through, with what was read of the next one. */
type MessageChannelPipe = Pipe & {
  buffering?: boolean;
  [kMessageBuffer]: Uint8Array[];
  [kMessageBufferSize]: number;
  [kJSONBuffer]: string;
  [kStringDecoder]: StringDecoder | undefined;
};

interface Serialization {
  initMessageChannel(channel: MessageChannelPipe): void;
  parseChannelMessages(channel: MessageChannelPipe, readData: Uint8Array): Generator<unknown, void, unknown>;
  /** 0 or an error. */
  writeChannelMessage(
    channel: MessageChannelPipe, req: WriteWrap, message: unknown, handle?: { readonly fd: number } | null,
  ): number;
}

let serdes: typeof import('node:internal/child_process/ipc_serdes') | undefined;
/** Vela: `internalBinding('ipc_serdes')`, which few programs need. */
function lazySerdes(): typeof import('node:internal/child_process/ipc_serdes') {
  serdes ??= require('node:internal/child_process/ipc_serdes') as typeof import('node:internal/child_process/ipc_serdes');
  return serdes;
}

// Messages are parsed in either of the following formats:
// - Newline-delimited JSON, or
// - V8-serialized buffers, prefixed with their length as a big endian uint32
//   (aka 'advanced')
const advanced: Serialization = {
  initMessageChannel(channel) {
    channel[kMessageBuffer] = [];
    channel[kMessageBufferSize] = 0;
    channel.buffering = false;
  },

  *parseChannelMessages(channel, readData) {
    if (readData.length === 0) return;

    if (channel[kMessageBufferSize] && channel[kMessageBuffer][0].length < 4) {
      // Message length split into two buffers, so let's concatenate it.
      channel[kMessageBuffer][0] = Buffer.concat([channel[kMessageBuffer][0], readData]);
    } else {
      ArrayPrototypePush(channel[kMessageBuffer], readData);
    }
    channel[kMessageBufferSize] += readData.length;

    // Index 0 should always be present because we just pushed data into it.
    let messageBufferHead = channel[kMessageBuffer][0];
    while (messageBufferHead.length >= 4) {
      // We call `readUInt32BE` manually here, because this is faster than first converting
      // it to a buffer and using `readUInt32BE` on that.
      const fullMessageSize = ((
        messageBufferHead[0] << 24 |
        messageBufferHead[1] << 16 |
        messageBufferHead[2] << 8 |
        messageBufferHead[3]
      ) >>> 0) + 4;

      if (channel[kMessageBufferSize] < fullMessageSize) break;

      const concatenatedBuffer = channel[kMessageBuffer].length === 1 ?
        channel[kMessageBuffer][0] :
        Buffer.concat(
          channel[kMessageBuffer],
          channel[kMessageBufferSize],
        );

      const serializedMessage =
        TypedArrayPrototypeSubarray(concatenatedBuffer, 4, fullMessageSize) as Uint8Array;

      messageBufferHead = TypedArrayPrototypeSubarray(concatenatedBuffer, fullMessageSize) as Uint8Array;
      channel[kMessageBufferSize] = messageBufferHead.length;
      channel[kMessageBuffer] =
        channel[kMessageBufferSize] !== 0 ? [messageBufferHead] : [];

      yield lazySerdes().deserialize(serializedMessage);
    }

    channel.buffering = channel[kMessageBufferSize] > 0;
  },

  writeChannelMessage(channel, req, message, handle) {
    const serializedMessage = lazySerdes().serialize(message);

    const result = channel.writeBuffer(req, serializedMessage, handle) as number;

    // Mirror what stream_base_commons.js does for Buffer retention.
    if (streamBaseState[kLastWriteWasAsync])
      req.buffer = serializedMessage;

    return result;
  },
};

const json: Serialization = {
  initMessageChannel(channel) {
    channel[kJSONBuffer] = '';
    channel[kStringDecoder] = undefined;
  },

  *parseChannelMessages(channel, readData) {
    if (readData.length === 0) return;

    const decoder = channel[kStringDecoder] ??= new StringDecoder('utf8');
    const chunks =
      StringPrototypeSplit(decoder.write(readData), '\n');
    const numCompleteChunks = chunks.length - 1;
    // Last line does not have trailing linebreak
    const incompleteChunk = chunks[numCompleteChunks];
    if (numCompleteChunks === 0) {
      channel[kJSONBuffer] += incompleteChunk;
    } else {
      chunks[0] = channel[kJSONBuffer] + chunks[0];
      for (let i = 0; i < numCompleteChunks; i++)
        yield JSONParse(chunks[i]);
      channel[kJSONBuffer] = incompleteChunk;
    }
    channel.buffering = channel[kJSONBuffer].length !== 0;
  },

  writeChannelMessage(channel, req, message, handle) {
    const string = JSONStringify(message) + '\n';
    return channel.writeUtf8String(req, string, handle) as number;
  },
};

export { advanced, json };
export type { MessageChannelPipe, Serialization };
