// Ported from Node.js v26.12.1, lib/stream/promises.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and lazy `require('node:stream')` to avoid a top-level
// ESM cycle with `node:stream`.

const {
  ArrayIsArray,
  ArrayPrototypePop,
  Promise,
} = primordials;

import {
  isIterable,
  isNodeStream,
  isWebStream,
} from 'node:internal/streams/utils';
import { pipelineImpl as pl, type PipelineOptions } from 'node:internal/streams/pipeline';
import { finished } from 'node:internal/streams/end-of-stream';

let streamInitialized = false;

function pipeline(...streams: unknown[]): Promise<unknown> {
  if (!streamInitialized) {
    streamInitialized = true;
    require('node:stream');
  }

  return new Promise<unknown>((resolve, reject) => {
    let signal: PipelineOptions['signal'];
    let end: PipelineOptions['end'];
    const lastArg = streams[streams.length - 1];
    if (lastArg && typeof lastArg === 'object' &&
        !isNodeStream(lastArg) && !isIterable(lastArg) && !isWebStream(lastArg)) {
      const options = ArrayPrototypePop(streams) as PipelineOptions;
      signal = options.signal;
      end = options.end;
    }

    let lastStream = streams[streams.length - 1];
    if (streams.length === 1 && ArrayIsArray(streams[0])) {
      lastStream = streams[0][streams[0].length - 1];
    }

    const stream = pl(streams, (err, value) => {
      if (err) {
        reject(err);
      } else {
        resolve(value);
      }
    }, { signal, end });

    if (typeof lastStream === 'function' && isNodeStream(stream) && stream.readable) {
      stream.resume?.();
    }
  });
}

const promises = {
  finished,
  pipeline,
};

export default promises;
export { promises as 'module.exports' };
export {
  finished,
  pipeline,
};
