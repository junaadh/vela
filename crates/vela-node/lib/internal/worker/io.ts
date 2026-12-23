// Ported from Node.js v26.12.1, lib/internal/worker/io.js (MIT: see crates/vela-node/LICENSE).

import { defineToStringTag, makeEnumerable } from 'node:internal/util';
import { EventTarget } from 'node:internal/event_target';
import { createMessageEvent, type MessageEvent } from 'node:internal/events/websocket';
import { structuredClone } from 'node:internal/structured_clone';
import { codes } from 'node:internal/errors';
import { validateFunction, validateString } from 'node:internal/validators';
import { setImmediate, clearImmediate } from 'node:timers';

const {
  ArrayIsArray,
  ArrayPrototypePush,
  SafeMap,
  SafeSet,
  SafeWeakSet,
  String,
  SymbolDispose,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
  ERR_MISSING_ARGS,
} = codes;

function transferTypeError(message: string): TypeError {
  const error = new TypeError(message) as TypeError & { code: string };
  error.code = 'ERR_INVALID_ARG_TYPE';
  return error;
}

function iterableList(value: unknown, message: string): unknown[] {
  try {
    return Array.from(value as Iterable<unknown>);
  } catch {
    throw transferTypeError(message);
  }
}

const untransferableObjects = new SafeWeakSet<object>();
const uncloneableObjects = new SafeWeakSet<object>();

export function markAsUntransferable(value: unknown): void {
  if ((typeof value === 'object' && value !== null) || typeof value === 'function') {
    untransferableObjects.add(value as object);
  }
}

export function isMarkedAsUntransferable(value: unknown): boolean {
  if ((typeof value === 'object' && value !== null) || typeof value === 'function') {
    return untransferableObjects.has(value as object);
  }
  return false;
}

export function markAsUncloneable(value: unknown): void {
  if ((typeof value === 'object' && value !== null) || typeof value === 'function') {
    uncloneableObjects.add(value as object);
  }
}

type NodeListener = (...args: unknown[]) => void;

export class MessagePort extends EventTarget {
  _peer: MessagePort | null = null;
  _queue: Array<{ message: unknown }> = [];
  _closed = false;
  _started = false;
  _onmessage: ((ev: MessageEvent) => void) | null = null;
  _onmessageerror: ((ev: MessageEvent) => void) | null = null;
  _nodeListeners = new SafeMap<string, Set<{ fn: NodeListener; once: boolean }>>();
  _customSend: ((value: unknown) => void) | null = null;
  _drainTimer: ReturnType<typeof setImmediate> | null = null;

  get onmessage(): ((ev: MessageEvent) => void) | null {
    return this._onmessage;
  }

  set onmessage(fn: ((ev: MessageEvent) => void) | null) {
    this._onmessage = typeof fn === 'function' ? fn : null;
    if (this._onmessage) {
      this.start();
    }
  }

  get onmessageerror(): ((ev: MessageEvent) => void) | null {
    return this._onmessageerror;
  }

  set onmessageerror(fn: ((ev: MessageEvent) => void) | null) {
    this._onmessageerror = typeof fn === 'function' ? fn : null;
  }

  on(event: string, listener: NodeListener): this {
    validateFunction(listener, 'listener');
    let set = this._nodeListeners.get(event);
    if (!set) {
      set = new SafeSet();
      this._nodeListeners.set(event, set);
    }
    set.add({ fn: listener, once: false });
    if (event === 'message') {
      this.start();
    }
    return this;
  }

  addListener(event: string, listener: NodeListener): this {
    return this.on(event, listener);
  }

  once(event: string, listener: NodeListener): this {
    validateFunction(listener, 'listener');
    let set = this._nodeListeners.get(event);
    if (!set) {
      set = new SafeSet();
      this._nodeListeners.set(event, set);
    }
    set.add({ fn: listener, once: true });
    if (event === 'message') {
      this.start();
    }
    return this;
  }

  off(event: string, listener: NodeListener): this {
    return this.removeListener(event, listener);
  }

  removeListener(event: string, listener: NodeListener): this {
    const set = this._nodeListeners.get(event);
    if (!set) return this;
    set.forEach((entry) => {
      if (entry.fn === listener) {
        set.delete(entry);
      }
    });
    return this;
  }

  removeAllListeners(event?: string): this {
    if (event === undefined) {
      this._nodeListeners.clear();
    } else {
      this._nodeListeners.delete(event);
    }
    return this;
  }

