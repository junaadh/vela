// Node.js stream <-> WHATWG Web Streams adapters (`internal/webstreams/adapters.js`).

import { Buffer } from 'node:buffer';
import Readable from 'node:internal/streams/readable';
import Writable from 'node:internal/streams/writable';
import Duplex from 'node:internal/streams/duplex';
import {
  ReadableStream,
  ReadableStreamDefaultReader,
  WritableStream,
  type ReadableByteStreamController,
  type ReadableStreamDefaultController,
} from 'node:stream/web';
import { codes } from 'node:internal/errors';
import { validateBoolean, validateObject } from 'node:internal/validators';

const {
  ArrayBuffer,
  Error,
  Promise,
  PromiseResolve,
  Uint8Array,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_STATE,
} = codes;

interface AdapterOptions {
  highWaterMark?: number;
  encoding?: string;
  objectMode?: boolean;
  signal?: unknown;
  allowHalfOpen?: boolean;
  decodeStrings?: boolean;
  type?: 'bytes';
}

export function newStreamReadableFromReadableStream(
  readableStream: ReadableStream,
  options: AdapterOptions = {},
): InstanceType<typeof Readable> {
  if (!(readableStream instanceof ReadableStream)) {
    throw new ERR_INVALID_ARG_TYPE('readableStream', 'ReadableStream', readableStream);
  }
  if (readableStream.locked) {
    throw new ERR_INVALID_STATE('ReadableStream is locked');
  }
  validateObject(options, 'options');
  const {
    highWaterMark,
    encoding,
    objectMode = false,
  } = options;
  validateBoolean(objectMode, 'options.objectMode');

  const reader = readableStream.getReader() as ReadableStreamDefaultReader;
  let reading = false;

  const readable = new Readable({
    highWaterMark,
    encoding,
    objectMode,
    read() {
      if (reading) return;
      reading = true;
      const pump = (): void => {
        reader.read().then(
          ({ value, done }) => {
            if (done) {
              reading = false;
              readable.push(null);
              return;
            }
            const chunk = !objectMode && ArrayBuffer.isView(value) && !Buffer.isBuffer(value)
              ? Buffer.from(value.buffer, value.byteOffset, value.byteLength)
              : value;
            if (readable.push(chunk)) {
              pump();
            } else {
              reading = false;
            }
          },
          (err) => {
            reading = false;
            readable.destroy(err instanceof Error ? err : new Error(String(err)));
          },
        );
      };
      pump();
    },
    destroy(error, callback) {
      reader.cancel(error).then(
        () => {
          reader.releaseLock();
          callback(error);
        },
        (cancelErr) => {
          reader.releaseLock();
          callback(error ?? (cancelErr instanceof Error ? cancelErr : new Error(String(cancelErr))));
        },
      );
    },
  });

  return readable;
}

export function newReadableStreamFromStreamReadable(
  streamReadable: InstanceType<typeof Readable>,
  options: { strategy?: { highWaterMark?: number }; type?: 'bytes' } = {},
): ReadableStream {
  validateObject(options, 'options');
  const isBytes = options.type === 'bytes';
  let closed = false;

  return new ReadableStream(
    {
      type: isBytes ? 'bytes' : undefined,
      start(controller: ReadableStreamDefaultController | ReadableByteStreamController) {
        streamReadable.pause();
        streamReadable.on('data', (chunk: unknown) => {
          if (closed) return;
          streamReadable.pause();
          if (isBytes) {
            const buf = Buffer.isBuffer(chunk)
              ? new Uint8Array(chunk.buffer, chunk.byteOffset, chunk.byteLength)
              : ArrayBuffer.isView(chunk)
                ? new Uint8Array(chunk.buffer, chunk.byteOffset, chunk.byteLength)
                : Buffer.from(String(chunk));
            (controller as ReadableByteStreamController).enqueue(buf);
          } else {
            (controller as ReadableStreamDefaultController).enqueue(chunk);
          }
        });
        streamReadable.once('end', () => {
          if (!closed) {
            closed = true;
            controller.close();
          }
        });
        streamReadable.once('close', () => {
          if (!closed) {
            closed = true;
            controller.close();
          }
        });
        streamReadable.once('error', (err: Error) => {
          if (!closed) {
            closed = true;
            controller.error(err);
          }
        });
      },
      pull() {
        streamReadable.resume();
      },
      cancel(reason) {
        closed = true;
        streamReadable.destroy(reason instanceof Error ? reason : undefined);
        return PromiseResolve(undefined);
      },
    },
    options.strategy,
  );
}

