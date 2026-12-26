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
import { isMarkedAsUntransferable, markAsUntransferable } from 'node:internal/buffer';
import { inspect } from 'node:internal/util/inspect';
import { adjustKeepAlive } from 'vela:node/process';
import { createMessageEvent, type MessageEvent } from 'node:internal/events/websocket';
import { cloneMessage, isUnreadable, structuredClone } from 'node:internal/structured_clone';
import { addHostClass, markAsUncloneable } from 'node:internal/uncloneable';
import { messaging_transfer_symbol } from 'node:internal/per_context/domexception';
import { codes } from 'node:internal/errors';
import { kDiscard, type Receiver } from 'node:internal/worker/js_transferable';
import {
  destroyNativeResource,
  enterNativeScope,
  failNativeScope,
  leaveNativeScope,
  newNativeResource,
  type NativeResource,
} from 'node:internal/async_hooks';
import { setImmediate } from 'node:timers';

const {
  ArrayIsArray,
  ArrayPrototypeIncludes,
  ArrayPrototypeIndexOf,
  ArrayPrototypePush,
  ArrayPrototypeShift,
  ArrayPrototypeSplice,
  FunctionPrototypeBind,
  ObjectAssign,
  ObjectCreate,
  ObjectDefineProperty,
  ObjectSetPrototypeOf,
  SafeArrayIterator,
  SafeMap,
  SafeWeakMap,
  Symbol,
  ArrayFrom,
  TypeError,
} = primordials;

const {
  ERR_CLOSED_MESSAGE_PORT,
  ERR_MESSAGE_TARGET_CONTEXT_UNAVAILABLE,
  ERR_CONSTRUCT_CALL_INVALID,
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
    return ArrayFrom(value as Iterable<unknown>);
  } catch {
    throw transferTypeError(message);
  }
}

export { isMarkedAsUntransferable, markAsUntransferable };

/** The other end of a port that is in another thread, which is a process. */
export interface RemoteEnd {
  /** `moved` are the ports, then Node's other objects, that go with `value`. */
  send(value: unknown, moved: readonly unknown[]): void;
  /** Starts to put what arrives on the port. */
  receive(): void;
  /** Puts what has arrived already on the port, at once. */
  drain(): void;
  close(): void;
  /** What arrives goes to `sink` from now on. Without this the port cannot move. */
  redirect?(sink: PortSink): void;
}

/** Takes what arrives from another thread for a port. */
export interface PortSink {
  message(value: unknown, ports: MessagePort[]): void;
  closed(): void;
}

/** A port on its way to another holder, for `structuredClone` with it in the transfer list. */
export interface PortTransfer {
  closed: boolean;
  /** Its other end is in another thread and knows this port only: it cannot move. */
  remote: boolean;
  /** What the clone refers to. */
  port: MessagePort;
  /** Gives `port` the other end and what waits here, and closes this one. */
  commit(): void;
}

/** What waits on a port: a message with the ports that came with it, or that its other end closed. */
type Item = Message | null;
/** `failed`: it could not be read, and `message` is the error of its 'messageerror'. */
interface Message { message: unknown; ports: MessagePort[]; failed: boolean; hosts?: Receiver[] }

let entangle: (port1: MessagePort, port2: MessagePort) => void;
let enqueue: (port: MessagePort, item: Item) => void;
let take: (port: MessagePort) => Item | undefined;
let closePort: (port: MessagePort) => void;
let deliver: () => void;
let move: (from: MessagePort, to: MessagePort) => void;
let isPort: (value: unknown) => value is Port;
let isPortOpen: (port: Port) => boolean;
let leaveContext: (port: Port) => void;
let sinkOf: (port: Port) => PortSink;
let portsNow: (port: Port) => MessagePort[] | undefined;
let sendAway: (port: MessagePort, link: RemoteEnd) => PortSink;
let drain: (port: Port) => void;
let postTo: (port: Port, message: unknown, transferList: unknown[] | undefined, group: Port[] | undefined) => void;

