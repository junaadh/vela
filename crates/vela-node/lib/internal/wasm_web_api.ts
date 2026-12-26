// Ported from Node.js v26.12.1, lib/internal/wasm_web_api.js (MIT: see
// crates/vela-node/LICENSE). Node gives the bytes to V8 as they come; here they are
// collected, and the caller compiles them when the stream has ended.

import { codes } from 'node:internal/errors';
import { Response } from 'node:internal/fetch';
import { isAnyArrayBuffer, isArrayBufferView } from 'node:internal/util/types';

const { ArrayPrototypePush, PromiseResolve, TypedArrayPrototypeSet, Uint8Array, TypeError } = primordials;

const { ERR_INVALID_ARG_TYPE, ERR_WEBASSEMBLY_RESPONSE } = codes;

/** The bytes of the `Response` that `source` is or resolves to. */
export async function responseBytes(source: unknown): Promise<Uint8Array> {
  const response: unknown = await PromiseResolve(source);
  if (!(response instanceof Response)) {
    throw new ERR_INVALID_ARG_TYPE('source', ['Response', 'Promise resolving to Response'], response);
  }

  const contentType = response.headers.get('Content-Type');
  if (contentType !== 'application/wasm') {
    throw new ERR_WEBASSEMBLY_RESPONSE(`has unsupported MIME type '${contentType}'`);
  }

  if (!response.ok) {
    throw new ERR_WEBASSEMBLY_RESPONSE(`has status code ${response.status}`);
  }

  if (response.bodyUsed !== false) {
    throw new ERR_WEBASSEMBLY_RESPONSE('body has already been used');
  }

  const chunks: Uint8Array[] = [];
  let length = 0;
  const { body } = response;
  if (body != null) {
    for await (const chunk of body.values()) {
      const bytes = chunkBytes(chunk);
      length += bytes.byteLength;
      ArrayPrototypePush(chunks, bytes);
    }
  }
  if (chunks.length === 1) return chunks[0];
  const all = new Uint8Array(length);
  let at = 0;
  for (let i = 0; i < chunks.length; i++) {
    TypedArrayPrototypeSet(all, chunks[i], at);
    at += chunks[i].byteLength;
  }
  return all;
}

/** `WasmStreamingObject::Push` in src/node_wasm_web_api.cc. */
function chunkBytes(chunk: unknown): Uint8Array {
  if (isArrayBufferView(chunk)) return new Uint8Array(chunk.buffer, chunk.byteOffset, chunk.byteLength);
  if (isAnyArrayBuffer(chunk)) return new Uint8Array(chunk);
  const error: TypeError & { code?: string } = new TypeError('chunk must be an ArrayBufferView or an ArrayBuffer');
  error.code = 'ERR_INVALID_ARG_TYPE';
  throw error;
}
