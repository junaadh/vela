// Copyright Joyent, Inc. and other Node contributors.
//
// Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software and associated documentation files (the
// "Software"), to deal in the Software without restriction, including
// without limitation the rights to use, copy, modify, merge, publish,
// distribute, sublicense, and/or sell copies of the Software, and to permit
// persons to whom the Software is furnished to do so, subject to the
// following conditions:
//
// The above copyright notice and this permission notice shall be included
// in all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
// OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
// MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
// NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
// DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
// OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
// USE OR OTHER DEALINGS IN THE SOFTWARE.

// Ported from Node.js v26.12.1, lib/events.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and the named exports written out.

const {
  ArrayPrototypeJoin,
  ArrayPrototypePop,
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  ArrayPrototypeSplice,
  ArrayPrototypeUnshift,
  AsyncIteratorPrototype,
  Boolean,
  Error,
  ErrorCaptureStackTrace,
  FunctionPrototypeBind,
  NumberMAX_SAFE_INTEGER,
  ObjectAssign,
  ObjectCreate,
  ObjectDefineProperties,
  ObjectDefineProperty,
  ObjectGetPrototypeOf,
  ObjectSetPrototypeOf,
  Promise,
  PromiseReject,
  PromiseResolve,
  ReflectApply,
  ReflectOwnKeys,
  String,
  StringPrototypeSplit,
  Symbol,
  SymbolFor,
} = primordials;
// A unique symbol keeps its type only in a binding that declares it.
const SymbolAsyncIterator: typeof Symbol.asyncIterator = primordials.SymbolAsyncIterator;
const SymbolDispose: typeof Symbol.dispose = primordials.SymbolDispose;

import type { AsyncResource, AsyncResourceOptions } from 'node:async_hooks';
import type { AbortSignal } from 'node:internal/abort_controller';
import type { EventListener, EventTarget } from 'node:internal/event_target';
import type FixedQueueClass from 'node:internal/fixed_queue';
import type { kFirstEventParam as FirstEventParam } from 'node:internal/events/symbols';

// TypeScript gives a `unique symbol` type only to a call of the global `Symbol`, not of
// the primordial; the symbols that key typed properties say what they are.
const kRejection: unique symbol = SymbolFor('nodejs.rejection') as typeof kRejection;

import { kEmptyObject, spliceOne } from 'node:internal/util';

import {
  inspect,
  identicalSequenceRange,
} from 'node:internal/util/inspect';

let FixedQueue: typeof FixedQueueClass | undefined;
let kFirstEventParam: typeof FirstEventParam | undefined;
let kResistStopPropagation: EventTargetModule['kResistStopPropagation'] | undefined;

import {
  AbortError,
  codes,
  genericNodeError,
  kEnhanceStackBeforeInspector,
} from 'node:internal/errors';
const {
  ERR_INVALID_ARG_TYPE,
  ERR_UNHANDLED_ERROR,
} = codes;

import {
  validateInteger,
  validateAbortSignal,
  validateBoolean,
  validateFunction,
  validateNumber,
  validateObject,
  validateString,
} from 'node:internal/validators';
import { addAbortListener } from 'node:internal/events/abort_listener';

const kCapture: unique symbol = Symbol('kCapture') as typeof kCapture;
const kErrorMonitor: unique symbol = Symbol('events.errorMonitor') as typeof kErrorMonitor;
const kShapeMode: unique symbol = Symbol('shapeMode') as typeof kShapeMode;
const kEmitting: unique symbol = Symbol('events.emitting') as typeof kEmitting;
const kMaxEventTargetListeners: unique symbol =
  Symbol('events.maxEventTargetListeners') as typeof kMaxEventTargetListeners;
const kMaxEventTargetListenersWarned: unique symbol =
  Symbol('events.maxEventTargetListenersWarned') as typeof kMaxEventTargetListenersWarned;
const kWatermarkData: unique symbol = SymbolFor('nodejs.watermarkData') as typeof kWatermarkData;

type EventTargetModule = typeof import('node:internal/event_target');
type EventName = string | symbol;

/**
 * A listener: any function. The wrappers `once` makes carry the listener they wrap as
 * `listener`.
 */
export interface Listener {
  (...args: never[]): unknown;
  listener?: Listener;
}

/** Two or more listeners of one event, in the order they run. */
interface ListenerArray extends Array<Listener> {
  /** How many `emit`s are running over this array: while any is, changes copy it. */
  [kEmitting]: number;
  /** The max listeners warning has been given for this event. */
  warned?: boolean;
  /** Only a wrapper has one; `removeListener` looks for it on whatever an event holds. */
  readonly listener?: undefined;
}

/** `_events`: each event's listener, or its listeners once it has more than one. */
interface EventsMap {
  [type: EventName]: Listener | ListenerArray | undefined;
}

export interface EventEmitterOptions {
  /** Promises the listeners return get a rejection handler that emits `'error'`. */
  captureRejections?: boolean;
}

export interface EventEmitter {
  _events: EventsMap | undefined;
  _eventsCount: number;
  _maxListeners: number | undefined;
  /** Set by `domain`: the domain this emitter reports `'error'` to. */
  domain?: object | null;
  [kCapture]: boolean;
  /** `_events` came from a subclass's prototype: removing a listener leaves its key. */
  [kShapeMode]: boolean;
  /** What `captureRejections` calls with a rejection in place of emitting `'error'`. */
  [kRejection]?(err: unknown, type: EventName, ...args: unknown[]): void;

  setMaxListeners(n: number): this;
  getMaxListeners(): number;
  emit(type: EventName, ...args: unknown[]): boolean;
  addListener(type: EventName, listener: Listener): this;
  on(type: EventName, listener: Listener): this;
  prependListener(type: EventName, listener: Listener): this;
  once(type: EventName, listener: Listener): this;
  prependOnceListener(type: EventName, listener: Listener): this;
  removeListener(type: EventName, listener: Listener): this;
  off(type: EventName, listener: Listener): this;
  removeAllListeners(type?: EventName): this;
  listeners(type: EventName): Listener[];
  rawListeners(type: EventName): Listener[];
  listenerCount(type: EventName, listener?: Listener): number;
  eventNames(): EventName[];
}

