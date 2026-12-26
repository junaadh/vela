// Ported from Node.js v26.12.1, lib/internal/streams/compose.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

const {
  ArrayPrototypeSlice,
  Boolean,
} = primordials;

import { pipeline } from 'node:internal/streams/pipeline';
import Duplex, { type Duplex as DuplexInstance } from 'node:internal/streams/duplex';
import { destroyer } from 'node:internal/streams/destroy';
import {
  isNodeStream,
  isReadable,
  isWritable,
  isWebStream,
  isTransformStream,
  isWritableStream,
  isReadableStream,
  type WebStreamLike,
} from 'node:internal/streams/utils';
import {
  AbortError,
  codes,
} from 'node:internal/errors';
const {
  ERR_INVALID_ARG_VALUE,
  ERR_MISSING_ARGS,
} = codes;
import { eos } from 'node:internal/streams/end-of-stream';
import type { WriteCallback } from 'node:internal/streams/writable';

interface WebStreamWriter {
  ready: Promise<void>;
  write(chunk: unknown): Promise<void>;
  close(): Promise<void>;
}

interface WebStreamReader {
  read(): Promise<{ value?: unknown; done: boolean }>;
}

interface WebWritableStreamLike extends WebStreamLike {
  getWriter(): WebStreamWriter;
}

interface WebReadableStreamLike extends WebStreamLike {
  getReader(): WebStreamReader;
}

interface WebTransformStreamLike extends WebStreamLike {
  readable: WebReadableStreamLike;
  writable: WebWritableStreamLike;
}

function getObjectModeFlag(obj: unknown, prop: 'writableObjectMode' | 'readableObjectMode'): boolean {
  return obj != null && (typeof obj === 'object' || typeof obj === 'function') &&
    prop in obj && Boolean((obj as Record<string, unknown>)[prop]);
}

function compose(...streams: unknown[]): DuplexInstance {
  if (streams.length === 0) {
    throw new ERR_MISSING_ARGS('streams');
  }

  if (streams.length === 1) {
    return Duplex.from(streams[0]);
  }

  const orgStreams = ArrayPrototypeSlice(streams);

  if (typeof streams[0] === 'function') {
    streams[0] = Duplex.from(streams[0]);
  }

  if (typeof streams[streams.length - 1] === 'function') {
    const idx = streams.length - 1;
    streams[idx] = Duplex.from(streams[idx]);
  }

  for (let n = 0; n < streams.length; ++n) {
    if (!isNodeStream(streams[n]) && !isWebStream(streams[n])) {
      // TODO(ronag): Add checks for non streams.
      continue;
    }
    if (
      n < streams.length - 1 &&
      !(
        isReadable(streams[n]) ||
        isReadableStream(streams[n]) ||
        isTransformStream(streams[n])
      )
    ) {
      throw new ERR_INVALID_ARG_VALUE(
        `streams[${n}]`,
        orgStreams[n],
        'must be readable',
      );
    }
    if (
      n > 0 &&
      !(
        isWritable(streams[n]) ||
        isWritableStream(streams[n]) ||
        isTransformStream(streams[n])
      )
    ) {
      throw new ERR_INVALID_ARG_VALUE(
        `streams[${n}]`,
        orgStreams[n],
        'must be writable',
      );
    }
  }

  let ondrain: WriteCallback | null | undefined;
  let onfinish: WriteCallback | null | undefined;
  let onclose: ((err?: unknown) => void) | null | undefined;
  let d: DuplexInstance;

  function onfinished(err?: unknown): void {
    const cb = onclose;
    onclose = null;

    if (cb) {
      cb(err);
    } else if (err) {
      d.destroy(err);
    } else if (!readable && !writable) {
      d.destroy();
    }
  }

  const head = streams[0];
  const tail = pipeline(streams, onfinished);

  const writable = !!(
    isWritable(head) ||
    isWritableStream(head) ||
    isTransformStream(head)
  );
  const readable = !!(
    isReadable(tail) ||
    isReadableStream(tail) ||
    isTransformStream(tail)
  );

  // TODO(ronag): Avoid double buffering.
  // Implement Writable/Readable/Duplex traits.
  // See, https://github.com/nodejs/node/pull/33515.
  d = new Duplex({
    // TODO (ronag): highWaterMark?
    writableObjectMode: getObjectModeFlag(head, 'writableObjectMode'),
    readableObjectMode: getObjectModeFlag(tail, 'readableObjectMode'),
    writable,
    readable,
  });

  if (writable) {
    if (isNodeStream(head)) {
      d._write = function(chunk: unknown, encoding: string, callback: WriteCallback): void {
        if (head.write!(chunk, encoding)) {
          callback();
        } else {
          ondrain = callback;
        }
      };

      d._final = function(callback: WriteCallback): void {
        head.end!();
        onfinish = callback;
      };

      head.on('drain', function(): void {
        if (ondrain) {
          const cb = ondrain;
          ondrain = null;
          cb();
        }
      });
    } else if (isWebStream(head)) {
      const targetWritable: WebWritableStreamLike = isTransformStream(head) ?
        (head as WebTransformStreamLike).writable :
        head as WebWritableStreamLike;
      const writer = targetWritable.getWriter();

      d._write = async function(chunk: unknown, _encoding: string, callback: WriteCallback): Promise<void> {
        try {
          await writer.ready;
          writer.write(chunk).catch(() => {});
          callback();
        } catch (err) {
          callback(err as Error);
        }
      };

      d._final = async function(callback: WriteCallback): Promise<void> {
        try {
          await writer.ready;
          writer.close().catch(() => {});
          onfinish = callback;
        } catch (err) {
          callback(err as Error);
        }
      };
    }

    const toRead = isTransformStream(tail) ? (tail as WebTransformStreamLike).readable : tail;

    eos(toRead, () => {
      if (onfinish) {
        const cb = onfinish;
        onfinish = null;
        cb();
      }
    });
  }

  if (readable) {
    if (isNodeStream(tail)) {
      d._read = function(): void {
        tail.resume?.();
      };

      tail.on('data', function(chunk: unknown): void {
        if (!d.push(chunk)) {
          tail.pause?.();
        }
      });

      tail.on('end', function(): void {
        d.push(null);
      });
    } else if (isWebStream(tail)) {
      const targetReadable: WebReadableStreamLike = isTransformStream(tail) ?
        (tail as WebTransformStreamLike).readable :
        tail as WebReadableStreamLike;
      const reader = targetReadable.getReader();
      d._read = async function(): Promise<void> {
        while (true) {
          try {
            const { value, done } = await reader.read();

            if (done) {
              d.push(null);
              return;
            }

            if (!d.push(value)) {
              return;
            }
          } catch {
            return;
          }
        }
      };
    }
  }

  d._destroy = function(err: unknown, callback: (err?: unknown) => void): void {
    if (!err && onclose !== null) {
      err = new AbortError();
    }

    ondrain = null;
    onfinish = null;

    if (isNodeStream(tail)) {
      destroyer(tail, err);
    }

    if (onclose === null) {
      callback(err);
    } else {
      onclose = callback;
    }
  };

  return d;
}

export default compose;
export { compose };
