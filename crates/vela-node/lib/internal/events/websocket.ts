// Ported from Node.js v26.12.1's undici, lib/web/websocket/events.js (MIT: see
// crates/vela-node/LICENSE): CloseEvent, ErrorEvent and MessageEvent, with the parts of
// undici's Web IDL converters they use (its messages are not those of internal/webidl).

import { Event, type EventInit } from 'node:internal/event_target';
import { defineToStringTag, makeEnumerable, setOwnProperty } from 'node:internal/util';

const {
  ArrayPrototypePush,
  FunctionPrototypeCall,
  FunctionPrototypeSymbolHasInstance,
  MathTrunc,
  Number,
  NumberIsFinite,
  ObjectFreeze,
  ObjectIsFrozen,
  SafeWeakSet,
  String,
  StringPrototypeToWellFormed,
  Symbol,
  SymbolIterator,
  SymbolPrototypeGetDescription,
  TypeError,
} = primordials;

type MessagePort = import('node:internal/worker/io').MessagePort;

interface CloseEventInit extends EventInit {
  wasClean?: boolean;
  code?: number;
  reason?: string;
}

interface ErrorEventInit extends EventInit {
  message?: string;
  filename?: string;
  lineno?: number;
  colno?: number;
  error?: unknown;
}

export interface MessageEventInit extends EventInit {
  data?: unknown;
  origin?: string;
  lastEventId?: string;
  source?: MessagePort | null;
  ports?: MessagePort[];
}

interface CloseEventDictionary extends Dictionary {
  bubbles: boolean;
  cancelable: boolean;
  composed: boolean;
  wasClean: boolean;
  code: number;
  reason: string;
}

interface ErrorEventDictionary extends Dictionary {
  bubbles: boolean;
  cancelable: boolean;
  composed: boolean;
  message: string;
  filename: string;
  lineno: number;
  colno: number;
  error: unknown;
}

interface MessageEventDictionary {
  data: unknown;
  origin: string;
  lastEventId: string;
  source: MessagePort | null;
  ports: MessagePort[];
}

const kDeliver: unique symbol = Symbol('kDeliver') as typeof kDeliver;

interface Dictionary {
  [key: string]: unknown;
}

/** A dictionary member; lists of them are written in the order Web IDL reads them. */
interface Member {
  key: string;
  convert: (V: unknown, context: string) => unknown;
  defaultValue?: () => unknown;
}

function illegalInvocation(): TypeError {
  const err = new TypeError('Illegal invocation');
  setOwnProperty(err, 'code', 'ERR_INVALID_THIS');
  return err;
}

function argumentLengthCheck(length: number, required: number, prefix: string): void {
  if (length < required) {
    throw new TypeError(`${prefix}: ${required} argument required, but ${length} found.`);
  }
}

// An omitted prefix or context prints as "undefined", as in Node.
function toDOMString(V: unknown, prefix: string | undefined, context: string | undefined): string {
  if (typeof V === 'symbol') {
    throw new TypeError(`${prefix}: ${context} is a symbol, which cannot be converted to a DOMString.`);
  }
  return String(V);
}

// A template, not `String`: a symbol throws.
function toUSVString(V: unknown): string {
  return StringPrototypeToWellFormed(`${V as string}`);
}

/** `ConvertToInt`, unsigned: truncates, then keeps the remainder (a negative stays so). */
function toUnsigned(V: unknown, modulus: number): number {
  const n = Number(V);
  return NumberIsFinite(n) ? MathTrunc(n) % modulus || 0 : 0;
}

const toUnsignedShort = (V: unknown): number => toUnsigned(V, 0x1_0000);
const toUnsignedLong = (V: unknown): number => toUnsigned(V, 0x1_0000_0000);
const toBoolean = (V: unknown): boolean => !!V;
const toAny = (V: unknown): unknown => V;

/** undici's `webidl.util.Stringify`. */
function stringify(V: unknown): string {
  switch (typeof V) {
    case 'symbol':
      return `Symbol(${SymbolPrototypeGetDescription(V)})`;
    case 'string':
      return `"${V}"`;
    case 'bigint':
      return `${V}n`;
    case 'function':
      return require('node:internal/util/inspect').inspect(V) as string;
    case 'object':
      if (V !== null) {
        return require('node:internal/util/inspect').inspect(V) as string;
      }
  }
  return `${V as string}`;
}

function convertDictionary(
  V: unknown,
  prefix: string | undefined,
  context: string | undefined,
  members: readonly Member[],
): Dictionary {
  if (V != null && typeof V !== 'object' && typeof V !== 'function') {
    throw new TypeError(`${prefix}: Expected ${V as string} to be one of: Null, Undefined, Object.`);
  }
  const dictionary = V as Dictionary | null | undefined;
  const result: Dictionary = { __proto__: null };
  for (let i = 0; i < members.length; i++) {
    const { key, convert, defaultValue } = members[i];
    const value = dictionary?.[key];
    if (value !== undefined) {
      result[key] = convert(value, `${context}.${key}`);
    } else if (defaultValue !== undefined) {
      result[key] = defaultValue();
    }
  }
  return result;
}