  listenerCount(event: string): number {
    return this._nodeListeners.get(event)?.size ?? 0;
  }

  emit(event: string, ...args: unknown[]): boolean {
    const set = this._nodeListeners.get(event);
    if (!set || set.size === 0) return false;
    const copy: Array<{ fn: NodeListener; once: boolean }> = [];
    set.forEach((entry) => ArrayPrototypePush(copy, entry));
    for (let i = 0; i < copy.length; i++) {
      const entry = copy[i];
      if (entry.once) {
        set.delete(entry);
      }
      entry.fn.apply(this, args);
    }
    return true;
  }

  start(): void {
    if (this._closed) return;
    this._started = true;
    if (this._queue.length > 0) {
      scheduleDrain(this);
    }
  }

  postMessage(value: unknown, optionsOrTransferList?: Iterable<unknown> | { transfer?: Iterable<unknown> }): void {
    if (this._closed) return;
    let transferList: unknown[] | undefined;
    // Node ignores a null or undefined transfer list (`GetTransferList`).
    if (optionsOrTransferList !== undefined && optionsOrTransferList !== null) {
      if (ArrayIsArray(optionsOrTransferList)) {
        transferList = optionsOrTransferList;
      } else if (typeof optionsOrTransferList === 'object' && optionsOrTransferList !== null) {
        const symIter = (optionsOrTransferList as Record<symbol, unknown>)[Symbol.iterator];
        if (typeof symIter === 'function') {
          transferList = iterableList(optionsOrTransferList, 'Optional transferList argument must be an iterable');
        } else if ('transfer' in optionsOrTransferList && optionsOrTransferList.transfer !== undefined) {
          const t = optionsOrTransferList.transfer;
          if (ArrayIsArray(t)) {
            transferList = t;
          } else if (t !== null && typeof t === 'object' && typeof t[Symbol.iterator] === 'function') {
            transferList = iterableList(t, 'Optional options.transfer argument must be an iterable');
          } else {
            throw transferTypeError('Optional options.transfer argument must be an iterable');
          }
        }
      } else {
        throw transferTypeError('Optional transferList argument must be an iterable');
      }
    }
    if (transferList) {
      for (let i = 0; i < transferList.length; i++) {
        if (isMarkedAsUntransferable(transferList[i])) {
          const err = new Error('Cannot transfer object of unsupported type.') as Error & { code?: string };
          err.code = 'ERR_TRANSFERRING_EXTERNALIZED_SHAREDARRAYBUFFER';
          throw err;
        }
      }
    }
    if (typeof value === 'object' && value !== null && uncloneableObjects.has(value)) {
      throw new DOMException('Object could not be cloned.', 'DataCloneError');
    }
    const cloned = transferList === undefined
      ? structuredClone(value)
      : structuredClone(value, { transfer: transferList as Iterable<ArrayBuffer> });
    if (this._customSend) {
      this._customSend(cloned);
      return;
    }
    if (this._peer && !this._peer._closed) {
      enqueueMessageOnPort(this._peer, cloned);
    }
  }

  close(callback?: () => void): void {
    if (this._closed) {
      if (typeof callback === 'function') process.nextTick(callback);
      return;
    }
    this._closed = true;
    if (this._drainTimer !== null) {
      clearImmediate(this._drainTimer);
      this._drainTimer = null;
    }
    const peer = this._peer;
    this._peer = null;
    if (peer && peer._peer === this) {
      peer._peer = null;
    }
    if (typeof callback === 'function') {
      this.once('close', callback);
    }
    process.nextTick(() => {
      this.emit('close');
    });
  }

  _refed = true;

  ref(): this {
    this._refed = true;
    return this;
  }

  unref(): this {
    this._refed = false;
    return this;
  }

  hasRef(): boolean {
    return this._refed && !this._closed;
  }

  [SymbolDispose](): void {
    this.close();
  }
}

export class MessageChannel {
  port1: MessagePort;
  port2: MessagePort;

  constructor() {
    this.port1 = new MessagePort();
    this.port2 = new MessagePort();
    this.port1._peer = this.port2;
    this.port2._peer = this.port1;
  }
}

export function receiveMessageOnPort(port: MessagePort): { message: unknown } | undefined {
  if (!(port instanceof MessagePort)) {
    throw new ERR_INVALID_ARG_TYPE('port', 'MessagePort', port);
  }
  if (port._queue.length === 0) {
    return undefined;
  }
  return port._queue.shift();
}

