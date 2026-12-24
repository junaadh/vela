// Ported from Node.js v26.12.1, lib/internal/webstreams/encoding.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

const {
  ObjectDefineProperties,
  String,
  StringPrototypeCharCodeAt,
  StringPrototypeSlice,
  Uint8Array,
} = primordials;

import { TextDecoder, TextEncoder } from 'node:internal/encoding';
import { TransformStream, type TransformStreamDefaultController } from 'node:internal/webstreams/transformstream';
import { customInspect } from 'node:internal/webstreams/util';
import { codes } from 'node:internal/errors';
import { customInspectSymbol as kInspect, kEmptyObject, kEnumerableProperty } from 'node:internal/util';
import type { InspectOptionsStylized } from 'node:internal/util/inspect';

const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_THIS,
} = codes;

// Shared per-chunk decode options; decode() only reads the flag.
const kDecodeStreamingOptions: { __proto__: null; stream: boolean } = { __proto__: null, stream: true };

class TextEncoderStream {
  #pendingHighSurrogate: string | null = null;
  #handle: TextEncoder;
  #transform: TransformStream;

  constructor() {
    this.#handle = new TextEncoder();
    this.#transform = new TransformStream({
      transform: (chunk: unknown, controller: TransformStreamDefaultController) => {
        // https://encoding.spec.whatwg.org/#encode-and-enqueue-a-chunk
        // The only cross-chunk state is a trailing high surrogate;
        // encode() replaces interior lone surrogates with U+FFFD exactly
        // like the spec's per-code-unit walk.
        let string = String(chunk);
        if (string.length === 0)
          return;
        if (this.#pendingHighSurrogate !== null) {
          string = this.#pendingHighSurrogate + string;
          this.#pendingHighSurrogate = null;
        }
        const lastCodeUnit =
          StringPrototypeCharCodeAt(string, string.length - 1);
        if (0xD800 <= lastCodeUnit && lastCodeUnit <= 0xDBFF) {
          this.#pendingHighSurrogate =
            StringPrototypeSlice(string, -1);
          string = StringPrototypeSlice(string, 0, -1);
          if (string.length === 0)
            return;
        }
        controller.enqueue(this.#handle.encode(string));
      },
      flush: (controller: TransformStreamDefaultController) => {
        // https://encoding.spec.whatwg.org/#encode-and-flush
        if (this.#pendingHighSurrogate !== null) {
          controller.enqueue(new Uint8Array([0xEF, 0xBF, 0xBD]));
        }
      },
    });
  }

  /**
   * @readonly
   * @type {string}
   */
  get encoding() {
    return this.#handle.encoding;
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
    if (this == null)
      throw new ERR_INVALID_THIS('TextEncoderStream');
    return customInspect(depth, options, 'TextEncoderStream', {
      encoding: this.#handle.encoding,
      readable: this.#transform.readable,
      writable: this.#transform.writable,
    });
  }
}

class TextDecoderStream {
  #handle: TextDecoder;
  #transform: TransformStream;

  /**
   * @param {string} [encoding]
   * @param {{
   *   fatal? : boolean,
   *   ignoreBOM? : boolean,
   * }} [options]
   */
  constructor(encoding: string = 'utf-8', options: { fatal?: boolean; ignoreBOM?: boolean } = kEmptyObject) {
    this.#handle = new TextDecoder(encoding, options);
    this.#transform = new TransformStream({
      transform: (chunk: unknown, controller: TransformStreamDefaultController) => {
        if (chunk === undefined) {
          throw new ERR_INVALID_ARG_TYPE('chunk', 'string', chunk);
        }
        const value = this.#handle.decode(chunk as ArrayBufferView, kDecodeStreamingOptions);
        if (value)
          controller.enqueue(value);
      },
      flush: (controller: TransformStreamDefaultController) => {
        const value = this.#handle.decode();
        if (value)
          controller.enqueue(value);
        controller.terminate();
      },
    });
  }

  /**
   * @readonly
   * @type {string}
   */
  get encoding() {
    return this.#handle.encoding;
  }

  /**
   * @readonly
   * @type {boolean}
   */
  get fatal() {
    return this.#handle.fatal;
  }

  /**
   * @readonly
   * @type {boolean}
   */
  get ignoreBOM() {
    return this.#handle.ignoreBOM;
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
    if (this == null)
      throw new ERR_INVALID_THIS('TextDecoderStream');
    return customInspect(depth, options, 'TextDecoderStream', {
      encoding: this.#handle.encoding,
      fatal: this.#handle.fatal,
      ignoreBOM: this.#handle.ignoreBOM,
      readable: this.#transform.readable,
      writable: this.#transform.writable,
    });
  }
}

ObjectDefineProperties(TextEncoderStream.prototype, {
  encoding: kEnumerableProperty,
  readable: kEnumerableProperty,
  writable: kEnumerableProperty,
});

ObjectDefineProperties(TextDecoderStream.prototype, {
  encoding: kEnumerableProperty,
  fatal: kEnumerableProperty,
  ignoreBOM: kEnumerableProperty,
  readable: kEnumerableProperty,
  writable: kEnumerableProperty,
});

const encodingStreams = {
  TextEncoderStream,
  TextDecoderStream,
};

export {
  TextEncoderStream,
  TextDecoderStream,
};
export default encodingStreams;
export { encodingStreams as 'module.exports' };
