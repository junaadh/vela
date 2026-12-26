// Ported from Node.js v26.12.1, lib/internal/test/binding.js (MIT: see crates/vela-node/LICENSE).
// Tests `require('internal/test/binding')` for the engine `internalBinding`. The
// prelude already implements the bindings it knows; `cares_wrap` and `uv` are the
// host-backed ones tests stub.

import {
  NativeSecureContext,
  addBlockedSPKIForTesting,
  clearBlockedSPKIsForTesting,
} from 'node:internal/tls/native-context';
import fsBinding from 'vela:node/fs_binding';
import * as heapUtils from 'vela:node/heap_utils';
import * as fsEventWrap from 'vela:node/fs_event_wrap';
import cares from 'vela:node/cares_wrap';
import tlsWrap from 'vela:node/tls_wrap';
import udpWrap from 'vela:node/udp_wrap';
import pipeWrap from 'vela:node/pipe_wrap';
import processWrap, { spawnSyncBinding } from 'vela:node/process_wrap';
import tcpWrap from 'vela:node/tcp_wrap';
import { osBinding } from 'node:os';
import * as bufferBinding from 'vela:node/buffer_binding';
import { jsStreamBinding } from 'vela:node/js_stream';
import { http2Binding } from 'vela:node/http2';
import { httpParser } from 'vela:node/http_parser';
import { streamWrap } from 'vela:node/stream_wrap';
import * as performanceBinding from 'vela:node/performance_binding';
import { errorList } from 'vela:node/uv';

const {
  ArrayPrototypePush,
  Error,
  Map,
  ObjectCreate,
  ObjectDefineProperty,
  StringPrototypeStartsWith,
} = primordials;

process.emitWarning(
  'These APIs are for internal testing only. Do not use them.',
  'internal/test/binding',
);

let uv: object | undefined;

function uvBinding(): object {
  if (uv !== undefined) return uv;
  const list = errorList();
  const constants: Record<string, number | (() => Map<number, [string, string]>) | ((err: number) => string)> = ObjectCreate(null);
  const pairs: Array<[number, [string, string]]> = [];
  for (let i = 0; i < list.length; i++) {
    const entry = list[i];
    const err = entry[0];
    const name = entry[1];
    const message = entry[2];
    ArrayPrototypePush(pairs, [err, [name, message]]);
    constants[`UV_${name}`] = err;
  }
  const map = new Map(pairs);
  constants.getErrorMap = (): Map<number, [string, string]> => new Map(map);
  const entryOf = (err: number, at: 0 | 1): string => map.get(err)?.[at] ?? `Unknown system error ${err}`;
  constants.errname = (err: number): string => entryOf(err, 0);
  constants.getErrorMessage = (err: number): string => entryOf(err, 1);
  uv = constants;
  return uv;
}

function filteredInternalBinding(id: string): object {
  if (StringPrototypeStartsWith(id, 'internal_only')) {
    const error = new Error(`No such binding: ${id}`);
    ObjectDefineProperty(error, 'code', {
      __proto__: null,
      value: 'ERR_INVALID_MODULE',
      enumerable: true,
      configurable: true,
      writable: true,
    });
    throw error;
  }
  if (id === 'cares_wrap') return cares;
  if (id === 'crypto') {
    return { SecureContext: NativeSecureContext, addBlockedSPKIForTesting, clearBlockedSPKIsForTesting };
  }
  if (id === 'tls_wrap') return tlsWrap;
  if (id === 'uv') return uvBinding();
  if (id === 'udp_wrap') return udpWrap;
  if (id === 'fs') return fsBinding;
  if (id === 'constants') return { fs: fsBinding.constants };
  if (id === 'fs_event_wrap') return fsEventWrap;
  if (id === 'tcp_wrap') return tcpWrap;
  if (id === 'pipe_wrap') return pipeWrap;
  if (id === 'process_wrap') return processWrap;
  if (id === 'spawn_sync') return spawnSyncBinding;
  if (id === 'stream_wrap') return streamWrap;
  if (id === 'http_parser') return httpParser;
  if (id === 'js_stream') return jsStreamBinding;
  if (id === 'http2') return http2Binding;
  if (id === 'heap_utils') return heapUtils;
  if (id === 'os') return osBinding;
  if (id === 'buffer') return bufferBinding;
  if (id === 'performance') return performanceBinding;
  return internalBinding(id);
}

const testBinding = {
  internalBinding: filteredInternalBinding,
  // A bare `primordials` expression is the whole prelude object. A shorthand
  // property is not, and the name is not in scope on its own.
  primordials: primordials,
};

export { filteredInternalBinding as internalBinding };
export { testBinding as 'module.exports' };
export default testBinding;