/** `EventEmitter`: a function, so the emitters older code makes with `EventEmitter.call(this)` work. */
export interface EventEmitterConstructor {
  new (opts?: EventEmitterOptions): EventEmitter;
  (this: EventEmitter, opts?: EventEmitterOptions): void;
  readonly prototype: EventEmitter;

  addAbortListener: typeof addAbortListener;
  once: typeof once;
  on: typeof on;
  getEventListeners: typeof getEventListeners;
  getMaxListeners: typeof getMaxListeners;
  listenerCount: typeof listenerCount;
  /** Backwards-compat with node 0.10.x */
  EventEmitter: EventEmitterConstructor;
  usingDomains: boolean;
  captureRejectionSymbol: typeof kRejection;
  /** The `captureRejections` emitters made without that option get. */
  captureRejections: boolean;
  readonly EventEmitterAsyncResource: EventEmitterAsyncResourceConstructor;
  errorMonitor: typeof kErrorMonitor;
  defaultMaxListeners: number;
  readonly kMaxEventTargetListeners: typeof kMaxEventTargetListeners;
  readonly kMaxEventTargetListenersWarned: typeof kMaxEventTargetListenersWarned;
  setMaxListeners(n?: number, ...eventTargets: (EventEmitter | EventTarget)[]): void;
  init(this: EventEmitter, opts?: EventEmitterOptions): void;
}

export interface EventEmitterAsyncResourceOptions extends EventEmitterOptions, AsyncResourceOptions {
  /** The async resource's type; the class's name by default. */
  name?: string;
}

/** An EventEmitter whose listeners run in the async context of an `AsyncResource`. */
export interface EventEmitterAsyncResource extends EventEmitter {
  emitDestroy(): void;
  readonly asyncId: number;
  readonly triggerAsyncId: number;
  readonly asyncResource: EventEmitterReferencingAsyncResource;
}

export interface EventEmitterAsyncResourceConstructor {
  new (options?: string | EventEmitterAsyncResourceOptions): EventEmitterAsyncResource;
  readonly prototype: EventEmitterAsyncResource;
}

/** The `AsyncResource` of an `EventEmitterAsyncResource`. */
export interface EventEmitterReferencingAsyncResource extends AsyncResource {
  readonly eventEmitter: EventEmitterAsyncResource;
}

/** `once`'s options. */
export interface StaticEventEmitterOptions {
  signal?: AbortSignal | undefined;
}

/** `on`'s options. */
export interface StaticEventEmitterIteratorOptions extends StaticEventEmitterOptions {
  /** Events that end the iteration. */
  close?: readonly EventName[];
  /** The emitter is paused when more events than this wait (it must have `pause()` and `resume()`). */
  highWaterMark?: number;
  /** The emitter is resumed when fewer events than this wait. */
  lowWaterMark?: number;
  /** The old spelling of `highWaterMark`. */
  highWatermark?: number;
  /** The old spelling of `lowWaterMark`. */
  lowWatermark?: number;
  /** Node's: each event gives only its first argument, not an array of them. */
  [FirstEventParam]?: boolean;
}

/** What `on`'s iterator gives for each step. */
export interface EventIteratorResult {
  done: boolean;
  value: unknown;
}

/** The queue `on`'s iterator keeps, as `Symbol.for('nodejs.watermarkData')` shows it. */
export interface WatermarkData {
  /** The current queue size */
  readonly size: number;
  /** The low watermark. The emitter is resumed every time size is lower than it */
  readonly low: number;
  /** The high watermark. The emitter is paused every time size is higher than it */
  readonly high: number;
  /** Whether the emitter is paused by the watermark controller or not */
  readonly isPaused: boolean;
}

/** The async iterator `on` returns. */
export interface EventIterator {
  next(): Promise<EventIteratorResult>;
  return(): Promise<EventIteratorResult>;
  /** Ends the iteration with `err`. */
  throw(err: Error): void;
  [SymbolAsyncIterator](): EventIterator;
  readonly [kWatermarkData]: WatermarkData;
}

/** An emitter `on` can pause: a stream. */
interface PausableEmitter {
  pause(): unknown;
  resume(): unknown;
}

/**
 * What `on` iterates: an EventEmitter or an EventTarget. With watermarks it pauses and
 * resumes it, so then it must be a stream.
 */
type OnEmitter = (EventEmitter | EventTarget) & Partial<PausableEmitter>;

/**
 * An EventEmitter or an EventTarget as the functions that take either see it: they tell
 * which by the methods it has.
 */
interface EmitterOrTarget {
  on?: unknown;
  once?: unknown;
  removeListener?: unknown;
  listeners?: unknown;
  listenerCount?: unknown;
  getMaxListeners?: unknown;
  setMaxListeners?: unknown;
  addEventListener?: unknown;
  removeEventListener?: unknown;
  [kMaxEventTargetListeners]?: unknown;
}

type EmitterMethod = 'on' | 'once' | 'removeListener' | 'listeners' | 'listenerCount' | 'getMaxListeners' | 'setMaxListeners';
type TargetMethod = 'addEventListener' | 'removeEventListener';

// Vela: Node's `typeof emitter.x === 'function'` checks, as type guards.
function hasEmitterMethod(value: EmitterOrTarget, method: EmitterMethod): value is EventEmitter {
  return typeof value[method] === 'function';
}

function hasTargetMethod(value: EmitterOrTarget, method: TargetMethod): value is EventTarget {
  return typeof value[method] === 'function';
}

