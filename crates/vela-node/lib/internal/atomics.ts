// `Atomics.waitAsync` with its promise, and `SharedArrayBuffer`s sent between threads (which
// are processes: see `vela_sys::shared`).

import { adjustKeepAlive } from 'vela:node/process';
import { enqueue, receive, send, sleep } from 'vela:node/shared';

const { Error, PromisePrototypeThen, SharedArrayBuffer, SharedArrayBufferPrototypeGetGrowable } = primordials;

declare function __vela_native(name: 'bufferShare', source: ArrayBuffer, target: SharedArrayBuffer): void;
declare function __vela_native(name: 'viewBuffer', view: ArrayBufferView): SharedArrayBuffer;

interface Waiting {
  index: number;
  value: number | bigint;
  ms: number;
}

interface WaitResult {
  async: boolean;
  value: unknown;
}

/** `Atomics.waitAsync(array, …)` when it has to wait: the prelude's `result`, with a promise. */
export function waitAsync(array: ArrayBufferView, result: WaitResult): WaitResult {
  const waiting = result.value as Waiting;
  const ticket = enqueue(__vela_native('viewBuffer', array), array, waiting.index, waiting.value);
  if (ticket === 0) return { async: false, value: 'not-equal' };
  if (ticket < 0) throw new Error('Atomics.waitAsync on the memory of a WebAssembly.Memory is not supported');
  // As in Node, it does not keep the program running.
  adjustKeepAlive(-1);
  result.value = PromisePrototypeThen(sleep(ticket, waiting.ms), (woken) => {
    adjustKeepAlive(1);
    return woken ? 'ok' : 'timed-out';
  });
  return result;
}

/** The number that stands for `buffer` in a message; undefined when it cannot be sent. */
export function sendShared(buffer: SharedArrayBuffer): number | undefined {
  // The length of one that grows would not follow.
  if (SharedArrayBufferPrototypeGetGrowable(buffer)) return undefined;
  const id = send(buffer);
  return id < 0 ? undefined : id;
}

export function receiveShared(id: number): SharedArrayBuffer {
  const buffer = new SharedArrayBuffer(0);
  __vela_native('bufferShare', receive(id), buffer);
  return buffer;
}