// Ports with something to deliver. As libuv runs the handles that woke: in the order they were
// made, each until it is empty, and one that wakes behind the running one waits for the next round.
const ready: Port[] = [];
let running: Port | undefined;
let made = 0;
/** How many ports keep the program running now. */
let holding = 0;

export function holdingPorts(): number {
  return holding;
}

/** What `MessagePort` is: the constructor of that name only throws, as Node's does. */
class Port extends NodeEventTarget {
  static {
    entangle = (port1, port2) => {
      port1.#peer = port2;
      port2.#peer = port1;
    };
    isPort = (value): value is Port => typeof value === 'object' && value !== null && #closed in value;
    isPortOpen = (port) => !port.#closed;
    leaveContext = (port) => { port.#moved = true; };
    const wake = (port: Port): void => {
      if (!ArrayPrototypeIncludes(ready, port)) ArrayPrototypePush(ready, port);
      // A callback for each, so that ticks and promise jobs run in between.
      setImmediate(deliver);
    };
    enqueue = (port, item) => {
      if (port.#closed) return;
      ArrayPrototypePush(port.#queue, item);
      if (port.#receiving || port.#queue[0] === null) wake(port);
    };
    take = (port) => {
      const item = ArrayPrototypeShift(port.#queue);
      if (item === null) closePort(port);
      // Node's own objects cannot be made in another context.
      if (port.#moved && item?.hosts !== undefined && item.hosts.length > 0) {
        for (let i = 0; i < item.hosts.length; i++) item.hosts[i][kDiscard]?.();
        return { message: new ERR_MESSAGE_TARGET_CONTEXT_UNAVAILABLE(), ports: [], failed: true };
      }
      return item;
    };
    const next = (): Port | undefined => {
      let first: Port | undefined;
      let after: Port | undefined;
      for (let i = 0; i < ready.length; i++) {
        const port = ready[i];
        if (first === undefined || port.#place < first.#place) first = port;
        if (running !== undefined && port.#place > running.#place && (after === undefined || port.#place < after.#place)) {
          after = port;
        }
      }
      return after ?? first;
    };
    const waits = (port: Port): boolean => port.#queue.length > 0 && (port.#receiving || port.#queue[0] === null);
    const rest = (port: Port): void => {
      const at = ArrayPrototypeIndexOf(ready, port);
      if (at !== -1) ArrayPrototypeSplice(ready, at, 1);
      if (port.#draining) {
        port.#draining = false;
        finishClose(port);
      }
    };
    deliver = () => {
      while (running === undefined || !waits(running)) {
        running = next();
        if (running === undefined) return;
        if (!waits(running)) rest(running);
      }
      const port = running;
      const item = take(port);
      if (item) {
        port.#receivingPorts = item.ports;
        port.#delivering = true;
        enterNativeScope(port.#resource, port);
        let failed = true;
        try {
          port[kHybridDispatch](item.message, item.failed ? 'messageerror' : 'message');
          failed = false;
        } finally {
          port.#delivering = false;
          if (failed) failNativeScope();
          else leaveNativeScope(false);
        }
      }
      if (!waits(port)) {
        rest(port);
        if (ready.length === 0) running = undefined;
      }
    };
    move = (from, to) => {
      const peer = from.#peer;
      if (peer !== null) {
        entangle(to, peer);
        from.#peer = null;
      }
      if (from.#remote !== null) {
        to.#remote = from.#remote;
        from.#remote = null;
        to.#remote.redirect?.(sinkOf(to));
      }
      to.#queue = from.#queue;
      from.#queue = [];
      if (to.#queue[0] === null) wake(to);
      closePort(from);
    };
    drain = (port) => {
      if (port.#queue.length === 0 && !port.#closed) port.#remote?.drain();
    };
    portsNow = (port) => port.#receivingPorts;
    sinkOf = (port) => ({
      message(message, ports) { enqueue(port, { message, ports, failed: false }); },
      closed() { enqueue(port, null); },
    });
    const movedWith = (item: Message): unknown[] =>
      (item.hosts === undefined ? item.ports : [...new SafeArrayIterator<unknown>(item.ports), ...new SafeArrayIterator<unknown>(item.hosts)]);
    sendAway = (port, link) => {
      const peer = port.#peer;
      const remote = port.#remote;
      const queue = port.#queue;
      port.#peer = null;
      port.#remote = null;
      port.#queue = [];
      for (let i = 0; i < queue.length; i++) {
        const item = queue[i];
        if (item === null) link.close();
        else link.send(item.message, movedWith(item));
      }
      closePort(port);
      if (peer !== null) {
        peer.#peer = null;
        peer.#remote = link;
        if (peer.#receiving) link.receive();
        return sinkOf(peer);
      }
      if (remote === null) return { message() {}, closed() {} };
      // Its other end is in a third thread: what either sends passes through here.
      remote.redirect?.({
        message(value, ports) { link.send(value, ports); },
        closed() { link.close(); },
      });
      remote.receive();
      link.receive();
      return {
        message(value, ports) { remote.send(value, ports); },
        closed() { remote.close(); },
      };
    };
    const finishClose = (port: Port): void => {
      port.#queue = [];
      // Node's comes when the loop closes handles, after its immediates.
      setImmediate(() => {
        setImmediate(() => {
          port.#gone = true;
          port.#keepAlive();
          enterNativeScope(port.#resource, port);
          port.dispatchEvent(new MessagePortCloseEvent());
          leaveNativeScope(false);
          if (port.#resource !== undefined) destroyNativeResource(port.#resource);
        });
      });
    };
    closePort = (port) => {
      if (port.#closed) return;
      port.#closed = true;
      const peer = port.#peer;
      port.#peer = null;
      if (peer !== null && !peer.#closed) enqueue(peer, null);
      // What came with the message that closes it still arrives, as in Node.
      if (port.#delivering && port.#queue.length > 0) port.#draining = true;
      else finishClose(port);
    };
    const copy = (message: unknown, transferList: unknown[] | undefined): Message => {
      try {
        if (transferList === undefined) return { message: structuredClone(message), ports: [], failed: false };
        const cloned = cloneMessage(message, transferList);
        return { message: cloned.message, ports: cloned.ports, failed: false, hosts: cloned.hosts };
      } catch (error) {
        if (!isUnreadable(error)) throw error;
        return { message: error, ports: [], failed: true };
      }
    };
    postTo = (port, message, transferList, group) => {
      // Sent to its own other end: the channel is gone, and the message with it.
      let lost = false;
      if (transferList !== undefined) {
        for (let i = 0; i < transferList.length; i++) {
          const item = transferList[i];
          if (item === port) throw new DOMException('Transfer list contains source port', 'DataCloneError');
          if (port.#peer !== null && item === port.#peer) lost = true;
        }
      }
      const cloned = copy(message, transferList);
      if (port.#closed) return;
      if (lost) {
        process.emitWarning('The target port was posted to itself, and the communication channel was lost');
        closePort(port);
      } else if (group !== undefined) {
        for (let i = 0; i < group.length; i++) {
          if (group[i] !== port) enqueue(group[i], i === 0 ? cloned : copy(message, undefined));
        }
      } else if (port.#remote !== null) {
        port.#remote.send(cloned.message, movedWith(cloned));
      } else if (port.#peer !== null) {
        enqueue(port.#peer, cloned);
      }
    };
  }

  #peer: MessagePort | null = null;
  #remote: RemoteEnd | null;
  #queue: Item[] = [];
  #receivingPorts: MessagePort[] | undefined;
  readonly #place = made++;
  #resource: NativeResource | undefined;
  #closed = false;
  // Its 'close' event has come: until then it keeps what it kept.
  #gone = false;
  #delivering = false;
  // To another context, by `moveMessagePortToContext`.
  #moved = false;
  // Closed by one of its messages, with more to deliver.
  #draining = false;
  #receiving = false;
  #refed = false;
  // Whether it keeps the program running now.
  #held = false;

  constructor(remote: RemoteEnd | null) {
    super();
    this.#remote = remote;
    this.#resource = newNativeResource(this, 'MESSAGEPORT');
  }

  #keepAlive(): void {
    const held = this.#refed && !this.#gone;
    if (held === this.#held) return;
    this.#held = held;
    holding += held ? 1 : -1;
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
    const ports = this.#receivingPorts;
    this.#receivingPorts = undefined;
    return createMessageEvent(type, nodeValue, ports);
  }

  // `length` is 0, as Node's function is native.
  postMessage(...args: [value?: unknown, optionsOrTransferList?: Iterable<unknown> | { transfer?: Iterable<unknown> }]): void {
    if (args.length === 0) throw new ERR_MISSING_ARGS('value');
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
    postTo(this, value, transferList, undefined);
  }

  [messaging_transfer_symbol](): PortTransfer | undefined {
    if (!(#closed in this)) return undefined;
    const port = createPort(null);
    return { closed: this.#closed, remote: this.#remote !== null && this.#remote.redirect === undefined, port, commit: () => move(this, port) };
  }

  start(): void {
    if (this.#closed || this.#receiving) return;
    this.#receiving = true;
    if (this.#queue.length > 0) {
      ArrayPrototypePush(ready, this);
      for (let i = 0; i < this.#queue.length; i++) setImmediate(deliver);
    }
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
    Port.prototype.hasRef = function hasRef(this: Port): boolean {
      return this.#held;
    };
    defineEventHandler(Port.prototype, 'message');
    defineEventHandler(Port.prototype, 'messageerror');
    ObjectDefineProperty(Port.prototype, inspect.custom, {
      __proto__: null,
      value: function inspect(this: Port): object {
        // What this returns, which `inspect` shows in turn.
        if (!(#closed in this)) return this;
        const shown: object = ObjectCreate(Port.prototype);
        return ObjectAssign(shown, this.#closed ? { active: false } : { active: true, refed: this.#refed }, this);
      },
    });
    Port.prototype.close = function close(this: Port, callback?: () => void): void {
      if (typeof callback === 'function') this.once('close', callback);
      if (!this.#closed) this.#remote?.close();
      closePort(this);
    };
  }
}

export interface MessagePort extends Port {}

export function MessagePort(this: MessagePort): void {
  throw new ERR_CONSTRUCT_CALL_INVALID();
}
ObjectSetPrototypeOf(MessagePort, NodeEventTarget);
ObjectDefineProperty(MessagePort, 'prototype', { __proto__: null, value: Port.prototype });
ObjectDefineProperty(Port.prototype, 'constructor', { __proto__: null, value: MessagePort, writable: true, enumerable: false, configurable: true });
addHostClass(Port);

class MessagePortCloseEvent extends Event {
  constructor() {
    super('close');
  }
}

/** A port whose other end is `remote`, or none yet. */
export function createPort(remote: RemoteEnd | null): MessagePort {
  return new Port(remote);
}

export function MessageChannel(this: MessageChannel): void {
  if (new.target === undefined) {
    // Node's C++ words, not those of its errors.js.
    throw ObjectAssign(new TypeError('Cannot call constructor without `new`'), { code: 'ERR_CONSTRUCT_CALL_REQUIRED' });
  }
  this.port1 = createPort(null);
  this.port2 = createPort(null);
  entangle(this.port1, this.port2);
}

export interface MessageChannel {
  port1: MessagePort;
  port2: MessagePort;
}

export function receiveMessageOnPort(port: MessagePort | BroadcastChannel): { message: unknown } | undefined {
  const from = isBroadcastChannel(port) ? port[kHandle] : port;
  if (!isPort(from)) {
    const error = new TypeError('The "port" argument must be a MessagePort instance') as TypeError & { code: string };
    error.code = 'ERR_INVALID_ARG_TYPE';
    throw error;
  }
  drain(from);
  const item = take(from);
  return item ? { message: item.message } : undefined;
}

const kType: unique symbol = Symbol('kType') as typeof kType;
const kName: unique symbol = Symbol('kName') as typeof kName;
const kHandle: unique symbol = Symbol('kHandle') as typeof kHandle;
const kOnMessage: unique symbol = Symbol('kOnMessage') as typeof kOnMessage;
const kOnMessageError: unique symbol = Symbol('kOnMessageError') as typeof kOnMessageError;

/** The open channels of each name, by their ports. Vela: those of this thread, as a worker is a process. */
const broadcastGroups = new SafeMap<string, Port[]>();

/** What takes what a thread posts to the other threads of the program (`messaging.ts`), once
 * there are any. `posted` counts what all have posted: `now` is that count. */
export interface BroadcastRelay {
  now(): number;
  posted(name: string, message: unknown): void;
}
let relay: BroadcastRelay | undefined;
/** The count when each channel opened, which gets what is posted from then on. */
const openedAt = new SafeWeakMap<Port, number>();

export function setBroadcastRelay(given: BroadcastRelay): void {
  relay = given;
}

/** A message from another thread, the `count`th posted, for this one's channels of `name`. */
export function broadcastHere(name: string, message: unknown, count: number): void {
  const group = broadcastGroups.get(name);
  if (group === undefined) return;
  let first = true;
  for (let i = 0; i < group.length; i++) {
    if ((openedAt.get(group[i]) ?? 0) >= count) continue;
    enqueue(group[i], { message: first ? message : structuredClone(message), ports: [], failed: false });
    first = false;
  }
}

function onMessageEvent(this: EventTarget, type: string, data: unknown): void {
  this.dispatchEvent(createMessageEvent(type, data));
}

function isBroadcastChannel(value: unknown): value is BroadcastChannel {
  return (value as { [kType]?: string } | null | undefined)?.[kType] === 'BroadcastChannel';
}

export class BroadcastChannel extends EventTarget {
  [kType]: string;
  [kName]: string;
  [kHandle]: MessagePort | undefined;
  [kOnMessage]: ((this: EventTarget, data: unknown) => void) | undefined;
  [kOnMessageError]: ((this: EventTarget, data: unknown) => void) | undefined;
  declare onmessage: ((ev: MessageEvent) => void) | null;
  declare onmessageerror: ((ev: MessageEvent) => void) | null;

  constructor(name: string) {
    if (arguments.length === 0) throw new ERR_MISSING_ARGS('name');
    super();
    this[kType] = 'BroadcastChannel';
    this[kName] = `${name}`;
    const handle = createPort(null);
    const group = broadcastGroups.get(this[kName]);
    if (relay !== undefined) openedAt.set(handle, relay.now());
    if (group === undefined) broadcastGroups.set(this[kName], [handle]);
    else ArrayPrototypePush(group, handle);
    this[kHandle] = handle;
    this[kOnMessage] = FunctionPrototypeBind(onMessageEvent, this, 'message');
    this[kOnMessageError] = FunctionPrototypeBind(onMessageEvent, this, 'messageerror');
    // The port keeps the program running until the channel closes.
    if (this[kOnMessage] !== undefined) handle.on('message', this[kOnMessage]);
    if (this[kOnMessageError] !== undefined) handle.on('messageerror', this[kOnMessageError]);
  }

  [inspect.custom](depth: number, options: { depth?: number | null }): string {
    if (!isBroadcastChannel(this)) throw new ERR_INVALID_THIS('BroadcastChannel');
    if (depth < 0) return 'BroadcastChannel';

    const opts = {
      ...options,
      depth: options.depth == null ? null : options.depth - 1,
    };

    return `BroadcastChannel ${inspect({
      name: this[kName],
      active: this[kHandle] !== undefined,
    }, opts)}`;
  }

  get name(): string {
    if (!isBroadcastChannel(this)) throw new ERR_INVALID_THIS('BroadcastChannel');
    return this[kName];
  }

  close(): void {
    if (!isBroadcastChannel(this)) throw new ERR_INVALID_THIS('BroadcastChannel');
    const handle = this[kHandle];
    if (handle === undefined) return;
    if (this[kOnMessage] !== undefined) handle.off('message', this[kOnMessage]);
    if (this[kOnMessageError] !== undefined) handle.off('messageerror', this[kOnMessageError]);
    this[kOnMessage] = undefined;
    this[kOnMessageError] = undefined;
    const group = broadcastGroups.get(this[kName]);
    if (group !== undefined) {
      if (group.length === 1) broadcastGroups.delete(this[kName]);
      else ArrayPrototypeSplice(group, ArrayPrototypeIndexOf(group, handle), 1);
    }
    handle.close();
    this[kHandle] = undefined;
  }

  postMessage(message: unknown): void {
    if (!isBroadcastChannel(this)) throw new ERR_INVALID_THIS('BroadcastChannel');
    if (arguments.length === 0) throw new ERR_MISSING_ARGS('message');
    const handle = this[kHandle];
    if (handle === undefined) throw new DOMException('BroadcastChannel is closed.', 'InvalidStateError');
    postTo(handle, message, undefined, broadcastGroups.get(this[kName]) ?? []);
    relay?.posted(this[kName], message);
  }

  // The ref() method is Node.js specific and not part of the standard
  // BroadcastChannel API definition. Typically we shouldn't extend Web
  // Platform APIs with Node.js specific methods but ref and unref
  // are a bit special.
  ref(): this {
    if (!isBroadcastChannel(this)) throw new ERR_INVALID_THIS('BroadcastChannel');
    this[kHandle]?.ref();
    return this;
  }

  // The unref() method is Node.js specific and not part of the standard
  // BroadcastChannel API definition. Typically we shouldn't extend Web
  // Platform APIs with Node.js specific methods but ref and unref
  // are a bit special.
  unref(): this {
    if (!isBroadcastChannel(this)) throw new ERR_INVALID_THIS('BroadcastChannel');
    this[kHandle]?.unref();
    return this;
  }
}

// Vela: a port stays in the context it was made in, but refuses what Node's would there.
export function moveMessagePortToContext(port: MessagePort): MessagePort {
  if (!isPort(port)) throw new ERR_INVALID_ARG_TYPE('port', 'MessagePort', port);
  if (!isPortOpen(port)) throw new ERR_CLOSED_MESSAGE_PORT();
  leaveContext(port);
  return port;
}

export function isMessagePort(value: unknown): value is MessagePort {
  return isPort(value);
}

/** Where what arrives for `port` from another thread goes. */
export function messagePortSink(port: MessagePort): PortSink {
  return sinkOf(port);
}

/** The ports that came with the message `port` delivers now. */
export function receivingPorts(port: MessagePort): MessagePort[] | undefined {
  return portsNow(port);
}

/** `port` goes to another thread: what waits on it is sent through `link`, as is all its other end
 * sends from now on. Gives where what arrives through `link` goes. */
export function sendPortAway(port: MessagePort, link: RemoteEnd): PortSink {
  return sendAway(port, link);
}

/** Closes `port`, whose remote end is gone. */
export function closeMessagePort(port: MessagePort): void {
  closePort(port);
}

defineToStringTag(MessageChannel, 'MessageChannel');
defineToStringTag(MessagePort, 'MessagePort');
defineToStringTag(BroadcastChannel, 'BroadcastChannel');
makeEnumerable(MessagePort.prototype, ['hasRef', 'postMessage', 'ref', 'start', 'unref']);
makeEnumerable(BroadcastChannel.prototype, ['close', 'name', 'postMessage']);
defineEventHandler(BroadcastChannel.prototype, 'message');
defineEventHandler(BroadcastChannel.prototype, 'messageerror');

export { markAsUncloneable };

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