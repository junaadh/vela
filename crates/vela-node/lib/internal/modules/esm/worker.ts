// Ported from Node.js v26.12.1, lib/internal/modules/esm/worker.js (MIT: see
// crates/vela-node/LICENSE): the worker that runs the hooks of `module.register`. Vela has run what
// `--require` names when this starts; a `register` of those was done here at once.

import { isMarkedAsUntransferable } from 'node:internal/buffer';
import { serializeError } from 'node:internal/error_serdes';
import { WORKER_TO_MAIN_THREAD_NOTIFICATION, type WorkerMessage } from 'node:internal/modules/esm/hooks';
import { answerHooks, registerHere } from 'node:internal/modules/esm/hooked_loader';
import { getOptionValue } from 'node:internal/options';
import { pathToFileURL } from 'node:internal/url';
import { isArrayBuffer, isDataView, isTypedArray } from 'node:internal/util/types';
import { type MessagePort, receiveMessageOnPort } from 'node:internal/worker/io';
import { clearImmediate, setImmediate } from 'node:timers';

const {
  AtomicsAdd,
  AtomicsNotify,
  DataViewPrototypeGetBuffer,
  Int32Array,
  PromisePrototypeThen,
  ReflectApply,
  SafeSet,
  TypedArrayPrototypeGetBuffer,
} = primordials;
const { triggerUncaughtException } = internalBinding('errors');

interface Request {
  method: string;
  args: unknown[];
}

/** Transfers an ArrayBuffer, TypedArray, or DataView to a worker thread. */
function transferArrayBuffer(hasError: boolean, source: unknown): ArrayBuffer[] | undefined {
  if (hasError || source == null) { return; }
  let arrayBuffer: unknown;
  if (isArrayBuffer(source)) {
    arrayBuffer = source;
  } else if (isTypedArray(source)) {
    arrayBuffer = TypedArrayPrototypeGetBuffer(source);
  } else if (isDataView(source)) {
    arrayBuffer = DataViewPrototypeGetBuffer(source);
  }
  if (isArrayBuffer(arrayBuffer) && !isMarkedAsUntransferable(arrayBuffer)) {
    return [arrayBuffer];
  }
}

/** Wraps a message with a status and body, and serializes the body if necessary. */
function wrapMessage(status: WorkerMessage['status'], body?: unknown): WorkerMessage {
  if (status === 'success' || body === null ||
     (typeof body !== 'object' &&
      typeof body !== 'function' &&
      typeof body !== 'symbol')) {
    return { status, body };
  }

  let serialized: Uint8Array | undefined;
  let serializationFailed: boolean | undefined;
  try {
    serialized = serializeError(body);
  } catch {
    serializationFailed = true;
  }

  return {
    status,
    body: {
      serialized,
      serializationFailed,
    },
  };
}

