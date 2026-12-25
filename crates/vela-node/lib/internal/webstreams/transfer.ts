// Ported from Node.js v26.12.1, lib/internal/webstreams/transfer.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types and ES module imports and exports in place of
// `require` and `module.exports`.

const {
  PromiseResolve,
  PromiseWithResolvers,
} = primordials;

import { kState, setPromiseHandled, type PromiseRecord } from 'node:internal/webstreams/util';
import { DOMException } from 'node:internal/per_context/domexception';
import type { MessagePort } from 'node:internal/worker/io';
import {
  ReadableStream,
  readableStreamDefaultControllerEnqueue,
  readableStreamDefaultControllerClose,
  readableStreamDefaultControllerError,
  readableStreamPipeTo,
  type ReadableStreamDefaultController,
} from 'node:internal/webstreams/readablestream';
import {
  WritableStream,
  writableStreamDefaultControllerErrorIfNeeded,
  type WritableStreamDefaultController,
} from 'node:internal/webstreams/writablestream';
import assert from 'node:internal/assert';

/** What the two ends tell each other. */
interface Control {
  type: 'pull' | 'chunk' | 'close' | 'error';
  value?: unknown;
}

interface SourceState {
  port: MessagePort;
  controller: ReadableStreamDefaultController | undefined;
  unref: boolean;
}

interface SinkState {
  port: MessagePort;
  controller: WritableStreamDefaultController | undefined;
  backpressurePromise: Partial<PromiseRecord<void>> | undefined;
  unref: boolean;
}

class CrossRealmTransformReadableSource {
  declare [kState]: SourceState;

  constructor(port: MessagePort, unref: boolean) {
    this[kState] = {
      port,
      controller: undefined,
      unref,
    };

    port.onmessage = ({ data }) => {
      const controller = this[kState].controller!;
      const {
        type,
        value,
      } = data as Control;
      switch (type) {
        case 'chunk':
          readableStreamDefaultControllerEnqueue(
            controller,
            value);
          break;
        case 'close':
          readableStreamDefaultControllerClose(controller);
          port.close();
          break;
        case 'error':
          readableStreamDefaultControllerError(controller, value);
          port.close();
          break;
      }
    };

    port.onmessageerror = () => {
      const error = new DOMException(
        'Internal transferred ReadableStream error',
        'DataCloneError');
      port.postMessage({ type: 'error', value: error });
      readableStreamDefaultControllerError(
        this[kState].controller!,
        error);
      port.close();
    };

    port.unref();
  }

  start(controller: unknown): void {
    this[kState].controller = controller as ReadableStreamDefaultController;
  }

  async pull(): Promise<void> {
    if (this[kState].unref) {
      this[kState].unref = false;
      this[kState].port.ref();
    }
    this[kState].port.postMessage({ type: 'pull' });
  }

  async cancel(reason: unknown): Promise<void> {
    try {
      this[kState].port.postMessage({ type: 'error', value: reason });
    } catch (error) {
      this[kState].port.postMessage({ type: 'error', value: error });
      throw error;
    } finally {
      this[kState].port.close();
    }
  }
}

class CrossRealmTransformWritableSink {
  declare [kState]: SinkState;

  constructor(port: MessagePort, unref: boolean) {
    this[kState] = {
      port,
      controller: undefined,
      backpressurePromise: PromiseWithResolvers<void>(),
      unref,
    };

    port.onmessage = ({ data }) => {
      assert(typeof data === 'object');
      const {
        type,
        value,
      } = { ...(data as Control) };
      assert(typeof type === 'string');
      switch (type) {
        case 'pull':
          if (this[kState].backpressurePromise !== undefined)
            this[kState].backpressurePromise.resolve!();
          this[kState].backpressurePromise = undefined;
          break;
        case 'error':
          writableStreamDefaultControllerErrorIfNeeded(
            this[kState].controller!,
            value);
          if (this[kState].backpressurePromise !== undefined)
            this[kState].backpressurePromise.resolve!();
          this[kState].backpressurePromise = undefined;
          break;
      }
    };
    port.onmessageerror = () => {
      const error = new DOMException(
        'Internal transferred ReadableStream error',
        'DataCloneError');
      port.postMessage({ type: 'error', value: error });
      writableStreamDefaultControllerErrorIfNeeded(
        this[kState].controller!,
        error);
      port.close();
    };

    port.unref();
  }

  start(controller: WritableStreamDefaultController): void {
    this[kState].controller = controller;
  }

  async write(chunk: unknown): Promise<void> {
    if (this[kState].unref) {
      this[kState].unref = false;
      this[kState].port.ref();
    }
    if (this[kState].backpressurePromise === undefined) {
      this[kState].backpressurePromise = {
        promise: PromiseResolve(),
        resolve: undefined,
        reject: undefined,
      };
    }
    await this[kState].backpressurePromise.promise;
    this[kState].backpressurePromise = PromiseWithResolvers<void>();
    try {
      this[kState].port.postMessage({ type: 'chunk', value: chunk });
    } catch (error) {
      this[kState].port.postMessage({ type: 'error', value: error });
      this[kState].port.close();
      throw error;
    }
  }

  close(): void {
    this[kState].port.postMessage({ type: 'close' });
    this[kState].port.close();
  }

  abort(reason: unknown): void {
    try {
      this[kState].port.postMessage({ type: 'error', value: reason });
    } catch (error) {
      this[kState].port.postMessage({ type: 'error', value: error });
      throw error;
    } finally {
      this[kState].port.close();
    }
  }
}

function newCrossRealmReadableStream(writable: WritableStream, port: MessagePort): { readable: ReadableStream; promise: Promise<unknown> } {
  // MessagePort should always be unref.
  // There is a problem with the process not terminating.
  // https://github.com/nodejs/node/issues/44985
  const readable = new ReadableStream(new CrossRealmTransformReadableSource(port, false));

  const promise = readableStreamPipeTo(readable, writable, false, false, false, undefined);

  setPromiseHandled(promise);

  return {
    readable,
    promise,
  };
}

function newCrossRealmWritableSink(readable: ReadableStream, port: MessagePort): { writable: WritableStream; promise: Promise<unknown> } {
  // MessagePort should always be unref.
  // There is a problem with the process not terminating.
  // https://github.com/nodejs/node/issues/44985
  const writable = new WritableStream(new CrossRealmTransformWritableSink(port, false));

  const promise = readableStreamPipeTo(readable, writable, false, false, false, undefined);

  setPromiseHandled(promise);

  return {
    writable,
    promise,
  };
}

export {
  newCrossRealmReadableStream,
  newCrossRealmWritableSink,
  CrossRealmTransformWritableSink,
  CrossRealmTransformReadableSource,
};
