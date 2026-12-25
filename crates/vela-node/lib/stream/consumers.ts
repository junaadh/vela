// Ported from Node.js v26.12.1, lib/stream/consumers.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and loading `node:internal/blob` when it is first used.

const {
  JSONParse,
  Uint8Array,
} = primordials;

import { TextDecoder } from 'node:internal/encoding';
import { Buffer, type BufferType } from 'node:buffer';

type BlobModule = typeof import('node:internal/blob');
type Blob = InstanceType<BlobModule['Blob']>;

/** Any async-iterable stream accepted by `stream/consumers`. */
export type ConsumerStream = AsyncIterable<unknown>;

async function blob(stream: ConsumerStream): Promise<Blob> {
  const { Blob } = require('node:internal/blob') as BlobModule;
  const chunks: unknown[] = [];
  for await (const chunk of stream)
    chunks.push(chunk);
  return new Blob(chunks);
}

async function arrayBuffer(stream: ConsumerStream): Promise<ArrayBuffer> {
  const ret = await blob(stream);
  return ret.arrayBuffer();
}

async function buffer(stream: ConsumerStream): Promise<BufferType> {
  return Buffer.from(await arrayBuffer(stream));
}

async function bytes(stream: ConsumerStream): Promise<Uint8Array> {
  return new Uint8Array(await arrayBuffer(stream));
}

async function text(stream: ConsumerStream): Promise<string> {
  const dec = new TextDecoder();
  let str = '';
  for await (const chunk of stream) {
    if (typeof chunk === 'string')
      str += chunk;
    else
      str += dec.decode(chunk, { stream: true });
  }
  // Flush the streaming TextDecoder so that any pending
  // incomplete multibyte characters are handled.
  str += dec.decode(undefined, { stream: false });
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