export function newStreamWritableFromWritableStream(
  writableStream: WritableStream,
  options: AdapterOptions = {},
): InstanceType<typeof Writable> {
  if (!(writableStream instanceof WritableStream)) {
    throw new ERR_INVALID_ARG_TYPE('writableStream', 'WritableStream', writableStream);
  }
  if (writableStream.locked) {
    throw new ERR_INVALID_STATE('WritableStream is locked');
  }
  validateObject(options, 'options');
  const {
    highWaterMark,
    decodeStrings = true,
    objectMode = false,
  } = options;
  validateBoolean(objectMode, 'options.objectMode');

  const writer = writableStream.getWriter();

  return new Writable({
    highWaterMark,
    decodeStrings,
    objectMode,
    write(chunk, _encoding, callback) {
      writer.ready.then(() => writer.write(chunk)).then(
        () => callback(),
        (err) => callback(err instanceof Error ? err : new Error(String(err))),
      );
    },
    final(callback) {
      writer.close().then(
        () => {
          writer.releaseLock();
          callback();
        },
        (err) => {
          writer.releaseLock();
          callback(err instanceof Error ? err : new Error(String(err)));
        },
      );
    },
    destroy(error, callback) {
      writer.abort(error).then(
        () => {
          writer.releaseLock();
          callback(error);
        },
        () => {
          writer.releaseLock();
          callback(error);
        },
      );
    },
  });
}

export function newWritableStreamFromStreamWritable(
  streamWritable: InstanceType<typeof Writable> | InstanceType<typeof Duplex>,
): WritableStream {
  return new WritableStream({
    write(chunk) {
      return new Promise<void>((resolve, reject) => {
        const ok = streamWritable.write(chunk, (err?: Error | null) => {
          if (err) reject(err);
          else resolve();
        });
        if (!ok) {
          streamWritable.once('drain', () => resolve());
        }
      });
    },
    close() {
      return new Promise<void>((resolve, reject) => {
        streamWritable.once('error', reject);
        streamWritable.end(() => {
          streamWritable.removeListener('error', reject);
          resolve();
        });
      });
    },
    abort(reason) {
      streamWritable.destroy(reason instanceof Error ? reason : undefined);
      return PromiseResolve(undefined);
    },
  });
}

export function newStreamDuplexFromReadableWritablePair(
  pair: { readable?: ReadableStream; writable?: WritableStream },
  options: AdapterOptions = {},
): InstanceType<typeof Duplex> {
  validateObject(pair, 'pair');
  const { readable, writable } = pair;
  if (!(readable instanceof ReadableStream)) {
    throw new ERR_INVALID_ARG_TYPE('pair.readable', 'ReadableStream', readable);
  }
  if (!(writable instanceof WritableStream)) {
    throw new ERR_INVALID_ARG_TYPE('pair.writable', 'WritableStream', writable);
  }
  validateObject(options, 'options');
  const {
    allowHalfOpen = false,
    objectMode = false,
    highWaterMark,
    encoding,
    decodeStrings = true,
  } = options;

  const reader = readable.getReader() as ReadableStreamDefaultReader;
  const writer = writable.getWriter();
  let reading = false;

  const duplex = new Duplex({
    allowHalfOpen,
    objectMode,
    highWaterMark,
    encoding,
    decodeStrings,
    read() {
      if (reading) return;
      reading = true;
      const pump = (): void => {
        reader.read().then(
          ({ value, done }) => {
            if (done) {
              reading = false;
              duplex.push(null);
              return;
            }
            const chunk = !objectMode && ArrayBuffer.isView(value) && !Buffer.isBuffer(value)
              ? Buffer.from(value.buffer, value.byteOffset, value.byteLength)
              : value;
            if (duplex.push(chunk)) {
              pump();
            } else {
              reading = false;
            }
          },
          (err) => {
            reading = false;
            duplex.destroy(err instanceof Error ? err : new Error(String(err)));
          },
        );
      };
      pump();
    },
    write(chunk, _enc, callback) {
      writer.ready.then(() => writer.write(chunk)).then(
        () => callback(),
        (err) => callback(err instanceof Error ? err : new Error(String(err))),
      );
    },
    final(callback) {
      writer.close().then(
        () => callback(),
        (err) => callback(err instanceof Error ? err : new Error(String(err))),
      );
    },
    destroy(error, callback) {
      reader.cancel(error).catch(() => {}).then(() => {
        reader.releaseLock();
        return writer.abort(error).catch(() => {});
      }).then(() => {
        writer.releaseLock();
        callback(error);
      });
    },
  });

  return duplex;
}

export function newReadableWritablePairFromDuplex(
  duplex: InstanceType<typeof Duplex>,
  options: { type?: 'bytes' } = {},
): { readable: ReadableStream; writable: WritableStream } {
  return {
    readable: newReadableStreamFromStreamReadable(duplex, options),
    writable: newWritableStreamFromStreamWritable(duplex),
  };
}

const adapters = {
  newStreamReadableFromReadableStream,
  newReadableStreamFromStreamReadable,
  newStreamWritableFromWritableStream,
  newWritableStreamFromStreamWritable,
  newStreamDuplexFromReadableWritablePair,
  newReadableWritablePairFromDuplex,
};

export default adapters;
export { adapters as 'module.exports' };