const broadcastChannels = new SafeMap<string, Set<BroadcastChannel>>();

export class BroadcastChannel extends EventTarget {
  #name: string;
  _closed = false;
  #onmessage: ((ev: MessageEvent) => void) | null = null;
  #onmessageerror: ((ev: MessageEvent) => void) | null = null;

  constructor(name: string) {
    if (arguments.length === 0) {
      throw new ERR_MISSING_ARGS('name');
    }
    super();
    this.#name = String(name);
    let set = broadcastChannels.get(this.#name);
    if (!set) {
      set = new SafeSet();
      broadcastChannels.set(this.#name, set);
    }
    set.add(this);
  }

  get name(): string {
    return this.#name;
  }

  get onmessage(): ((ev: MessageEvent) => void) | null {
    return this.#onmessage;
  }

  set onmessage(fn: ((ev: MessageEvent) => void) | null) {
    this.#onmessage = typeof fn === 'function' ? fn : null;
  }

  get onmessageerror(): ((ev: MessageEvent) => void) | null {
    return this.#onmessageerror;
  }

  set onmessageerror(fn: ((ev: MessageEvent) => void) | null) {
    this.#onmessageerror = typeof fn === 'function' ? fn : null;
  }

  postMessage(message: unknown): void {
    if (this._closed) {
      const err = new Error('BroadcastChannel is closed') as Error & { code?: string };
      err.code = 'ERR_INVALID_STATE';
      throw err;
    }
    const set = broadcastChannels.get(this.#name);
    if (!set) return;
    const targets: BroadcastChannel[] = [];
    set.forEach((ch) => {
      if (ch !== this && !ch._closed) {
        ArrayPrototypePush(targets, ch);
      }
    });
    for (let i = 0; i < targets.length; i++) {
      const target = targets[i];
      const cloned = structuredClone(message);
      setImmediate(() => {
        if (target._closed) return;
        const ev = createMessageEvent(cloned);
        if (typeof target.#onmessage === 'function') {
          target.#onmessage.call(target, ev);
        }
        target.dispatchEvent(ev);
      });
    }
  }

  close(): void {
    if (this._closed) return;
    this._closed = true;
    const set = broadcastChannels.get(this.#name);
    if (set) {
      set.delete(this);
      if (set.size === 0) {
        broadcastChannels.delete(this.name);
      }
    }
  }

  ref(): this {
    return this;
  }

  unref(): this {
    return this;
  }

  [SymbolDispose](): void {
    this.close();
  }
}

export function moveMessagePortToContext(port: MessagePort): MessagePort {
  if (!(port instanceof MessagePort)) {
    throw new ERR_INVALID_ARG_TYPE('port', 'MessagePort', port);
  }
  return port;
}

/** Puts `message` on `port`'s queue. Node's `MessagePort` keeps this off the prototype. */
export function enqueueMessageOnPort(port: MessagePort, message: unknown): void {
  if (port._closed) return;
  ArrayPrototypePush(port._queue, { message });
  if (port._started) {
    scheduleDrain(port);
  }
}

function scheduleDrain(port: MessagePort): void {
  if (port._drainTimer !== null || port._closed || !port._started) return;
  port._drainTimer = setImmediate(() => {
    port._drainTimer = null;
    drainPort(port);
  });
}

function drainPort(port: MessagePort): void {
  while (port._started && !port._closed && port._queue.length > 0) {
    const item = port._queue.shift()!;
    const ev = createMessageEvent(item.message);
    if (port._onmessage) {
      port._onmessage.call(port, ev);
    }
    port.dispatchEvent(ev);
    port.emit('message', item.message);
  }
}

defineToStringTag(MessageChannel, 'MessageChannel');
defineToStringTag(MessagePort, 'MessagePort');
defineToStringTag(BroadcastChannel, 'BroadcastChannel');
makeEnumerable(MessagePort.prototype, ['close', 'hasRef', 'onmessage', 'onmessageerror', 'postMessage', 'ref', 'start', 'unref']);
makeEnumerable(BroadcastChannel.prototype, ['close', 'name', 'onmessage', 'onmessageerror', 'postMessage']);

export default {
  MessageChannel,
  MessagePort,
  BroadcastChannel,
  receiveMessageOnPort,
  markAsUntransferable,
  isMarkedAsUntransferable,
  markAsUncloneable,
  moveMessagePortToContext,
};