let EventEmitterAsyncResource: EventEmitterAsyncResourceConstructor | undefined;
// The EventEmitterAsyncResource has to be initialized lazily because event.js
// is loaded so early in the bootstrap process, before async_hooks is available.
//
// This implementation was adapted straight from addaleax's
// eventemitter-asyncresource MIT-licensed userland module.
// https://github.com/addaleax/eventemitter-asyncresource
function lazyEventEmitterAsyncResource(): EventEmitterAsyncResourceConstructor {
  if (EventEmitterAsyncResource === undefined) {
    const {
      AsyncResource,
    } = require('node:async_hooks') as typeof import('node:async_hooks');

    class EventEmitterReferencingAsyncResource extends AsyncResource {
      #eventEmitter: EventEmitterAsyncResource;

      /**
       * @param {EventEmitter} ee
       * @param {string} [type]
       * @param {{
       *   triggerAsyncId?: number,
       *   requireManualDestroy?: boolean,
       * }} [options]
       */
      constructor(ee: EventEmitterAsyncResource, type: string, options?: AsyncResourceOptions) {
        super(type, options);
        this.#eventEmitter = ee;
      }

      /**
       * @type {EventEmitter}
       */
      get eventEmitter(): EventEmitterAsyncResource {
        return this.#eventEmitter;
      }
    }

    EventEmitterAsyncResource =
      class EventEmitterAsyncResource extends EE {
        #asyncResource: EventEmitterReferencingAsyncResource;

        /**
         * @param {{
         *   name?: string,
         *   triggerAsyncId?: number,
         *   requireManualDestroy?: boolean,
         * }} [options]
         */
        constructor(options: string | EventEmitterAsyncResourceOptions | undefined = undefined) {
          let name: string;
          if (typeof options === 'string') {
            name = options;
            options = undefined;
          } else {
            if (new.target === EventEmitterAsyncResource) {
              validateString(options?.name, 'options.name');
            }
            name = options?.name || new.target.name;
          }
          super(options);

          this.#asyncResource = new EventEmitterReferencingAsyncResource(this, name, options);
        }

        /**
         * @param {symbol|string} event
         * @param {any[]} args
         * @returns {boolean}
         */
        emit(event: EventName, ...args: unknown[]): boolean {
          const asyncResource = this.#asyncResource;
          ArrayPrototypeUnshift(args, super.emit, this, event);
          return ReflectApply(asyncResource.runInAsyncScope, asyncResource,
                              args);
        }

        /**
         * @returns {void}
         */
        emitDestroy(): void {
          this.#asyncResource.emitDestroy();
        }

        /**
         * @type {number}
         */
        get asyncId(): number {
          return this.#asyncResource.asyncId();
        }

        /**
         * @type {number}
         */
        get triggerAsyncId(): number {
          return this.#asyncResource.triggerAsyncId();
        }

        /**
         * @type {EventEmitterReferencingAsyncResource}
         */
        get asyncResource(): EventEmitterReferencingAsyncResource {
          return this.#asyncResource;
        }
      };
  }
  return EventEmitterAsyncResource;
}

/**
 * Creates a new `EventEmitter` instance.
 * @param {{ captureRejections?: boolean; }} [opts]
 * @constructs EventEmitter
 */
function EventEmitter(this: EventEmitter, opts?: EventEmitterOptions): void {
  EE.init.call(this, opts);
}
// Vela: TypeScript gives a function declaration no construct signature. `EE` is the same
// function, typed as the constructor it is; the module uses it for `EventEmitter`.
const EE: EventEmitterConstructor = EventEmitter as EventEmitterConstructor;

EE.addAbortListener = addAbortListener;
EE.once = once;
EE.on = on;
EE.getEventListeners = getEventListeners;
EE.getMaxListeners = getMaxListeners;
EE.listenerCount = listenerCount;
// Backwards-compat with node 0.10.x
EE.EventEmitter = EE;

EE.usingDomains = false;

EE.captureRejectionSymbol = kRejection;
ObjectDefineProperty(EE, 'captureRejections', {
  __proto__: null,
  get(): boolean {
    return EE.prototype[kCapture];
  },
  set(value: boolean) {
    validateBoolean(value, 'EventEmitter.captureRejections');

    EE.prototype[kCapture] = value;
  },
  enumerable: true,
});

ObjectDefineProperty(EE, 'EventEmitterAsyncResource', {
  __proto__: null,
  enumerable: true,
  get: lazyEventEmitterAsyncResource,
  set: undefined,
  configurable: true,
});

EE.errorMonitor = kErrorMonitor;

// The default for captureRejections is false
ObjectDefineProperty(EE.prototype, kCapture, {
  __proto__: null,
  value: false,
  writable: true,
  enumerable: false,
});

EE.prototype._events = undefined;
EE.prototype._eventsCount = 0;
EE.prototype._maxListeners = undefined;

// By default EventEmitters will print a warning if more than 10 listeners are
// added to it. This is a useful default which helps finding memory leaks.
let defaultMaxListeners = 10;
let isEventTarget: EventTargetModule['isEventTarget'] | undefined;

function checkListener(listener: unknown): void {
  validateFunction(listener, 'listener');
}

ObjectDefineProperty(EE, 'defaultMaxListeners', {
  __proto__: null,
  enumerable: true,
  get: function(): number {
    return defaultMaxListeners;
  },
  set: function(arg: number) {
    validateNumber(arg, 'defaultMaxListeners', 0);
    defaultMaxListeners = arg;
  },
});

ObjectDefineProperties(EE, {
  kMaxEventTargetListeners: {
    __proto__: null,
    value: kMaxEventTargetListeners,
    enumerable: false,
    configurable: false,
    writable: false,
  },
  kMaxEventTargetListenersWarned: {
    __proto__: null,
    value: kMaxEventTargetListenersWarned,
    enumerable: false,
    configurable: false,
    writable: false,
  },
});

/**
 * Sets the max listeners.
 * @param {number} n
 * @param {EventTarget[] | EventEmitter[]} [eventTargets]
 * @returns {void}
 */
EE.setMaxListeners =
  function(n: number = defaultMaxListeners, ...eventTargets: (EventEmitter | EventTarget)[]): void {
    validateNumber(n, 'setMaxListeners', 0);
    if (eventTargets.length === 0) {
      defaultMaxListeners = n;
    } else {
      if (isEventTarget === undefined)
        isEventTarget = (require('node:internal/event_target') as EventTargetModule).isEventTarget;

      for (let i = 0; i < eventTargets.length; i++) {
        const target = eventTargets[i];
        if (isEventTarget(target)) {
          target[kMaxEventTargetListeners] = n;
          target[kMaxEventTargetListenersWarned] = false;
        } else if (hasEmitterMethod(target, 'setMaxListeners')) {
          target.setMaxListeners(n);
        } else {
          throw new ERR_INVALID_ARG_TYPE(
            'eventTargets',
            ['EventEmitter', 'EventTarget'],
            target);
        }
      }
    }
  };

