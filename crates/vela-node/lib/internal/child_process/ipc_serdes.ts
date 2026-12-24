// `internalBinding('ipc_serdes')`: what node_ipc_serdes.cc does, the messages of
// 'advanced' serialization.

import { Buffer } from 'node:buffer';
import { DefaultDeserializer, DefaultSerializer } from 'node:v8';
import { isArrayBufferView } from 'node:internal/util/types';

const { Error } = primordials;

const kArrayBufferViewTag = 0;
const kNotArrayBufferViewTag = 1;

class ChildProcessSerializer extends DefaultSerializer {
  override _writeHostObject(object: object): void {
    if (isArrayBufferView(object)) {
      this.writeUint32(kArrayBufferViewTag);
      return super._writeHostObject(object);
    }
    this.writeUint32(kNotArrayBufferViewTag);
    this.writeValue({ ...object });
  }
}

class ChildProcessDeserializer extends DefaultDeserializer {
  override _readHostObject(): object {
    const tag = this.readUint32();
    if (tag === kArrayBufferViewTag) return super._readHostObject();
    if (tag !== kNotArrayBufferViewTag) throw new Error('Unable to deserialize cloned data.');
    return this.readValue() as object;
  }
}

const lengthPlaceholder = Buffer.alloc(4);

/** `message` as the bytes to send: after their number, as a big-endian uint32. */
export function serialize(message: unknown): Buffer {
  const serializer = new ChildProcessSerializer();
  serializer.writeRawBytes(lengthPlaceholder);
  serializer.writeHeader();
  serializer.writeValue(message);
  const bytes = serializer.releaseBuffer();
  bytes.writeUInt32BE(bytes.length - 4, 0);
  return bytes;
}

export function deserialize(bytes: Uint8Array): unknown {
  const deserializer = new ChildProcessDeserializer(bytes);
  deserializer.readHeader();
  return deserializer.readValue();
}
