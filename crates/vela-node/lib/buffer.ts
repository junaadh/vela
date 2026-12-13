// Placeholder for Node's lib/buffer.js while it is being ported: the class with
// `isBuffer`, which the console needs. Replaced by the port.

class Buffer extends Uint8Array {
  static isBuffer(value: unknown): value is Buffer {
    return value instanceof Buffer;
  }
}

export { Buffer };