// If you're updating this function definition, please also update any
// re-definitions, such as the one in the Domain module (lib/domain.js).
EE.init = function(opts?: EventEmitterOptions): void {

  if (this._events === undefined ||
      this._events === ObjectGetPrototypeOf(this)._events) {
    this._events = createEvents();
    this._eventsCount = 0;
    this[kShapeMode] = false;
  } else {
    this[kShapeMode] = true;
  }

  this._maxListeners ||= undefined;


  if (opts?.captureRejections) {
    validateBoolean(opts.captureRejections, 'options.captureRejections');
    this[kCapture] = Boolean(opts.captureRejections);
  } else {
    // Assigning the kCapture property directly saves an expensive
    // prototype lookup in a very sensitive hot path.
    this[kCapture] = EE.prototype[kCapture];
  }
};

// Vela: Node writes `{ __proto__: null }`; TypeScript reads `__proto__` in a literal as a
// property, not the prototype, so the same object is made with `ObjectCreate(null)`.
function createEvents(): EventsMap {
  return ObjectCreate(null);
}

/** What a listener returned, which `captureRejections` treats as a promise if it has `then`. */
interface MaybeThenable {
  then?: unknown;
}

function addCatch(that: EventEmitter, promise: MaybeThenable, type: EventName, args: unknown[]): void {
  if (!that[kCapture]) {
    return;
  }

  // Handle Promises/A+ spec, then could be a getter
  // that throws on second use.
  try {
    const then = promise.then;

    if (typeof then === 'function') {
      then.call(promise, undefined, function(err: unknown) {
        // The callback is called with nextTick to avoid a follow-up
        // rejection from this promise.
        process.nextTick(emitUnhandledRejectionOrErr, that, err, type, args);
      });
    }
  } catch (err) {
    that.emit('error', err);
  }
}

function emitUnhandledRejectionOrErr(ee: EventEmitter, err: unknown, type: EventName, args: unknown[]): void {
  if (typeof ee[kRejection] === 'function') {
    ee[kRejection](err, type, ...args);
  } else {
    // We have to disable the capture rejections mechanism, otherwise
    // we might end up in an infinite loop.
    const prev = ee[kCapture];

    // If the error handler throws, it is not catchable and it
    // will end up in 'uncaughtException'. We restore the previous
    // value of kCapture in case the uncaughtException is present
    // and the exception is handled.
    try {
      ee[kCapture] = false;
      ee.emit('error', err);
    } finally {
      ee[kCapture] = prev;
    }
  }
}

/**
 * Increases the max listeners of the event emitter.
 * @param {number} n
 * @returns {EventEmitter}
 */
EE.prototype.setMaxListeners = function setMaxListeners(n) {
  validateNumber(n, 'setMaxListeners', 0);
  this._maxListeners = n;
  return this;
};

function _getMaxListeners(that: { _maxListeners?: number | undefined }): number {
  if (that._maxListeners === undefined)
    return EE.defaultMaxListeners;
  return that._maxListeners;
}

/**
 * Returns the current max listener value for the event emitter.
 * @returns {number}
 */
EE.prototype.getMaxListeners = function getMaxListeners() {
  return _getMaxListeners(this);
};

/** What `Error.captureStackTrace` gave the place an unhandled `'error'` was emitted from. */
interface CapturedStack {
  stack?: string;
}

function enhanceStackTrace(this: EventEmitter, err: Error, own: CapturedStack): string {
  let ctorInfo = '';
  try {
    const { name } = this.constructor;
    if (name !== 'EventEmitter')
      ctorInfo = ` on ${name} instance`;
  } catch {
    // Continue regardless of error.
  }
  const sep = `\nEmitted 'error' event${ctorInfo} at:\n`;

  const errStack = ArrayPrototypeSlice(
    StringPrototypeSplit(err.stack, '\n'), 1);
  const ownStack = ArrayPrototypeSlice(
    StringPrototypeSplit(own.stack, '\n'), 1);

  // Vela: Node reads `len` and `offset` off the array identicalSequenceRange returns,
  // so both are undefined and the trim below never happens. Kept so: the array's
  // `len` and `offset` properties, which it never has.
  const range: [len: number, offset: number] & { len?: number; offset?: number } = identicalSequenceRange(ownStack, errStack);
  const { len, offset } = range;
  if (len !== undefined && offset !== undefined && len > 0) {
    ArrayPrototypeSplice(ownStack, offset + 1, len - 2,
                         '    [... lines matching original stack trace ...]');
  }

  return err.stack + sep + ArrayPrototypeJoin(ownStack, '\n');
}

/** `ERR_UNHANDLED_ERROR`: what was emitted is its `context`. */
interface UnhandledErrorException extends Error {
  context?: unknown;
}

function getUnhandledErrorException(ee: EventEmitter, args: unknown[]): Error {
  let er: unknown;
  if (args.length > 0)
    er = args[0];
  if (er instanceof Error) {
    try {
      const capture: CapturedStack = {};
      ErrorCaptureStackTrace(capture, EE.prototype.emit);
      ObjectDefineProperty(er, kEnhanceStackBeforeInspector, {
        __proto__: null,
        value: FunctionPrototypeBind(enhanceStackTrace, ee, er, capture),
        configurable: true,
      });
    } catch {
      // Continue regardless of error.
    }

    return er;
  }

  let stringifiedEr: unknown;
  try {
    stringifiedEr = inspect(er);
  } catch {
    stringifiedEr = er;
  }

  // At least give some kind of context to the user
  const err: UnhandledErrorException = new ERR_UNHANDLED_ERROR(stringifiedEr);
  err.context = er;
  return err;
}

/**
 * Synchronously calls each of the listeners registered
 * for the event.
 * @param {string | symbol} type
 * @param {...any} [args]
 * @returns {boolean}
 */
