// Ported from Node.js v26.12.1, lib/internal/worker/messaging.js (MIT: see
// crates/vela-node/LICENSE): `postMessageToThread`. Each worker is linked to the main thread
// by a port, over which a message for any thread goes.

import { isMainThread, threadId as currentThreadId } from 'node:internal/worker';
import { MessageChannel as Channel, type MessagePort } from 'node:internal/worker/io';
import { codes } from 'node:internal/errors';
import { validateNumber } from 'node:internal/validators';

const { Int32Array, ReflectConstruct, SafeMap } = primordials;
// As they were when this loaded, which the program may replace.
const { SharedArrayBuffer: SharedMemory } = globalThis;
const { notify: AtomicsNotify, store: AtomicsStore, waitAsync: AtomicsWaitAsync } = Atomics;
const {
  ERR_WORKER_MESSAGING_ERRORED,
  ERR_WORKER_MESSAGING_FAILED,
  ERR_WORKER_MESSAGING_SAME_THREAD,
  ERR_WORKER_MESSAGING_TIMEOUT,
} = codes;

interface Delivery { source: number; value: unknown; memory: SharedArrayBuffer }
type MainMessage =
  | { type: 'registerMainThreadPort'; threadId: number; port: MessagePort }
  | { type: 'unregisterMainThreadPort'; threadId: number }
  | ({ type: 'sendMessageToWorker'; destination: number; transferList?: unknown[] } & Delivery);
type ThreadMessage = { type: 'receiveMessageFromWorker' } & Delivery;

// Only the main thread's has anything.
const threadsPorts = new SafeMap<number, MessagePort>();

// Only a worker has one.
let mainThreadPort: MessagePort | undefined;

// An Int32 for whether it is done, and one for how it went.
const WORKER_MESSAGING_SHARED_DATA = 2 * 4;
const WORKER_MESSAGING_STATUS_INDEX = 0;
const WORKER_MESSAGING_RESULT_INDEX = 1;

const WORKER_MESSAGING_RESULT_DELIVERED = 0;
const WORKER_MESSAGING_RESULT_NO_LISTENERS = 1;
const WORKER_MESSAGING_RESULT_LISTENER_ERROR = 2;

function answer(memory: SharedArrayBuffer, response: number): void {
  const status = new Int32Array(memory);
  AtomicsStore(status, WORKER_MESSAGING_RESULT_INDEX, response);
  AtomicsStore(status, WORKER_MESSAGING_STATUS_INDEX, 1);
  AtomicsNotify(status, WORKER_MESSAGING_STATUS_INDEX, 1);
}

/** Runs on the main thread. */
function handleMessageFromThread(message: MainMessage): void {
  switch (message.type) {
    case 'registerMainThreadPort': {
      const { threadId, port } = message;
      threadsPorts.set(threadId, port);
      // A new thread registers its own workers over this port: all reach the main one.
      port.on('message', (heard) => handleMessageFromThread(heard as MainMessage));
      port.unref();
      break;
    }
    case 'unregisterMainThreadPort':
      threadsPorts.get(message.threadId)?.close();
      threadsPorts.delete(message.threadId);
      break;
    case 'sendMessageToWorker': {
      const { source, destination, value, transferList, memory } = message;
      sendMessageToWorker(source, destination, value, transferList, memory);
      break;
    }
  }
}

function handleMessageFromMainThread(message: ThreadMessage): void {
  if (message.type === 'receiveMessageFromWorker') {
    receiveMessageFromWorker(message.source, message.value, message.memory);
  }
}

function sendMessageToWorker(
  source: number, destination: number, value: unknown, transferList: unknown[] | undefined, memory: SharedArrayBuffer,
): void {
  if (destination === 0) {
    receiveMessageFromWorker(source, value, memory);
    return;
  }

  const port = threadsPorts.get(destination);
  if (port === undefined) {
    answer(memory, WORKER_MESSAGING_RESULT_NO_LISTENERS);
    return;
  }

  port.postMessage({ type: 'receiveMessageFromWorker', source, destination, value, memory }, transferList);
}

function receiveMessageFromWorker(source: number, value: unknown, memory: SharedArrayBuffer): void {
  let response = WORKER_MESSAGING_RESULT_NO_LISTENERS;
  try {
    if ((process.emit as (event: string, value: unknown, source: number) => boolean).call(process, 'workerMessage', value, source)) {
      response = WORKER_MESSAGING_RESULT_DELIVERED;
    }
  } catch {
    response = WORKER_MESSAGING_RESULT_LISTENER_ERROR;
  }
  answer(memory, response);
}

/** The end a new worker gets of a channel to the main thread. */
function createMainThreadPort(threadId: number): MessagePort {
  const { port1: mainThreadPortToMain, port2: mainThreadPortToThread } = ReflectConstruct(Channel, []) as Channel;
  const registration: MainMessage = { type: 'registerMainThreadPort', threadId, port: mainThreadPortToMain };

  if (isMainThread) {
    handleMessageFromThread(registration);
  } else {
    mainThreadPort?.postMessage(registration, [mainThreadPortToMain]);
  }

  return mainThreadPortToThread;
}

function destroyMainThreadPort(threadId: number): void {
  const unregistration: MainMessage = { type: 'unregisterMainThreadPort', threadId };

  if (isMainThread) {
    handleMessageFromThread(unregistration);
  } else {
    mainThreadPort?.postMessage(unregistration);
  }
}

function setupMainThreadPort(port: MessagePort): void {
  mainThreadPort = port;
  port.on('message', (heard) => handleMessageFromMainThread(heard as ThreadMessage));
  // Never keeps the process up.
  port.unref();
}

async function postMessageToThread(
  threadId: number, value?: unknown, transferList?: unknown[] | number, timeout?: number,
): Promise<void> {
  if (typeof transferList === 'number' && typeof timeout === 'undefined') {
    timeout = transferList;
    transferList = [];
  }

  if (typeof timeout !== 'undefined') {
    validateNumber(timeout, 'timeout', 0);
  }

  if (threadId === currentThreadId) {
    throw new ERR_WORKER_MESSAGING_SAME_THREAD();
  }

  const memory = new SharedMemory(WORKER_MESSAGING_SHARED_DATA);
  const status = new Int32Array(memory);

  const message: MainMessage = {
    type: 'sendMessageToWorker',
    source: currentThreadId,
    destination: threadId,
    value,
    memory,
    transferList: transferList as unknown[] | undefined,
  };

  if (isMainThread) {
    handleMessageFromThread(message);
  } else {
    mainThreadPort?.postMessage(message, transferList as unknown[] | undefined);
  }

  // Asked for after the send, unlike Node's: the main thread answers some at once, and Vela's
  // loop would not stay for a wake of its own, where Node's runs the task it posted.
  const response = await AtomicsWaitAsync(status, WORKER_MESSAGING_STATUS_INDEX, 0, timeout).value;

  if (response === 'timed-out') {
    throw new ERR_WORKER_MESSAGING_TIMEOUT();
  } else if (status[WORKER_MESSAGING_RESULT_INDEX] === WORKER_MESSAGING_RESULT_NO_LISTENERS) {
    throw new ERR_WORKER_MESSAGING_FAILED();
  } else if (status[WORKER_MESSAGING_RESULT_INDEX] === WORKER_MESSAGING_RESULT_LISTENER_ERROR) {
    throw new ERR_WORKER_MESSAGING_ERRORED();
  }
}

export { createMainThreadPort, destroyMainThreadPort, setupMainThreadPort, postMessageToThread };
