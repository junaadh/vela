// Ported from Node.js v26.12.1, lib/internal/events/abort_listener.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

const {
  ObjectFreeze,
} = primordials;
// A unique symbol keeps its type only in a binding that declares it.
const SymbolDispose: typeof Symbol.dispose = primordials.SymbolDispose;
import {
  validateAbortSignal,
  validateFunction,
} from 'node:internal/validators';
import { codes } from 'node:internal/errors';
const {
  ERR_INVALID_ARG_TYPE,
} = codes;

import type { AbortSignal } from 'node:internal/abort_controller';
import type { AddEventListenerOptions, Event } from 'node:internal/event_target';

type EventTargetModule = typeof import('node:internal/event_target');
type TaskQueuesModule = typeof import('node:internal/process/task_queues');

let queueMicrotask: TaskQueuesModule['queueMicrotask'] | undefined;
let kResistStopPropagation: EventTargetModule['kResistStopPropagation'] | undefined;
let abortListenerOptions: Readonly<AddEventListenerOptions> | undefined;
let eventTarget: EventTargetModule | undefined;

/**
 * @param {AbortSignal} signal
 * @param {EventListener} listener
 * @returns {Disposable}
 */
function addAbortListener(signal: AbortSignal, listener: (event: Event) => unknown): Disposable {
  if (signal === undefined) {
    throw new ERR_INVALID_ARG_TYPE('signal', 'AbortSignal', signal);
  }
  validateAbortSignal(signal, 'signal');
  validateFunction(listener, 'listener');

  let removeEventListener: (() => void) | undefined;
  if (signal.aborted) {
    queueMicrotask ??= (require('node:internal/process/task_queues') as TaskQueuesModule).queueMicrotask;
    eventTarget ??= require('node:internal/event_target') as EventTargetModule;
    // Vela: the module in a const the callback sees as set, read off rather than
    // destructured so its symbols keep their unique symbol types.
    const eventTargetModule = eventTarget;
    let disposed = false;
    queueMicrotask(() => {
      if (disposed) return;
      const { Event } = eventTargetModule;
      const event = new Event('abort', { [eventTargetModule.kTrustEvent]: true });
      event[eventTargetModule.kTarget] = signal;
      event[eventTargetModule.kIsBeingDispatched] = true;
      listener(event);
      event[eventTargetModule.kIsBeingDispatched] = false;
    });
    removeEventListener = () => {
      disposed = true;
    };
  } else {
    kResistStopPropagation ??= (require('node:internal/event_target') as EventTargetModule).kResistStopPropagation;
    abortListenerOptions ??= ObjectFreeze({ __proto__: null, once: true, [kResistStopPropagation]: true });
    // TODO(atlowChemi) add { subscription: true } and return directly
    signal.addEventListener('abort', listener, abortListenerOptions);
    removeEventListener = () => {
      signal.removeEventListener('abort', listener);
    };
  }
  return {
    __proto__: null,
    [SymbolDispose]() {
      removeEventListener?.();
    },
  };
}

export {
  addAbortListener,
};