EE.prototype.emit = function emit(type, ...args) {
  let doError = (type === 'error');

  const events = this._events;
  if (events !== undefined) {
    if (doError && events[kErrorMonitor] !== undefined)
      this.emit(kErrorMonitor, ...args);
    doError &&= events.error === undefined;
  } else if (!doError)
    return false;

  // If there is no 'error' event listener then throw.
  if (doError) {
    const er = getUnhandledErrorException(this, args);
    // Note: The comments on the `throw` lines are intentional, they show
    // up in Node's output if this results in an unhandled exception.
    throw er; // Unhandled 'error' event
  }

  // Vela: `events` is set here: without it, `emit` returned or threw above.
  const handler = events![type];

  if (handler === undefined)
    return false;

  if (typeof handler === 'function') {
    const result: unknown = ReflectApply(handler, this, args);

    // We check if result is undefined first because that
    // is the most common case so we do not pay any perf
    // penalty
    if (result !== undefined && result !== null) {
      addCatch(this, result, type, args);
    }
  } else {
    handler[kEmitting]++;
    try {
      for (let i = 0; i < handler.length; ++i) {
        const result: unknown = ReflectApply(handler[i], this, args);

        // We check if result is undefined first because that
        // is the most common case so we do not pay any perf
        // penalty.
        // This code is duplicated because extracting it away
        // would make it non-inlineable.
        if (result !== undefined && result !== null) {
          addCatch(this, result, type, args);
        }
      }
    } finally {
      handler[kEmitting]--;
    }
  }

  return true;
};

function _addListener<T extends EventEmitter>(target: T, type: EventName, listener: Listener, prepend: boolean): T {
  let m: number;
  let events: EventsMap | undefined;
  let existing: Listener | ListenerArray | undefined;

  checkListener(listener);

  events = target._events;
  if (events === undefined) {
    events = target._events = createEvents();
    target._eventsCount = 0;
  } else {
    // To avoid recursion in the case that type === "newListener"! Before
    // adding it to the listeners, first emit "newListener".
    if (events.newListener !== undefined) {
      target.emit('newListener', type,
                  listener.listener ?? listener);

      // Re-assign `events` because a newListener handler could have caused the
      // this._events to be assigned to a new object
      // Vela: a handler that unset it makes the lookup below throw, as in Node.
      events = target._events!;
    }
    existing = events[type];
  }

  if (existing === undefined) {
    // Optimize the case of one listener. Don't need the extra array object.
    events[type] = listener;
    ++target._eventsCount;
  } else {
    if (typeof existing === 'function') {
      // Adding the second element, need to change to array.
      existing = ObjectAssign(prepend ? [listener, existing] : [existing, listener], { [kEmitting]: 0 });
      events[type] = existing;
      // If we've already got an array, just append.
    } else {
      existing = ensureMutableListenerArray(events, type, existing);
      if (prepend) {
        existing.unshift(listener);
      } else {
        existing.push(listener);
      }
    }

    // Check for listener leak
    m = _getMaxListeners(target);
    if (m > 0 && existing.length > m && !existing.warned)
      warnMaxListenersExceeded(target, type, existing, m);
  }

  return target;
}

function warnMaxListenersExceeded(target: EventEmitter, type: EventName, existing: ListenerArray, m: number): void {
  existing.warned = true;
  // No error code for this since it is a Warning
  const w = genericNodeError(
    `Possible EventEmitter memory leak detected. ${existing.length} ${String(type)} listeners ` +
    `added to ${inspect(target, { depth: -1 })}. MaxListeners is ${m}. Use emitter.setMaxListeners() to increase limit`,
    { name: 'MaxListenersExceededWarning', emitter: target, type: type, count: existing.length });
  process.emitWarning(w);
}

/**
 * Adds a listener to the event emitter.
 * @param {string | symbol} type
 * @param {Function} listener
 * @returns {EventEmitter}
 */
EE.prototype.addListener = function addListener(type, listener) {
  return _addListener(this, type, listener, false);
};

EE.prototype.on = EE.prototype.addListener;

/**
 * Adds the `listener` function to the beginning of
 * the listeners array.
 * @param {string | symbol} type
 * @param {Function} listener
 * @returns {EventEmitter}
 */
EE.prototype.prependListener =
    function prependListener(type, listener) {
      return _addListener(this, type, listener, true);
    };

function _onceWrap(target: EventEmitter, type: EventName, listener: Listener): Listener {
  let fired = false;
  function wrapper(...args: unknown[]): unknown {
    if (fired) return;
    fired = true;
    target.removeListener(type, wrapper);
    return ReflectApply(listener, target, args);
  }
  wrapper.listener = listener;
  return wrapper;
}

/**
 * Adds a one-time `listener` function to the event emitter.
 * @param {string | symbol} type
 * @param {Function} listener
 * @returns {EventEmitter}
 */
EE.prototype.once = function once(type, listener) {
  checkListener(listener);

  this.on(type, _onceWrap(this, type, listener));
  return this;
};

/**
 * Adds a one-time `listener` function to the beginning of
 * the listeners array.
 * @param {string | symbol} type
 * @param {Function} listener
 * @returns {EventEmitter}
 */
EE.prototype.prependOnceListener =
    function prependOnceListener(type, listener) {
      checkListener(listener);

      this.prependListener(type, _onceWrap(this, type, listener));
      return this;
    };

/**
 * Removes the specified `listener` from the listeners array.
 * @param {string | symbol} type
 * @param {Function} listener
 * @returns {EventEmitter}
 */
EE.prototype.removeListener =
    function removeListener(type, listener) {
      checkListener(listener);

      const events = this._events;
      if (events === undefined)
        return this;

      let list = events[type];
      if (list === undefined)
        return this;

      if (list === listener || list.listener === listener) {
        this._eventsCount -= 1;

        if (this[kShapeMode]) {
          events[type] = undefined;
        } else if (this._eventsCount === 0) {
          this._events = createEvents();
        } else {
          delete events[type];
        }

        if (events.removeListener !== undefined)
          this.emit('removeListener', type, list.listener || listener);
      } else if (typeof list !== 'function') {
        list = ensureMutableListenerArray(events, type, list);
        let position = -1;

        for (let i = list.length - 1; i >= 0; i--) {
          if (list[i] === listener || list[i].listener === listener) {
            position = i;
            break;
          }
        }

        if (position < 0)
          return this;

        if (position === 0)
          list.shift();
        else {
          spliceOne(list, position);
        }

        if (list.length === 1)
          events[type] = list[0];

        if (events.removeListener !== undefined)
          this.emit('removeListener', type, listener);
      }

      return this;
    };

EE.prototype.off = EE.prototype.removeListener;

/**
 * Removes all listeners from the event emitter. (Only
 * removes listeners for a specific event name if specified
 * as `type`).
 * @param {string | symbol} [type]
 * @returns {EventEmitter}
 */