function toMessagePort(V: unknown, context: string): MessagePort {
  // Required here: worker/io imports this module.
  const { MessagePort } = require('node:internal/worker/io') as { MessagePort: Function };
  if (FunctionPrototypeSymbolHasInstance(MessagePort, V)) {
    return V as MessagePort;
  }
  throw new TypeError(
    `MessageEvent constructor: Expected ${context} ("${stringify(V)}") to be an instance of MessagePort.`,
  );
}

function toMessagePorts(V: unknown, context: string): MessagePort[] {
  if (V === null || (typeof V !== 'object' && typeof V !== 'function')) {
    throw new TypeError(`MessageEvent constructor: ${context} (${stringify(V)}) is not iterable.`);
  }
  const method = (V as { [SymbolIterator]?: () => Iterator<unknown> })[SymbolIterator];
  const iterator = method == null ? undefined : FunctionPrototypeCall(method, V) as Iterator<unknown>;
  const next = iterator?.next;
  if (typeof next !== 'function') {
    throw new TypeError(`MessageEvent constructor: ${context} is not iterable.`);
  }
  const ports: MessagePort[] = [];
  while (true) {
    const step = FunctionPrototypeCall(next, iterator) as IteratorResult<unknown>;
    if (step.done) {
      return ports;
    }
    ArrayPrototypePush(ports, toMessagePort(step.value, `${context}[${ports.length}]`));
  }
}

const bubbles: Member = { key: 'bubbles', convert: toBoolean, defaultValue: () => false };
const cancelable: Member = { key: 'cancelable', convert: toBoolean, defaultValue: () => false };
const composed: Member = { key: 'composed', convert: toBoolean, defaultValue: () => false };

const closeEventMembers: Member[] = [
  bubbles,
  cancelable,
  { key: 'code', convert: toUnsignedShort, defaultValue: () => 0 },
  composed,
  { key: 'reason', convert: toUSVString, defaultValue: () => '' },
  { key: 'wasClean', convert: toBoolean, defaultValue: () => false },
];

const errorEventMembers: Member[] = [
  bubbles,
  cancelable,
  { key: 'colno', convert: toUnsignedLong, defaultValue: () => 0 },
  composed,
  { key: 'error', convert: toAny },
  { key: 'filename', convert: toUSVString, defaultValue: () => '' },
  { key: 'lineno', convert: toUnsignedLong, defaultValue: () => 0 },
  { key: 'message', convert: (V, context) => toDOMString(V, undefined, context), defaultValue: () => '' },
];

const messageEventMembers: Member[] = [
  bubbles,
  cancelable,
  composed,
  { key: 'data', convert: toAny, defaultValue: () => null },
  { key: 'lastEventId', convert: (V, context) => toDOMString(V, 'MessageEvent constructor', context), defaultValue: () => '' },
  { key: 'origin', convert: toUSVString, defaultValue: () => '' },
  { key: 'ports', convert: toMessagePorts, defaultValue: () => [] },
  { key: 'source', convert: (V, context) => V === null ? null : toMessagePort(V, context), defaultValue: () => null },
];

let isCloseEvent: (value: object) => boolean;
let isErrorEvent: (value: object) => boolean;
let isMessageEvent: (value: object) => boolean;

class CloseEvent extends Event {
  #eventInit: CloseEventDictionary;

  static {
    isCloseEvent = (value: object): boolean => #eventInit in value;
  }

  constructor(type: string, eventInitDict: CloseEventInit | null | undefined = undefined) {
    argumentLengthCheck(arguments.length, 1, 'CloseEvent constructor');
    const convertedType = toDOMString(type, 'CloseEvent constructor', 'type');
    // Node leaves the dictionary prefix unset, so the message starts with "undefined: ".
    const converted = convertDictionary(
      eventInitDict,
      undefined,
      'eventInitDict',
      closeEventMembers,
    ) as CloseEventDictionary;
    super(convertedType, converted as EventInit);
    this.#eventInit = converted;
  }