/** Runs the worker: answers what the program asks over `syncCommPort`. */
export function setupModuleWorker(workerData: { lock: SharedArrayBuffer }, syncCommPort: MessagePort): void {
  internalBinding('contextify').disallowMetaResolve();
  const lock = new Int32Array(workerData.lock);
  let immediate: ReturnType<typeof setImmediate> | undefined;
  /** Whether the request it works on has no answer yet. */
  let unsettled = false;

  /** Unlocks the main thread. */
  function notify(): void {
    AtomicsAdd(lock, WORKER_TO_MAIN_THREAD_NOTIFICATION, 1);
    AtomicsNotify(lock, WORKER_TO_MAIN_THREAD_NOTIFICATION);
  }

  /** Handles errors that occur in the worker thread. */
  function errorHandler(err: unknown, origin = 'unhandledRejection'): void {
    notify();
    process.off('uncaughtException', errorHandler);
    triggerUncaughtException(err, origin === 'unhandledRejection');
  }

  // If a custom hook is calling `process.exit`, we should wake up the main thread
  // so it can detect the exit event.
  const { exit } = process;
  process.exit = function(this: unknown, code?: number | string | null): never {
    syncCommPort.postMessage(wrapMessage('exit', code ?? process.exitCode));
    notify();
    return ReflectApply(exit, this, [code]);
  };

  /**
   * Checks for messages on the syncCommPort and handles them asynchronously.
   */
  function checkForMessages(): void {
    immediate = setImmediate(checkForMessages).unref();
    // We need to let the event loop tick a few times to give the main thread a chance to send
    // follow-up messages.
    const response = receiveMessageOnPort(syncCommPort);

    if (response !== undefined) {
      PromisePrototypeThen(handleMessage(response.message), undefined, errorHandler);
    }
  }

  process.on('beforeExit', () => {
    if (unsettled) {
      syncCommPort.postMessage(wrapMessage('never-settle'));
    }
    unsettled = false;
    notify();

    // Attach back the event handler.
    syncCommPort.on('message', handleMessage);
    // Also check synchronously for a message, in case it's already there.
    clearImmediate(immediate);
    checkForMessages();
    // We don't need the sync check after this tick, as we already have added the event handler.
    clearImmediate(immediate);
    // Add some work for next tick so the worker cannot exit.
    setImmediate(() => {});
  });

  /** Handles incoming messages from the main thread. */
  async function handleMessage(request: unknown): Promise<void> {
    const { method, args } = request as Request;
    let hasError = false;
    let shouldRemoveGlobalErrorHandler = false;
    if (!process.hasUncaughtExceptionCaptureCallback()) {
      // When receiving sync messages, we want to unlock the main thread when there's an exception.
      process.on('uncaughtException', errorHandler);
      shouldRemoveGlobalErrorHandler = true;
    }

    // We are about to yield the execution with `await` below. In case the code
    // following the `await` never runs, we remove the message handler so the `beforeExit` event
    // can be triggered.
    syncCommPort.off('message', handleMessage);

    // We keep checking for new messages to not miss any.
    clearImmediate(immediate);
    immediate = setImmediate(checkForMessages).unref();

    unsettled = true;

    let response: unknown;
    try {
      response = await answerHooks(method, args);
    } catch (exception) {
      hasError = true;
      response = exception;
    }

    unsettled = false;

    // Send the method response (or exception) to the main thread.
    try {
      syncCommPort.postMessage(
        wrapMessage(hasError ? 'error' : 'success', response),
        transferArrayBuffer(hasError, (response as { source?: unknown } | null | undefined)?.source),
      );
    } catch (exception) {
      // Or send the exception thrown when trying to send the response.
      syncCommPort.postMessage(wrapMessage('error', exception));
    }

    if (shouldRemoveGlobalErrorHandler) {
      process.off('uncaughtException', errorHandler);
    }

    syncCommPort.off('message', handleMessage);
    // We keep checking for new messages to not miss any.
    clearImmediate(immediate);
    immediate = setImmediate(checkForMessages).unref();
    // To prevent the main thread from terminating before this function completes after unlocking,
    // the following process is executed at the end of the function.
    notify();
  }

  /** Tells the program that the worker answers now, or what kept it from that. */
  function ready(message: WorkerMessage): void {
    syncCommPort.on('message', handleMessage);
    syncCommPort.postMessage(message);
    notify();
  }

  const loaders = getOptionValue('--experimental-loader') as string[];
  if (loaders.length === 0) {
    ready(wrapMessage('success'));
  } else {
    PromisePrototypeThen(
      registerAll(loaders),
      () => ready(wrapMessage('success')),
      // An error while a user's loader is parsed or run is thrown and printed there.
      (error: unknown) => ready(wrapMessage('error', error)),
    );
  }
}

/** Registers what `--experimental-loader` names, each through the hooks of those before it. */
async function registerAll(loaders: string[]): Promise<void> {
  const parentURL = pathToFileURL(`${process.cwd()}/`).href;
  for (let i = 0; i < loaders.length; i++) {
    await registerHere(loaders[i], parentURL, undefined);
  }
}