EE.prototype.removeAllListeners =
    function removeAllListeners(type) {
      const events = this._events;
      if (events === undefined)
        return this;

      // Not listening for removeListener, no need to emit
      if (events.removeListener === undefined) {
        if (arguments.length === 0) {
          this._events = createEvents();
          this._eventsCount = 0;
        } else if (events[type!] !== undefined) {
          if (--this._eventsCount === 0)
            this._events = createEvents();
          else
            delete events[type!];
        }
        this[kShapeMode] = false;
        return this;
      }

      // Emit removeListener for all listeners on all events
      if (arguments.length === 0) {
        for (const key of ReflectOwnKeys(events)) {
          if (key === 'removeListener') continue;
          this.removeAllListeners(key);
        }
        this.removeAllListeners('removeListener');
        this._events = createEvents();
        this._eventsCount = 0;
        this[kShapeMode] = false;
        return this;
      }

      const listeners = events[type!];

      if (typeof listeners === 'function') {
        this.removeListener(type!, listeners);
      } else if (listeners !== undefined) {
        // LIFO order
        for (let i = listeners.length - 1; i >= 0; i--) {
          this.removeListener(type!, listeners[i]);
        }
      }

      return this;
    };

function _listeners(target: EventEmitter, type: EventName, unwrap: boolean): Listener[] {
  const events = target._events;

  if (events === undefined)
    return [];

  const evlistener = events[type];
  if (evlistener === undefined)
    return [];

  if (typeof evlistener === 'function')
    return unwrap ? [evlistener.listener || evlistener] : [evlistener];

  return unwrap ?
    unwrapListeners(evlistener) : arrayClone(evlistener);
}

/**
 * Returns a copy of the array of listeners for the event name
 * specified as `type`.
 * @param {string | symbol} type
 * @returns {Function[]}
 */
EE.prototype.listeners = function listeners(type) {
  return _listeners(this, type, true);
};

/**
 * Returns a copy of the array of listeners and wrappers for
 * the event name specified as `type`.
 * @param {string | symbol} type
 * @returns {Function[]}
 */
EE.prototype.rawListeners = function rawListeners(type) {
  return _listeners(this, type, false);
};

/**
 * Returns the number of listeners listening to event name
 * specified as `type`.
 * @param {string | symbol} type
 * @param {Function} [listener]
 * @returns {number}
 */
EE.prototype.listenerCount = function listenerCount(type, listener) {
  const events = this._events;

  if (events !== undefined) {
    const evlistener = events[type];

    if (typeof evlistener === 'function') {
      if (listener != null) {
        return listener === evlistener || listener === evlistener.listener ? 1 : 0;
      }

      return 1;
    } else if (evlistener !== undefined) {
      if (listener != null) {
        let matching = 0;

        for (let i = 0, l = evlistener.length; i < l; i++) {
          if (evlistener[i] === listener || evlistener[i].listener === listener) {
            matching++;
          }
        }

        return matching;
      }

      return evlistener.length;
    }
  }

  return 0;
};

/**
 * Returns an array listing the events for which
 * the emitter has registered listeners.
 * @returns {(string | symbol)[]}
 */
EE.prototype.eventNames = function eventNames() {
  if (this._eventsCount === 0)
    return [];
  // Vela: with listeners counted, `_events` is set (unset by hand, the lookup throws as in Node).
  const events = this._events!;
  const names: EventName[] = [];
  for (const key of ReflectOwnKeys(events)) {
    // Removed listeners leave the key in place with an `undefined` value.
    if (events[key] !== undefined)
      ArrayPrototypePush(names, key);
  }
  return names;
};

function arrayClone(arr: Listener[]): Listener[] {
  // At least since V8 8.3, this implementation is faster than the previous
  // which always used a simple for-loop
  switch (arr.length) {
    case 2: return [arr[0], arr[1]];
    case 3: return [arr[0], arr[1], arr[2]];
    case 4: return [arr[0], arr[1], arr[2], arr[3]];
    case 5: return [arr[0], arr[1], arr[2], arr[3], arr[4]];
    case 6: return [arr[0], arr[1], arr[2], arr[3], arr[4], arr[5]];
  }
  return ArrayPrototypeSlice(arr);
}

function cloneEventListenerArray(arr: ListenerArray): ListenerArray {
  const copy: ListenerArray = ObjectAssign(arrayClone(arr), { [kEmitting]: 0 });
  if (arr.warned) {
    copy.warned = true;
  }
  return copy;
}

function ensureMutableListenerArray(events: EventsMap, type: EventName, handler: ListenerArray): ListenerArray {
  if (handler[kEmitting] > 0) {
    const copy = cloneEventListenerArray(handler);
    events[type] = copy;
    return copy;
  }
  return handler;
}

function unwrapListeners(arr: ListenerArray): Listener[] {
  const ret = arrayClone(arr);
  for (let i = 0; i < ret.length; ++i) {
    const orig = ret[i].listener;
    if (typeof orig === 'function')
      ret[i] = orig;
  }
  return ret;
}

/**
 * Returns a copy of the array of listeners for the event name
 * specified as `type`.
 * @param {EventEmitter | EventTarget} emitterOrTarget
 * @param {string | symbol} type
 * @returns {Function[]}
 */
function getEventListeners(emitterOrTarget: EventEmitter | EventTarget, type: EventName): (Listener | EventListener | undefined)[] {
  // First check if EventEmitter
  if (hasEmitterMethod(emitterOrTarget, 'listeners')) {
    return emitterOrTarget.listeners(type);
  }
  // Require event target lazily to avoid always loading it
  // Vela: read off the module, not destructured, so `kEvents` keeps its unique symbol type.
  const eventTarget = require('node:internal/event_target') as EventTargetModule;
  if (eventTarget.isEventTarget(emitterOrTarget)) {
    const root = emitterOrTarget[eventTarget.kEvents]?.get(type);
    const listeners: (EventListener | undefined)[] = [];
    let handler = root?.next;
    while (handler?.listener !== undefined) {
      const listener = handler.listener?.deref ?
        handler.listener.deref() : handler.listener;
      listeners.push(listener);
      handler = handler.next;
    }
    return listeners;
  }
  throw new ERR_INVALID_ARG_TYPE('emitter',
                                 ['EventEmitter', 'EventTarget'],
                                 emitterOrTarget);
}

