// Ported from Node.js v26.12.1, lib/internal/worker/io.js (MIT: see crates/vela-node/LICENSE).

import { defineToStringTag, makeEnumerable } from 'node:internal/util';
import {
  Event,
  EventTarget,
  NodeEventTarget,
  defineEventHandler,
  kCreateEvent,
  kHybridDispatch,
  kNewListener,
  kRemoveListener,
} from 'node:internal/event_target';
import { inspect } from 'node:internal/util/inspect';
import { adjustKeepAlive } from 'vela:node/process';
import { createMessageEvent, type MessageEvent } from 'node:internal/events/websocket';
import { structuredClone } from 'node:internal/structured_clone';
import { messaging_transfer_symbol } from 'node:internal/per_context/domexception';
import { codes } from 'node:internal/errors';
import { validateString } from 'node:internal/validators';
import { setImmediate } from 'node:timers';

const {
  ArrayIsArray,
  ArrayPrototypePush,
  ArrayPrototypeShift,
  ObjectAssign,
  ObjectCreate,
  ObjectDefineProperty,
  SafeMap,
  SafeSet,
  SafeWeakSet,
  String,
} = primordials;

const {
  ERR_CONSTRUCT_CALL_INVALID,
  ERR_CONSTRUCT_CALL_REQUIRED,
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

/** The other end of a port that is in another thread, which is a process. */
export interface RemoteEnd {
  send(value: unknown): void;
  /** Starts to put what arrives on the port, with `enqueueMessageOnPort`. */
  receive(): void;
  close(): void;
}

/** A port on its way to another holder, for `structuredClone` with it in the transfer list. */
export interface PortTransfer {
  closed: boolean;
  /** Its other end is in another thread, which knows this port only: it cannot move. */
  remote: boolean;
  /** What the clone refers to. */
  port: MessagePort;
  /** Gives `port` the other end and what waits here, and closes this one. */
  commit(): void;
}

/** What waits on a port: a message, or that its other end closed. */
type Item = { message: unknown } | null;

// Set while a port is made: the constructor is for this module only, as in Node.
let making: { remote: RemoteEnd | null } | null = null;

let entangle: (port1: MessagePort, port2: MessagePort) => void;
let enqueue: (port: MessagePort, item: Item) => void;
let take: (port: MessagePort) => Item | undefined;
let closePort: (port: MessagePort) => void;
let deliver: (port: MessagePort) => void;
let move: (from: MessagePort, to: MessagePort) => void;

export class MessagePort extends NodeEventTarget {
  static {
    entangle = (port1, port2) => {
      port1.#peer = port2;
      port2.#peer = port1;
    };
    enqueue = (port, item) => {
      if (port.#closed) return;
      ArrayPrototypePush(port.#queue, item);
      // A callback for each, so that ticks and promise jobs run in between.
      if (port.#receiving || port.#queue[0] === null) setImmediate(deliver, port);
    };
    take = (port) => {
      const item = ArrayPrototypeShift(port.#queue);
      if (item === null) closePort(port);
      return item;
    };
    deliver = (port) => {
      if (port.#closed || port.#queue.length === 0 || (!port.#receiving && port.#queue[0] !== null)) return;
      const item = take(port);
      if (item) port[kHybridDispatch](item.message, 'message');
    };
    move = (from, to) => {
      const peer = from.#peer;
      if (peer !== null) {
        entangle(to, peer);
        from.#peer = null;
      }
      to.#queue = from.#queue;
      if (to.#queue[0] === null) setImmediate(deliver, to);
      closePort(from);
    };
    closePort = (port) => {
      if (port.#closed) return;
      port.#closed = true;
      port.#queue = [];
      port.#keepAlive();
      const peer = port.#peer;
      port.#peer = null;
      if (peer !== null && !peer.#closed) enqueue(peer, null);
      // Node's comes when the loop closes handles, after its immediates.
      setImmediate(() => {
        setImmediate(() => port.dispatchEvent(new MessagePortCloseEvent()));
      });
    };
  }

  #peer: MessagePort | null = null;
  #remote: RemoteEnd | null;
  #queue: Item[] = [];
  #closed = false;
  #receiving = false;
  #refed = false;
  // Whether it keeps the program running now.
  #held = false;

  constructor() {
    if (making === null) throw new ERR_CONSTRUCT_CALL_INVALID();
    super();
    this.#remote = making.remote;
  }

  #keepAlive(): void {
    const held = this.#refed && !this.#closed;
    if (held === this.#held) return;
    this.#held = held;
    adjustKeepAlive(held ? 1 : -1);
  }

  // Node's `setupPortReferencing`: it keeps the program running while it has listeners.
  [kNewListener](size: number, type: string, listener: unknown, once: boolean | undefined,
                 capture: boolean | undefined, passive: boolean | undefined, weak: object | undefined): void {
    if (type === 'message' && size === 1) {
      this.ref();
      this.start();
    }
    super[kNewListener](size, type, listener, once, capture, passive, weak);
  }

  [kRemoveListener](size: number, type: string, listener: unknown, capture: boolean): void {
    if (type === 'message' && size === 0) {
      this.#receiving = false;
      this.unref();
    }
    super[kRemoveListener](size, type, listener, capture);
  }

  [kCreateEvent](nodeValue: unknown, type: string): Event {
    if (type !== 'message' && type !== 'messageerror') return super[kCreateEvent](nodeValue, type);
    return createMessageEvent(nodeValue);
  }

  // `length` is 0, as Node's function is native.
  postMessage(...args: [value?: unknown, optionsOrTransferList?: Iterable<unknown> | { transfer?: Iterable<unknown> }]): void {
    if (args.length === 0) throw new ERR_MISSING_ARGS('value');
    if (this.#closed) return;
    const value = args[0];
    const optionsOrTransferList = args[1];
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
    // Sent to its own other end: the channel is gone, and the message with it.
    let lost = false;
    if (transferList) {
      for (let i = 0; i < transferList.length; i++) {
        const item = transferList[i];
        if (item === this) throw new DOMException('Transfer list contains source port', 'DataCloneError');
        if (this.#peer !== null && item === this.#peer) lost = true;
        // A port cannot move to another thread, which is a process.
        if (this.#remote !== null && item instanceof MessagePort) {
          throw new DOMException('Found invalid value in transferList.', 'DataCloneError');
        }
      }
    }
    if (typeof value === 'object' && value !== null && uncloneableObjects.has(value)) {
      throw new DOMException('Object could not be cloned.', 'DataCloneError');
    }
    const cloned = transferList === undefined
      ? structuredClone(value)
      : structuredClone(value, { transfer: transferList as Iterable<ArrayBuffer | MessagePort> });
    if (lost) return;
    if (this.#remote !== null) {
      this.#remote.send(cloned);
    } else if (this.#peer !== null) {
      enqueue(this.#peer, { message: cloned });
    }
  }

  [messaging_transfer_symbol](): PortTransfer | undefined {
    if (!(#closed in this)) return undefined;
    const port = createPort(null);
    return { closed: this.#closed, remote: this.#remote !== null, port, commit: () => move(this, port) };
  }

  start(): void {
    if (this.#closed || this.#receiving) return;
    this.#receiving = true;
    for (let i = 0; i < this.#queue.length; i++) setImmediate(deliver, this);
    this.#remote?.receive();
  }

  ref(): void {
    this.#refed = true;
    this.#keepAlive();
  }

  unref(): void {
    this.#refed = false;
    this.#keepAlive();
  }

  declare onmessage: ((ev: MessageEvent) => void) | null;
  declare onmessageerror: ((ev: MessageEvent) => void) | null;
  declare hasRef: () => boolean;
  declare close: (callback?: () => void) => void;

  static {
    // Here for their places among the members.
    MessagePort.prototype.hasRef = function hasRef(this: MessagePort): boolean {
      return this.#held;
    };
    defineEventHandler(MessagePort.prototype, 'message');
    defineEventHandler(MessagePort.prototype, 'messageerror');
    ObjectDefineProperty(MessagePort.prototype, inspect.custom, {
      __proto__: null,
      value: function inspect(this: MessagePort): object {
        // What this returns, which `inspect` shows in turn.
        if (!(#closed in this)) return this;
        const shown: object = ObjectCreate(MessagePort.prototype);
        return ObjectAssign(shown, this.#closed ? { active: false } : { active: true, refed: this.#refed }, this);
      },
    });
    MessagePort.prototype.close = function close(this: MessagePort, callback?: () => void): void {
      if (typeof callback === 'function') this.once('close', callback);
      if (!this.#closed) this.#remote?.close();
      closePort(this);
    };
  }
}

class MessagePortCloseEvent extends Event {
  constructor() {
    super('close');
  }
}

/** A port whose other end is `remote`, or none yet. */
export function createPort(remote: RemoteEnd | null): MessagePort {
  making = { remote };
  try {
    return new MessagePort();
  } finally {
    making = null;
  }
}

export function MessageChannel(this: MessageChannel): void {
  if (new.target === undefined) throw new ERR_CONSTRUCT_CALL_REQUIRED('MessageChannel');
  this.port1 = createPort(null);
  this.port2 = createPort(null);
  entangle(this.port1, this.port2);
}

export interface MessageChannel {
  port1: MessagePort;
  port2: MessagePort;
}

export function receiveMessageOnPort(port: MessagePort): { message: unknown } | undefined {
  if (!(port instanceof MessagePort)) {
    const error = new TypeError('The "port" argument must be a MessagePort instance') as TypeError & { code: string };
    error.code = 'ERR_INVALID_ARG_TYPE';
    throw error;
  }
  return take(port) ?? undefined;
}

const broadcastChannels = new SafeMap<string, Set<BroadcastChannel>>();

export class BroadcastChannel extends EventTarget {
  #name: string;
  #closed = false;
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
    if (this.#closed) {
      const err = new Error('BroadcastChannel is closed') as Error & { code?: string };
      err.code = 'ERR_INVALID_STATE';
      throw err;
    }
    const set = broadcastChannels.get(this.#name);
    if (!set) return;
    const targets: BroadcastChannel[] = [];
    set.forEach((ch) => {
      if (ch !== this && !ch.#closed) {
        ArrayPrototypePush(targets, ch);
      }
    });
    for (let i = 0; i < targets.length; i++) {
      const target = targets[i];
      const cloned = structuredClone(message);
      setImmediate(() => {
        if (target.#closed) return;
        const ev = createMessageEvent(cloned);
        if (typeof target.#onmessage === 'function') {
          target.#onmessage.call(target, ev);
        }
        target.dispatchEvent(ev);
      });
    }
  }

  close(): void {
    if (this.#closed) return;
    this.#closed = true;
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

  [inspect.custom](depth: number, options: object): unknown {
    if (depth < 0) return 'BroadcastChannel';
    return `BroadcastChannel ${inspect({ name: this.#name, active: !this.#closed }, { ...options, depth: null })}`;
  }
}

export function moveMessagePortToContext(port: MessagePort): MessagePort {
  if (!(port instanceof MessagePort)) {
    throw new ERR_INVALID_ARG_TYPE('port', 'MessagePort', port);
  }
  return port;
}

/** Puts `message`, from its remote end, on `port`. */
export function enqueueMessageOnPort(port: MessagePort, message: unknown): void {
  enqueue(port, { message });
}

/** Closes `port`, whose remote end is gone. */
export function closeMessagePort(port: MessagePort): void {
  closePort(port);
}

defineToStringTag(MessageChannel, 'MessageChannel');
defineToStringTag(MessagePort, 'MessagePort');
defineToStringTag(BroadcastChannel, 'BroadcastChannel');
makeEnumerable(MessagePort.prototype, ['hasRef', 'postMessage', 'ref', 'start', 'unref']);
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