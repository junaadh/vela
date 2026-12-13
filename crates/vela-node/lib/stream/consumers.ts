// Ported from Node.js v26.12.1, lib/stream/consumers.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, lazy loading of `node:internal/blob` (not yet ported),
// and `StringDecoder('utf8')` / `Buffer.concat` for `text()` and `arrayBuffer()` until
// `node:internal/encoding` and `node:internal/blob` are ported.

const {
  ArrayBuffer,
  ArrayBufferIsView,
  JSONParse,
  String,
  TypedArrayPrototypeSet,
  Uint8Array,
} = primordials;

import { Buffer, type BufferType } from 'node:buffer';
import { StringDecoder } from 'node:string_decoder';
import { isAnyArrayBuffer } from 'node:internal/util/types';

interface BlobLike {
  arrayBuffer(): Promise<ArrayBuffer>;
}

interface InternalBlobModule {
  Blob: new (sources: unknown[]) => BlobLike;
}

let BlobCtor: InternalBlobModule['Blob'] | undefined;

/** Any async-iterable stream accepted by `stream/consumers`. */
export type ConsumerStream = AsyncIterable<unknown>;

async function blob(stream: ConsumerStream): Promise<BlobLike> {
  BlobCtor ??= (require('node:internal/blob') as InternalBlobModule).Blob;
  const chunks: unknown[] = [];
  for await (const chunk of stream)
    chunks.push(chunk);
  return new BlobCtor(chunks);
}

async function arrayBuffer(stream: ConsumerStream): Promise<ArrayBuffer> {
  const chunks: Uint8Array[] = [];
  for await (const chunk of stream) {
    if (typeof chunk === 'string') {
      chunks.push(Buffer.from(chunk, 'utf8'));
    } else if (chunk instanceof Uint8Array) {
      chunks.push(chunk);
    } else if (ArrayBufferIsView(chunk)) {
      chunks.push(new Uint8Array(chunk.buffer, chunk.byteOffset, chunk.byteLength));
    } else if (isAnyArrayBuffer(chunk)) {
      chunks.push(new Uint8Array(chunk));
    } else {
      chunks.push(Buffer.from(String(chunk), 'utf8'));
    }
  }
  const combined = Buffer.concat(chunks);
  const out = new ArrayBuffer(combined.byteLength);
  TypedArrayPrototypeSet(new Uint8Array(out), combined);
  return out;
}

async function buffer(stream: ConsumerStream): Promise<BufferType> {
  return Buffer.from(await arrayBuffer(stream));
}

async function bytes(stream: ConsumerStream): Promise<Uint8Array> {
  return new Uint8Array(await arrayBuffer(stream));
}

async function text(stream: ConsumerStream): Promise<string> {
  const dec = new StringDecoder('utf8');
  let str = '';
  for await (const chunk of stream) {
    if (typeof chunk === 'string') {
      str += chunk;
    } else if (ArrayBufferIsView(chunk)) {
      str += dec.write(chunk);
    } else if (isAnyArrayBuffer(chunk)) {
      str += dec.write(new Uint8Array(chunk));
    } else {
      str += dec.write(Buffer.from(String(chunk), 'utf8'));
    }
  }
  // Flush the streaming decoder so that any pending
  // incomplete multibyte characters are handled.
  str += dec.end();
  return str;
}

async function json(stream: ConsumerStream): Promise<unknown> {
  const str = await text(stream);
  return JSONParse(str);
}

const consumers = {
  arrayBuffer,
  blob,
  buffer,
  bytes,
  text,
  json,
};

export default consumers;
export { consumers as 'module.exports' };
export {
  arrayBuffer,
  blob,
  buffer,
  bytes,
  text,
  json,
};