/**
 * Returns the max listeners set.
 * @param {EventEmitter | EventTarget} emitterOrTarget
 * @returns {number}
 */
function getMaxListeners(emitterOrTarget: EventEmitter | EventTarget): number {
  // Vela: Node reads both with `?.`; `!= null` is that check for the guard.
  const value: EmitterOrTarget | null | undefined = emitterOrTarget;
  if (value != null && hasEmitterMethod(value, 'getMaxListeners')) {
    return _getMaxListeners(value);
  } else if (typeof value?.[kMaxEventTargetListeners] === 'number') {
    return value[kMaxEventTargetListeners];
  }

  throw new ERR_INVALID_ARG_TYPE('emitter',
                                 ['EventEmitter', 'EventTarget'],
                                 emitterOrTarget);
}

/**
 * Returns the number of registered listeners for `type`.
 * @param {EventEmitter | EventTarget} emitterOrTarget
 * @param {string | symbol} type
 * @returns {number}
 */
function listenerCount(emitterOrTarget: EventEmitter | EventTarget, type: EventName): number {
  if (hasEmitterMethod(emitterOrTarget, 'listenerCount')) {
    return emitterOrTarget.listenerCount(type);
  }
  const eventTarget = require('node:internal/event_target') as EventTargetModule;
  if (eventTarget.isEventTarget(emitterOrTarget)) {
    return emitterOrTarget[eventTarget.kEvents]?.get(type)?.size ?? 0;
  }
  throw new ERR_INVALID_ARG_TYPE('emitter',
                                 ['EventEmitter', 'EventTarget'],
                                 emitterOrTarget);
}

/**
 * Creates a `Promise` that is fulfilled when the emitter
 * emits the given event.
 * @param {EventEmitter} emitter
 * @param {string | symbol} name
 * @param {{ signal: AbortSignal; }} [options]
 * @returns {Promise}
 */
async function once(emitter: EventEmitter | EventTarget, name: EventName, options: StaticEventEmitterOptions = kEmptyObject): Promise<unknown[]> {
  validateObject(options, 'options');
  const { signal } = options;
  validateAbortSignal(signal, 'options.signal');
  if (signal?.aborted)
    throw new AbortError(undefined, { cause: signal.reason });
  return new Promise((resolve, reject) => {
    const errorListener = (err: unknown) => {
      // Vela: `errorListener` is only added to an emitter with `once`, which has this.
      (emitter as EventEmitter).removeListener(name, resolver);
      if (signal != null) {
        eventTargetAgnosticRemoveListener(signal, 'abort', abortListener);
      }
      reject(err);
    };
    const resolver = (...args: unknown[]) => {
      if (hasEmitterMethod(emitter, 'removeListener')) {
        emitter.removeListener('error', errorListener);
      }
      if (signal != null) {
        eventTargetAgnosticRemoveListener(signal, 'abort', abortListener);
      }
      resolve(args);
    };

    kResistStopPropagation ??= (require('node:internal/event_target') as EventTargetModule).kResistStopPropagation;
    const opts = { __proto__: null, once: true, [kResistStopPropagation]: true };
    eventTargetAgnosticAddListener(emitter, name, resolver, opts);
    if (name !== 'error' && hasEmitterMethod(emitter, 'once')) {
      // EventTarget does not have `error` event semantics like Node
      // EventEmitters, we listen to `error` events only on EventEmitters.
      emitter.once('error', errorListener);
    }
    function abortListener() {
      eventTargetAgnosticRemoveListener(emitter, name, resolver);
      eventTargetAgnosticRemoveListener(emitter, 'error', errorListener);
      reject(new AbortError(undefined, { cause: signal?.reason }));
    }
    if (signal != null) {
      eventTargetAgnosticAddListener(
        signal, 'abort', abortListener, { __proto__: null, once: true, [kResistStopPropagation]: true });
    }
  });
}

function createIterResult(value: unknown, done: boolean): EventIteratorResult {
  return { done, value };
}

/** A listener `once` and `on` add to an EventEmitter or an EventTarget: it takes what it is called with. */
type AgnosticListener = (...args: unknown[]) => unknown;

/** The options `once` and `on` add their listeners with. */
type ListenerFlags = import('node:internal/event_target').AddEventListenerOptions;

function eventTargetAgnosticRemoveListener(emitter: EventEmitter | EventTarget, name: EventName, listener: AgnosticListener, flags?: ListenerFlags): void {
  if (hasEmitterMethod(emitter, 'removeListener')) {
    emitter.removeListener(name, listener);
  } else if (hasTargetMethod(emitter, 'removeEventListener')) {
    emitter.removeEventListener(name, listener, flags);
  } else {
    throw new ERR_INVALID_ARG_TYPE('emitter', 'EventEmitter', emitter);
  }
}

function eventTargetAgnosticAddListener(emitter: EventEmitter | EventTarget, name: EventName, listener: AgnosticListener, flags?: ListenerFlags): void {
  if (hasEmitterMethod(emitter, 'on')) {
    if (flags?.once) {
      emitter.once(name, listener);
    } else {
      emitter.on(name, listener);
    }
  } else if (hasTargetMethod(emitter, 'addEventListener')) {
    emitter.addEventListener(name, listener, flags);
  } else {
    throw new ERR_INVALID_ARG_TYPE('emitter', 'EventEmitter', emitter);
  }
}

/** A `next()` waiting for an event. */
interface PendingNext {
  resolve(result: EventIteratorResult): void;
  reject(reason: unknown): void;
}

/**
 * Returns an `AsyncIterator` that iterates `event` events.
 * @param {EventEmitter} emitter
 * @param {string | symbol} event
 * @param {{
 *    signal: AbortSignal;
 *    close?: string[];
 *    highWaterMark?: number,
 *    lowWaterMark?: number
 *   }} [options]
 * @returns {AsyncIterator}
 */
