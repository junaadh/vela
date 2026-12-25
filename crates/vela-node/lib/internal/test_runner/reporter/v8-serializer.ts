// Ported from Node.js v26.12.1, lib/internal/test_runner/reporter/v8-serializer.js
// (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import { DefaultSerializer } from 'node:v8';
import { serializeError } from 'node:internal/error_serdes';
import type { TestDetails, TestEvent } from 'node:internal/test_runner/tests_stream';

async function* v8Reporter(source: AsyncIterable<TestEvent>): AsyncGenerator<Buffer> {
  const headerSerializer = new DefaultSerializer();
  headerSerializer.writeHeader();
  const headerLength = headerSerializer.releaseBuffer().length;

  for await (const item of source) {
    const serializer = new DefaultSerializer();
    const details = item.data.details as TestDetails | undefined;
    const originalError = details?.error;
    if (details && originalError) {
      // Error is overridden with a serialized version, so that it can be
      // deserialized in the parent process.
      // Error is restored after serialization.
      details.error = serializeError(originalError);
    }
    serializer.writeHeader();
    // Add 4 bytes, to later populate with message length
    serializer.writeRawBytes(Buffer.allocUnsafe(4));
    serializer.writeHeader();
    serializer.writeValue(item);

    if (details && originalError) {
      details.error = originalError;
    }

    const serializedMessage = serializer.releaseBuffer();
    const serializedMessageLength = serializedMessage.length - (4 + headerLength);

    serializedMessage.set([
      serializedMessageLength >> 24 & 0xFF,
      serializedMessageLength >> 16 & 0xFF,
      serializedMessageLength >> 8 & 0xFF,
      serializedMessageLength & 0xFF,
    ], headerLength);
    yield serializedMessage;
  }
}

export default v8Reporter;
