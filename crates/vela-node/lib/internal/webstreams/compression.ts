// Ported from Node.js v26.12.1, lib/internal/webstreams/compression.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

const {
  ObjectDefineProperties,
  SymbolToStringTag,
} = primordials;

import {
  newReadableWritablePairFromDuplex,
  kValidateChunk,
  kDestroyOnSyncError,
} from 'node:internal/webstreams/adapters';
import type { ReadableStream } from 'node:internal/webstreams/readablestream';
import type { WritableStream } from 'node:internal/webstreams/writablestream';
import { customInspect } from 'node:internal/webstreams/util';
import { isArrayBufferView, isSharedArrayBuffer } from 'node:internal/util/types';
import { customInspectSymbol as kInspect, kEnumerableProperty } from 'node:internal/util';
import type { InspectOptionsStylized } from 'node:internal/util/inspect';
import { codes } from 'node:internal/errors';
import { createEnumConverter } from 'node:internal/webidl';
import type Duplex0 from 'node:internal/streams/duplex';
import type * as ZlibModule0 from 'node:zlib';

type Duplex = InstanceType<typeof Duplex0>;
type CompressionFormat = 'deflate' | 'deflate-raw' | 'gzip' | 'brotli';

const {
  ERR_INVALID_ARG_TYPE,
} = codes;

let zlib: (typeof ZlibModule0)['default'] | undefined;
function lazyZlib() {
  zlib ??= (require('node:zlib') as (typeof ZlibModule0)['default']);
  return zlib;
}

// Per the Compression Streams spec, chunks must be BufferSource
// (ArrayBuffer or ArrayBufferView not backed by SharedArrayBuffer).
function validateBufferSourceChunk(chunk: unknown) {
  if (isSharedArrayBuffer(isArrayBufferView(chunk) ? chunk.buffer : chunk)) {
    throw new ERR_INVALID_ARG_TYPE(
      'chunk',
      ['ArrayBuffer', 'Buffer', 'TypedArray', 'DataView'],
      chunk,
    );
  }
}

const formatConverter = createEnumConverter<CompressionFormat>('CompressionFormat', [
  'deflate',
  'deflate-raw',
  'gzip',
  'brotli',
]);


class CompressionStream {
  #handle: Duplex | undefined;
  #transform: { readable: ReadableStream; writable: WritableStream };

    constructor(format: CompressionFormat) {
    format = formatConverter(format, {
      prefix: "Failed to construct 'CompressionStream'",
      context: '1st argument',
    });
    switch (format) {
      case 'deflate':
        this.#handle = lazyZlib().createDeflate();
        break;
      case 'deflate-raw':
        this.#handle = lazyZlib().createDeflateRaw();
        break;
      case 'gzip':
        this.#handle = lazyZlib().createGzip();
        break;
      case 'brotli':
        this.#handle = lazyZlib().createBrotliCompress();
        break;
    }
    this.#transform = newReadableWritablePairFromDuplex(this.#handle!, {
      [kValidateChunk]: validateBufferSourceChunk,
      [kDestroyOnSyncError]: true,
    });
  }

  /**
   * @readonly
   * @type {ReadableStream}
   */
  get readable() {
    return this.#transform.readable;
  }

  /**
   * @readonly
   * @type {WritableStream}
   */
  get writable() {
    return this.#transform.writable;
  }

  [kInspect](depth: number, options: InspectOptionsStylized) {
    return customInspect(depth, options, 'CompressionStream', {
      readable: this.#transform.readable,
      writable: this.#transform.writable,
    });
  }
}

class DecompressionStream {
  #handle: Duplex | undefined;
  #transform: { readable: ReadableStream; writable: WritableStream };

    constructor(format: CompressionFormat) {
    format = formatConverter(format, {
      prefix: "Failed to construct 'DecompressionStream'",
      context: '1st argument',
    });
    switch (format) {
      case 'deflate':
        this.#handle = lazyZlib().createInflate({
          rejectGarbageAfterEnd: true,
        });
        break;
      case 'deflate-raw':
        this.#handle = lazyZlib().createInflateRaw({
          rejectGarbageAfterEnd: true,
        });
        break;
      case 'gzip':
        this.#handle = lazyZlib().createGunzip({
          rejectGarbageAfterEnd: true,
        });
        break;
      case 'brotli':
        this.#handle = lazyZlib().createBrotliDecompress({
          rejectGarbageAfterEnd: true,
        });
        break;
    }
    this.#transform = newReadableWritablePairFromDuplex(this.#handle!, {
      [kValidateChunk]: validateBufferSourceChunk,
      [kDestroyOnSyncError]: true,
    });
  }

  /**
   * @readonly
   * @type {ReadableStream}
   */
  get readable() {
    return this.#transform.readable;
  }

  /**
   * @readonly
   * @type {WritableStream}
   */
  get writable() {
    return this.#transform.writable;
  }

  [kInspect](depth: number, options: InspectOptionsStylized) {
    return customInspect(depth, options, 'DecompressionStream', {
      readable: this.#transform.readable,
      writable: this.#transform.writable,
    });
  }
}

ObjectDefineProperties(CompressionStream.prototype, {
  readable: kEnumerableProperty,
  writable: kEnumerableProperty,
  [SymbolToStringTag]: {
    __proto__: null,
    configurable: true,
    value: 'CompressionStream',
  },
});

ObjectDefineProperties(DecompressionStream.prototype, {
  readable: kEnumerableProperty,
  writable: kEnumerableProperty,
  [SymbolToStringTag]: {
    __proto__: null,
    configurable: true,
    value: 'DecompressionStream',
  },
});

const compressionStreams = {
  CompressionStream,
  DecompressionStream,
};

export {
  CompressionStream,
  DecompressionStream,
};
export default compressionStreams;
export { compressionStreams as 'module.exports' };
