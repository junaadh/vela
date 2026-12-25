// Ported from Node.js v26.12.1, lib/stream/iter.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

// Public entry point for the iterable streams API.
// Usage: require('stream/iter') or require('node:stream/iter')
// Requires: --experimental-stream-iter

const {
  ObjectFreeze,
} = primordials;

import { emitExperimentalWarning } from 'node:internal/util';
emitExperimentalWarning('stream/iter');

// Protocol symbols
import {
  toStreamable,
  toAsyncStreamable,
  broadcastProtocol,
  shareProtocol,
  shareSyncProtocol,
  drainableProtocol,
} from 'node:internal/streams/iter/types';

// Factories
import { push } from 'node:internal/streams/iter/push';
import { duplex } from 'node:internal/streams/iter/duplex';
import { from, fromSync } from 'node:internal/streams/iter/from';

// Pipelines
import { pull, pullSync, pipeTo, pipeToSync } from 'node:internal/streams/iter/pull';

// Consumers
import {
  bytes,
  bytesSync,
  text,
  textSync,
  arrayBuffer,
  arrayBufferSync,
  array,
  arraySync,
  dump,
  dumpSync,
  tap,
  tapSync,
  merge,
  ondrain,
} from 'node:internal/streams/iter/consumers';

// Classic stream interop (Node.js-specific, not part of the spec)
import {
  fromReadable,
  fromWritable,
  toReadable,
  toReadableSync,
  toWritable,
} from 'node:internal/streams/iter/classic';

// Multi-consumer
import { broadcast, Broadcast } from 'node:internal/streams/iter/broadcast';
import { share, shareSync, Share, SyncShare } from 'node:internal/streams/iter/share';

/**
 * Stream namespace - unified access to all stream functions.
 * @example
 * const { Stream } = require('stream/iter');
 *
 * const { writer, readable } = Stream.push();
 * await writer.write("hello");
 * await writer.end();
 *
 * const output = Stream.pull(readable, transform1, transform2);
 * const data = await Stream.bytes(output);
 */
const Stream = ObjectFreeze({
  // Factories
  push,
  duplex,
  from,
  fromSync,

  // Pipelines
  pull,
  pullSync,

  // Pipe to destination
  pipeTo,
  pipeToSync,

  // Consumers (async)
  bytes,
  text,
  arrayBuffer,
  array,
  dump,

  // Consumers (sync)
  bytesSync,
  textSync,
  arrayBufferSync,
  arraySync,
  dumpSync,

  // Combining
  merge,

  // Multi-consumer (push model)
  broadcast,

  // Multi-consumer (pull model)
  share,
  shareSync,

  // Utilities
  tap,
  tapSync,

  // Drain utility for event source integration
  ondrain,

  // Protocol symbols
  toStreamable,
  toAsyncStreamable,
  broadcastProtocol,
  shareProtocol,
  shareSyncProtocol,
  drainableProtocol,
});

const streamIter = {
  // The Stream namespace
  Stream,

  // Also export everything individually for destructured imports

  // Protocol symbols
  toStreamable,
  toAsyncStreamable,
  broadcastProtocol,
  shareProtocol,
  shareSyncProtocol,
  drainableProtocol,

  // Factories
  push,
  duplex,
  from,
  fromSync,

  // Pipelines
  pull,
  pullSync,
  pipeTo,
  pipeToSync,

  // Consumers (async)
  bytes,
  text,
  arrayBuffer,
  array,
  dump,

  // Consumers (sync)
  bytesSync,
  textSync,
  arrayBufferSync,
  arraySync,
  dumpSync,

  // Combining
  merge,

  // Multi-consumer
  broadcast,
  Broadcast,
  share,
  shareSync,
  Share,
  SyncShare,

  // Utilities
  tap,
  tapSync,
  ondrain,

  // Classic stream interop
  fromReadable,
  fromWritable,
  toReadable,
  toReadableSync,
  toWritable,
};

export default streamIter;
export { streamIter as 'module.exports' };
export {
  Stream,
  toStreamable,
  toAsyncStreamable,
  broadcastProtocol,
  shareProtocol,
  shareSyncProtocol,
  drainableProtocol,
  push,
  duplex,
  from,
  fromSync,
  pull,
  pullSync,
  pipeTo,
  pipeToSync,
  bytes,
  text,
  arrayBuffer,
  array,
  dump,
  bytesSync,
  textSync,
  arrayBufferSync,
  arraySync,
  dumpSync,
  merge,
  broadcast,
  Broadcast,
  share,
  shareSync,
  Share,
  SyncShare,
  tap,
  tapSync,
  ondrain,
  fromReadable,
  fromWritable,
  toReadable,
  toReadableSync,
  toWritable,
};
