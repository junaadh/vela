// Ported from Node.js v26.12.1, lib/stream/web.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`. The streams are in `internal/webstreams/*`.

import {
  ReadableStream,
  ReadableStreamDefaultReader,
  ReadableStreamBYOBReader,
  ReadableStreamBYOBRequest,
  ReadableByteStreamController,
  ReadableStreamDefaultController,
  isReadableStream,
  readableStreamTee,
} from 'node:internal/webstreams/readablestream';
import { TransformStream, TransformStreamDefaultController } from 'node:internal/webstreams/transformstream';
import {
  WritableStream,
  WritableStreamDefaultWriter,
  WritableStreamDefaultController,
} from 'node:internal/webstreams/writablestream';
import { ByteLengthQueuingStrategy, CountQueuingStrategy } from 'node:internal/webstreams/queuingstrategies';
import { TextEncoderStream, TextDecoderStream } from 'node:internal/webstreams/encoding';
import { CompressionStream, DecompressionStream } from 'node:internal/webstreams/compression';
import { codes } from 'node:internal/errors';
import { validateBoolean } from 'node:internal/validators';

const { ERR_INVALID_ARG_TYPE } = codes;

function ReadableStreamTee(stream: unknown, cloneForBranch2: boolean = false): ReadableStream[] {
  if (!isReadableStream(stream)) {
    throw new ERR_INVALID_ARG_TYPE('stream', 'ReadableStream', stream);
  }
  validateBoolean(cloneForBranch2, 'cloneForBranch2');
  return readableStreamTee(stream, cloneForBranch2);
}

const webStreams = {
  ReadableStream,
  ReadableStreamTee,
  ReadableStreamDefaultReader,
  ReadableStreamBYOBReader,
  ReadableStreamBYOBRequest,
  ReadableByteStreamController,
  ReadableStreamDefaultController,
  TransformStream,
  TransformStreamDefaultController,
  WritableStream,
  WritableStreamDefaultWriter,
  WritableStreamDefaultController,
  ByteLengthQueuingStrategy,
  CountQueuingStrategy,
  TextEncoderStream,
  TextDecoderStream,
  CompressionStream,
  DecompressionStream,
};

export {
  ReadableStream,
  ReadableStreamTee,
  ReadableStreamDefaultReader,
  ReadableStreamBYOBReader,
  ReadableStreamBYOBRequest,
  ReadableByteStreamController,
  ReadableStreamDefaultController,
  TransformStream,
  TransformStreamDefaultController,
  WritableStream,
  WritableStreamDefaultWriter,
  WritableStreamDefaultController,
  ByteLengthQueuingStrategy,
  CountQueuingStrategy,
  TextEncoderStream,
  TextDecoderStream,
  CompressionStream,
  DecompressionStream,
};
export default webStreams;
export { webStreams as 'module.exports' };