  get wasClean(): boolean {
    if (!(#eventInit in this)) {
      throw illegalInvocation();
    }
    return this.#eventInit.wasClean;
  }

  get code(): number {
    if (!(#eventInit in this)) {
      throw illegalInvocation();
    }
    return this.#eventInit.code;
  }

  get reason(): string {
    if (!(#eventInit in this)) {
      throw illegalInvocation();
    }
    return this.#eventInit.reason;
  }
}

class ErrorEvent extends Event {
  #eventInit: ErrorEventDictionary;

  static {
    isErrorEvent = (value: object): boolean => #eventInit in value;
  }

  constructor(type: string, eventInitDict: ErrorEventInit | null | undefined) {
    argumentLengthCheck(arguments.length, 1, 'ErrorEvent constructor');
    // Event's own checks run first: a symbol type and a non-object dictionary fail there.
    super(type, eventInitDict);
    toDOMString(type, 'ErrorEvent constructor', 'type');
    const converted = convertDictionary(
      eventInitDict,
      undefined,
      undefined,
      errorEventMembers,
    ) as ErrorEventDictionary;
    this.#eventInit = converted;
  }

  get message(): string {
    if (!(#eventInit in this)) {
      throw illegalInvocation();
    }
    return this.#eventInit.message;
  }

  get filename(): string {
    if (!(#eventInit in this)) {
      throw illegalInvocation();
    }
    return this.#eventInit.filename;
  }

  get lineno(): number {
    if (!(#eventInit in this)) {
      throw illegalInvocation();
    }
    return this.#eventInit.lineno;
  }

  get colno(): number {
    if (!(#eventInit in this)) {
      throw illegalInvocation();
    }
    return this.#eventInit.colno;
  }

  get error(): unknown {
    if (!(#eventInit in this)) {
      throw illegalInvocation();
    }
    return this.#eventInit.error;
  }
}

class MessageEvent extends Event {
  #eventInit: MessageEventDictionary;

  static {
    isMessageEvent = (value: object): boolean => #eventInit in value;
  }

  constructor(type: string | typeof kDeliver, eventInitDict: MessageEventInit | null | undefined = undefined) {
    let eventType = 'message';
    let converted: MessageEventDictionary;
    let options: EventInit | undefined;
    if (type === kDeliver) {
      // Node's `createFastMessageEvent`: a delivered message has no dictionary to convert.
      const data = (eventInitDict as { data: unknown }).data;
      converted = { data: data === undefined ? null : data, origin: '', lastEventId: '', source: null, ports: [] };
    } else {
      argumentLengthCheck(arguments.length, 1, 'MessageEvent constructor');
      eventType = toDOMString(type, 'MessageEvent constructor', 'type');
      const dictionary = convertDictionary(eventInitDict, 'MessageEvent constructor', 'eventInitDict', messageEventMembers);
      converted = dictionary as MessageEventDictionary;
      options = dictionary as EventInit;
    }
    super(eventType, options);
    this.#eventInit = converted;
  }

  get data(): unknown {
    if (!(#eventInit in this)) {
      throw illegalInvocation();
    }
    return this.#eventInit.data;
  }

  get origin(): string {
    if (!(#eventInit in this)) {
      throw illegalInvocation();
    }
    return this.#eventInit.origin;
  }

  get lastEventId(): string {
    if (!(#eventInit in this)) {
      throw illegalInvocation();
    }
    return this.#eventInit.lastEventId;
  }

  get source(): MessagePort | null {
    if (!(#eventInit in this)) {
      throw illegalInvocation();
    }
    return this.#eventInit.source;
  }

  get ports(): MessagePort[] {
    if (!(#eventInit in this)) {
      throw illegalInvocation();
    }
    const ports = this.#eventInit.ports;
    if (!ObjectIsFrozen(ports)) {
      ObjectFreeze(ports);
    }
    return ports;
  }

  initMessageEvent(
    type: string,
    bubbles = false,
    cancelable = false,
    data: unknown = null,
    origin = '',
    lastEventId = '',
    source: MessagePort | null = null,
    ports: MessagePort[] = [],
  ): MessageEvent {
    if (!(#eventInit in this)) {
      throw illegalInvocation();
    }
    argumentLengthCheck(arguments.length, 1, 'MessageEvent.initMessageEvent');
    return new MessageEvent(type, {
      bubbles,
      cancelable,
      data,
      origin,
      lastEventId,
      source,
      ports,
    });
  }
}

const uncloneable = new SafeWeakSet<object>();

/** Has `structuredClone` refuse `value`: undici's `webidl.util.markAsUncloneable`. */
function markUncloneable(value: object): void {
  uncloneable.add(value);
}

/** Whether `value` is one of these events, or was marked. */
function isUncloneableHere(value: object): boolean {
  return isCloseEvent(value) || isErrorEvent(value) || isMessageEvent(value) || uncloneable.has(value);
}

/** The `message` event a port or channel delivers. */
function createMessageEvent(data: unknown): MessageEvent {
  return new MessageEvent(kDeliver, { data });
}

defineToStringTag(CloseEvent, 'CloseEvent');
defineToStringTag(ErrorEvent, 'ErrorEvent');
defineToStringTag(MessageEvent, 'MessageEvent');
makeEnumerable(CloseEvent.prototype, ['wasClean', 'code', 'reason']);
makeEnumerable(ErrorEvent.prototype, ['message', 'filename', 'lineno', 'colno', 'error']);
makeEnumerable(MessageEvent.prototype, ['data', 'origin', 'lastEventId', 'source', 'ports', 'initMessageEvent']);

export {
  CloseEvent,
  ErrorEvent,
  MessageEvent,
  argumentLengthCheck,
  createMessageEvent,
  illegalInvocation,
  isUncloneableHere,
  markUncloneable,
  toDOMString,
  toUSVString,
};