function on(emitter: OnEmitter, event: EventName, options: StaticEventEmitterIteratorOptions = kEmptyObject): EventIterator {
  // Parameters validation
  validateObject(options, 'options');
  const signal = options.signal;
  validateAbortSignal(signal, 'options.signal');
  if (signal?.aborted)
    throw new AbortError(undefined, { cause: signal.reason });
  // Support both highWaterMark and highWatermark for backward compatibility
  const highWatermark = options.highWaterMark ?? options.highWatermark ?? NumberMAX_SAFE_INTEGER;
  validateInteger(highWatermark, 'options.highWaterMark', 1);
  // Support both lowWaterMark and lowWatermark for backward compatibility
  const lowWatermark = options.lowWaterMark ?? options.lowWatermark ?? 1;
  validateInteger(lowWatermark, 'options.lowWaterMark', 1);

  // Preparing controlling queues and variables
  FixedQueue ??= (require('node:internal/fixed_queue') as typeof import('node:internal/fixed_queue')).default;
  const unconsumedEvents = new FixedQueue<unknown>();
  const unconsumedPromises = new FixedQueue<PendingNext>();
  let paused = false;
  let error: unknown = null;
  let finished = false;
  let size = 0;

  const iterator: EventIterator = {
    next() {
      // First, we consume all unread events
      if (size) {
        const value = unconsumedEvents.shift();
        size--;
        if (paused && size < lowWatermark) {
          // Vela: watermarks need a stream; another emitter throws here, as in Node.
          emitter.resume!(); // Can not be finished yet
          paused = false;
        }
        return PromiseResolve(createIterResult(value, false));
      }

      // Then we error, if an error happened
      // This happens one time if at all, because after 'error'
      // we stop listening
      if (error) {
        const p = PromiseReject(error);
        // Only the first element errors
        error = null;
        return p;
      }

      // If the iterator is finished, resolve to done
      if (finished) return closeHandler();

      // Wait until an event happens
      return new Promise(function(resolve, reject) {
        unconsumedPromises.push({ resolve, reject });
      });
    },

    return() {
      return closeHandler();
    },

    throw(err) {
      if (!err || !(err instanceof Error)) {
        throw new ERR_INVALID_ARG_TYPE('EventEmitter.AsyncIterator',
                                       'Error', err);
      }
      errorHandler(err);
    },
    [SymbolAsyncIterator]() {
      return this;
    },
    [kWatermarkData]: {
      /**
       * The current queue size
       * @returns {number}
       */
      get size() {
        return size;
      },
      /**
       * The low watermark. The emitter is resumed every time size is lower than it
       * @returns {number}
       */
      get low() {
        return lowWatermark;
      },
      /**
       * The high watermark. The emitter is paused every time size is higher than it
       * @returns {number}
       */
      get high() {
        return highWatermark;
      },
      /**
       * It checks whether the emitter is paused by the watermark controller or not
       * @returns {boolean}
       */
      get isPaused() {
        return paused;
      },
    },
  };
  ObjectSetPrototypeOf(iterator, AsyncIteratorPrototype);

  // Adding event handlers
  const { addEventListener, removeAll } = listenersController();
  kFirstEventParam ??= (require('node:internal/events/symbols') as typeof import('node:internal/events/symbols')).kFirstEventParam;
  addEventListener(emitter, event, options[kFirstEventParam] ? eventHandler : function(...args: unknown[]) {
    return eventHandler(args);
  });
  if (event !== 'error' && hasEmitterMethod(emitter, 'on')) {
    addEventListener(emitter, 'error', errorHandler);
  }
  const closeEvents = options?.close;
  if (closeEvents?.length) {
    for (let i = 0; i < closeEvents.length; i++) {
      addEventListener(emitter, closeEvents[i], closeHandler);
    }
  }

  const abortListenerDisposable = signal ? addAbortListener(signal, abortListener) : null;

  return iterator;

  function abortListener() {
    errorHandler(new AbortError(undefined, { cause: signal?.reason }));
  }

  function eventHandler(value: unknown): void {
    if (unconsumedPromises.isEmpty()) {
      size++;
      if (!paused && size > highWatermark) {
        paused = true;
        // Vela: watermarks need a stream; another emitter throws here, as in Node.
        emitter.pause!();
      }
      unconsumedEvents.push(value);
    // Vela: the queue is not empty, so `shift()` gives a value.
    } else unconsumedPromises.shift()!.resolve(createIterResult(value, false));
  }

  function errorHandler(err: unknown): void {
    if (unconsumedPromises.isEmpty()) error = err;
    else unconsumedPromises.shift()!.reject(err);

    closeHandler();
  }

  function closeHandler(): Promise<EventIteratorResult> {
    abortListenerDisposable?.[SymbolDispose]();
    removeAll();
    finished = true;
    paused = false;
    const doneResult = createIterResult(undefined, true);
    while (!unconsumedPromises.isEmpty()) {
      unconsumedPromises.shift()!.resolve(doneResult);
    }

    return PromiseResolve(doneResult);
  }
}

/** A listener `on` added, as `eventTargetAgnosticRemoveListener` takes it back. */
type AddedListener = [emitter: EventEmitter | EventTarget, event: EventName, handler: AgnosticListener, flags?: ListenerFlags];

function listenersController() {
  const listeners: AddedListener[] = [];

  return {
    addEventListener(emitter: EventEmitter | EventTarget, event: EventName, handler: AgnosticListener, flags?: ListenerFlags): void {
      eventTargetAgnosticAddListener(emitter, event, handler, flags);
      ArrayPrototypePush(listeners, [emitter, event, handler, flags]);
    },
    removeAll(): void {
      while (listeners.length > 0) {
        // Vela: the array is not empty, so `pop` gives an entry.
        ReflectApply(eventTargetAgnosticRemoveListener, undefined, ArrayPrototypePop(listeners)!);
      }
    },
  };
}

// Vela: Node's ES module facade for a built-in, written out: `module.exports` as the
// default and `"module.exports"` export, and each of its enumerable properties by name,
// with the accessors' values when the module is loaded. `EventEmitterAsyncResource` is not
// among them: reading it here would load async_hooks with events, which Node does only
// when the property is read.
export default EE;
export { EE as 'module.exports' };
export const {
  usingDomains,
  captureRejectionSymbol,
  captureRejections,
  errorMonitor,
  setMaxListeners,
  init,
} = EE;
const defaultMaxListenersAtLoad = EE.defaultMaxListeners;
export {
  addAbortListener,
  once,
  on,
  getEventListeners,
  getMaxListeners,
  listenerCount,
  EE as EventEmitter,
  defaultMaxListenersAtLoad as defaultMaxListeners,
};
