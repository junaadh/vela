// Ported from Node.js v26.12.1, lib/internal/worker/io.js (MIT: see crates/vela-node/LICENSE).

import { customInspectSymbol, defineToStringTag, makeEnumerable } from 'node:internal/util';
import {
  EventTarget,
  NodeEventTarget,
  defineEventHandler,
  kCreateEvent,
  kNewListener,
  kRemoveListener,
} from 'node:internal/event_target';
import { inspect } from 'node:util';
import { createMessageEvent, type MessageEvent } from 'node:internal/events/websocket';
import { structuredClone } from 'node:internal/structured_clone';
import { codes } from 'node:internal/errors';
import { setImmediate, clearImmediate } from 'node:timers';

const {
  ArrayIsArray,
  ArrayPrototypePush,
  FunctionPrototypeCall,
  ObjectAssign,
  ObjectDefineProperties,
  ObjectDefineProperty,
  ObjectSetPrototypeOf,
  ReflectConstruct,
  SafeMap,
  SafeSet,
  SafeWeakSet,
  String,
  Symbol,
  SymbolIterator,
} = primordials;

const {
  ERR_CONSTRUCT_CALL_INVALID,
  ERR_CONSTRUCT_CALL_REQUIRED,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_THIS,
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

/** What a port keeps off itself and its prototype, as Node keeps it in C++. */
interface PortState {
  peer: MessagePort | null;
  queue: Array<{ message: unknown }>;
  closed: boolean;
  started: boolean;
  refed: boolean;
  /** Where a message goes instead of to the peer: a worker's channel to its parent. */
  send: ((value: unknown) => void) | null;
  drain: ReturnType<typeof setImmediate> | null;
}

const kPort: unique symbol = Symbol('kPort') as typeof kPort;
const oninit: unique symbol = Symbol('oninit') as typeof oninit;
const handle_onclose: unique symbol = Symbol('handle_onclose') as typeof handle_onclose;

export interface MessagePort extends NodeEventTarget {
  [kPort]: PortState;
  [oninit](): void;
  [handle_onclose](): void;
  [kNewListener]: typeof portListenerAdded;
  [kRemoveListener]: typeof portListenerRemoved;
  onmessage: ((ev: MessageEvent) => void) | null;
  onmessageerror: ((ev: MessageEvent) => void) | null;
  postMessage(value: unknown, optionsOrTransferList?: Iterable<unknown> | { transfer?: Iterable<unknown> }): void;
  start(): void;
  close(callback?: () => void): void;
  ref(): void;
  unref(): void;
  hasRef(): boolean;
}

interface PortConstructor {
  new (): MessagePort;
  prototype: MessagePort;
}

// A port starts with its first `message` listener and stops with its last. Each port
// has these as its own, as Node's does.
function portListenerAdded(this: MessagePort, size: number, type: string, ...rest: unknown[]): void {
  FunctionPrototypeCall(NodeEventTarget.prototype[kNewListener], this, size, type, ...rest);
  if (type === 'message' && size === 1) {
    this.ref();
    this.start();
  }
}

function portListenerRemoved(this: MessagePort, size: number, type: string): void {
  if (type === 'message' && size === 0) {
    stateOf(this).started = false;
    this.unref();
  }
}

function illegalPort(): never {
  throw new ERR_CONSTRUCT_CALL_INVALID();
}
ObjectDefineProperty(illegalPort, 'name', { __proto__: null, value: 'MessagePort' });
export const MessagePort = illegalPort as Function as PortConstructor;

ObjectSetPrototypeOf(MessagePort, NodeEventTarget);
ObjectSetPrototypeOf(MessagePort.prototype, NodeEventTarget.prototype);

export function createMessagePort(): MessagePort {
  const port = ReflectConstruct(NodeEventTarget, [], MessagePort) as MessagePort;
  port[oninit]();
  return port;
}

function stateOf(port: MessagePort): PortState {
  const state = port[kPort];
  if (state === undefined) throw new ERR_INVALID_THIS('MessagePort');
  return state;
}

export function setPortSender(port: MessagePort, send: (value: unknown) => void): void {
  stateOf(port).send = send;
}

export function isPortClosed(port: MessagePort): boolean {
  return stateOf(port).closed;
}

function postMessageOnPort(
  port: MessagePort, value: unknown, optionsOrTransferList: unknown,
): void {
  const state = stateOf(port);
  if (state.closed) return;
  let transferList: unknown[] | undefined;
  // Node ignores a null or undefined transfer list (`GetTransferList`).
  if (optionsOrTransferList !== undefined && optionsOrTransferList !== null) {
    if (ArrayIsArray(optionsOrTransferList)) {
      transferList = optionsOrTransferList;
    } else if (typeof optionsOrTransferList === 'object') {
      const options = optionsOrTransferList as { [SymbolIterator]?: unknown; transfer?: unknown };
      if (typeof options[SymbolIterator] === 'function') {
        transferList = iterableList(options, 'Optional transferList argument must be an iterable');
      } else if ('transfer' in options && options.transfer !== undefined) {
        const t = options.transfer as { [SymbolIterator]?: unknown } | null;
        if (ArrayIsArray(t)) {
          transferList = t;
        } else if (t !== null && typeof t === 'object' && typeof t[SymbolIterator] === 'function') {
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
  if (state.send) {
    state.send(cloned);
    return;
  }
  if (state.peer && !stateOf(state.peer).closed) {
    enqueueMessageOnPort(state.peer, cloned);
  }
}

function closePort(port: MessagePort, callback: unknown): void {
  const state = stateOf(port);
  if (state.closed) {
    if (typeof callback === 'function') process.nextTick(callback as () => void);
    return;
  }
  state.closed = true;
  if (state.drain !== null) {
    clearImmediate(state.drain);
    state.drain = null;
  }
  const peer = state.peer;
  state.peer = null;
  if (peer && stateOf(peer).peer === port) {
    stateOf(peer).peer = null;
  }
  if (typeof callback === 'function') {
    port.once('close', callback as () => void);
  }
  process.nextTick(() => port[handle_onclose]());
}

// The port's own members, in the order of Node's prototype.
const portMethods = {
  postMessage(this: MessagePort, ...args: unknown[]): void {
    if (args.length === 0) throw new ERR_MISSING_ARGS('value');
    postMessageOnPort(this, args[0], args[1]);
  },
  start(this: MessagePort): void {
    const state = stateOf(this);
    if (state.closed) return;
    state.started = true;
    if (state.queue.length > 0) {
      scheduleDrain(this);
    }
  },
  ref(this: MessagePort): void {
    stateOf(this).refed = true;
  },
  unref(this: MessagePort): void {
    stateOf(this).refed = false;
  },
};
ObjectDefineProperties(MessagePort.prototype, {
  postMessage: { __proto__: null, value: portMethods.postMessage, writable: true, enumerable: true, configurable: true },
  start: { __proto__: null, value: portMethods.start, writable: true, enumerable: true, configurable: true },
  ref: { __proto__: null, value: portMethods.ref, writable: true, enumerable: true, configurable: true },
  unref: { __proto__: null, value: portMethods.unref, writable: true, enumerable: true, configurable: true },
  // Plain functions, which have a `prototype` as Node's do.
  hasRef: {
    __proto__: null,
    value: function hasRef(this: MessagePort) {
      const state = stateOf(this);
      return state.refed && !state.closed;
    },
    writable: true,
    enumerable: true,
    configurable: true,
  },
  close: {
    __proto__: null,
    value: function close(this: MessagePort, callback: unknown) {
      closePort(this, callback);
    },
    writable: true,
    enumerable: true,
    configurable: true,
  },
  [kCreateEvent]: {
    __proto__: null,
    value: { [kCreateEvent]: function (this: MessagePort, data: unknown, type: string) {
      if (type !== 'message') {
        return FunctionPrototypeCall(NodeEventTarget.prototype[kCreateEvent], this, data, type);
      }
      return createMessageEvent(data);
    } }[kCreateEvent],
  },
  [oninit]: {
    __proto__: null,
    value: function oninit(this: MessagePort) {
      this[kPort] = {
        peer: null, queue: [], closed: false, started: false, refed: false, send: null, drain: null,
      };
      this[kNewListener] = portListenerAdded;
      this[kRemoveListener] = portListenerRemoved;
    },
    enumerable: true,
  },
  [handle_onclose]: {
    __proto__: null,
    value: function onclose(this: MessagePort) {
      this.emit('close');
    },
  },
  [customInspectSymbol]: {
    __proto__: null,
    value: function inspect(this: MessagePort) {
      const state = this[kPort];
      if (state === undefined) return this;
      return ObjectAssign(
        { __proto__: MessagePort.prototype },
        { active: true, refed: state.refed && !state.closed },
      );
    },
  },
});
defineEventHandler(MessagePort.prototype, 'message');
defineEventHandler(MessagePort.prototype, 'messageerror');

export function MessageChannel(this: MessageChannel): void {
  if (new.target === undefined) throw new ERR_CONSTRUCT_CALL_REQUIRED('MessageChannel');
  this.port1 = createMessagePort();
  this.port2 = createMessagePort();
  this.port1[kPort].peer = this.port2;
  this.port2[kPort].peer = this.port1;
}

export interface MessageChannel {
  port1: MessagePort;
  port2: MessagePort;
}

export function receiveMessageOnPort(port: MessagePort): { message: unknown } | undefined {
  if (!(port instanceof MessagePort)) {
    throw new ERR_INVALID_ARG_TYPE('port', 'MessagePort', port);
  }
  return stateOf(port).queue.shift();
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

  [customInspectSymbol](depth: number, options: object): unknown {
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

/** Puts `message` on `port`'s queue. Node's `MessagePort` keeps this off the prototype. */
export function enqueueMessageOnPort(port: MessagePort, message: unknown): void {
  const state = stateOf(port);
  if (state.closed) return;
  ArrayPrototypePush(state.queue, { message });
  if (state.started) {
    scheduleDrain(port);
  }
}

function scheduleDrain(port: MessagePort): void {
  const state = stateOf(port);
  if (state.drain !== null || state.closed || !state.started) return;
  state.drain = setImmediate(() => {
    state.drain = null;
    drainPort(port);
  });
}

function drainPort(port: MessagePort): void {
  const state = stateOf(port);
  while (state.started && !state.closed && state.queue.length > 0) {
    port.emit('message', state.queue.shift()!.message);
  }
}

defineToStringTag(MessageChannel, 'MessageChannel');
defineToStringTag(MessagePort, 'MessagePort');
defineToStringTag(BroadcastChannel, 'BroadcastChannel');
makeEnumerable(MessagePort.prototype, ['onmessage', 'onmessageerror']);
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
