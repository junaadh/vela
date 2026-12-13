// Ported from Node.js v26.12.1, lib/internal/event_target.js (MIT: see
// crates/vela-node/LICENSE). The code is Node's; Vela's changes are types and ES module
// imports and exports. Vela has no WeakRef or FinalizationRegistry yet: weak listeners
// (`kWeakHandler`) use internal/vela/weak's stand-ins, so they are held strongly and
// never removed by the collector. `inspect` comes from internal/util/inspect, the
// function Node's `require('util').inspect` is.

import EventEmitter from 'node:events';
import { codes } from 'node:internal/errors';
import {
  validateAbortSignal,
  validateObject,
  validateString,
  validateThisInternalField,
  kValidateObjectAllowObjects,
} from 'node:internal/validators';
import {
  customInspectSymbol,
  kEmptyObject,
  kEnumerableProperty,
} from 'node:internal/util';
import { inspect } from 'node:internal/util/inspect';
import type { InspectOptions } from 'node:internal/util/inspect';
import { converters } from 'node:internal/webidl';
import { now } from 'node:internal/perf/utils';
import { SafeFinalizationRegistry, SafeWeakRef } from 'node:internal/vela/weak';
import type { FinalizationRegistration, WeakReference } from 'node:internal/vela/weak';
import type { AbortSignal } from 'node:internal/abort_controller';

const {
  ArrayFrom,
  ArrayPrototypeReduce,
  Boolean,
  Error,
  FunctionPrototypeCall,
  NumberIsInteger,
  ObjectAssign,
  ObjectDefineProperties,
  ObjectDefineProperty,
  ObjectGetOwnPropertyDescriptor,
  ReflectApply,
  SafeMap,
  SafeSet,
  SafeWeakMap,
  SafeWeakSet,
  String,
  Symbol,
  SymbolFor,
  SymbolToStringTag,
} = primordials;

const {
  ERR_EVENT_RECURSION,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_THIS,
  ERR_MISSING_ARGS,
} = codes;

// A unique symbol keeps its type only in a binding that declares it.
const kIsEventTarget: unique symbol = SymbolFor('nodejs.event_target') as typeof kIsEventTarget;
const kIsNodeEventTarget: unique symbol = Symbol('kIsNodeEventTarget') as typeof kIsNodeEventTarget;

// Vela: read one by one, as destructuring would widen their unique symbol types.
const kMaxEventTargetListeners: typeof EventEmitter.kMaxEventTargetListeners = EventEmitter.kMaxEventTargetListeners;
const kMaxEventTargetListenersWarned: typeof EventEmitter.kMaxEventTargetListenersWarned =
  EventEmitter.kMaxEventTargetListenersWarned;

const kEvents: unique symbol = Symbol('kEvents') as typeof kEvents;
const kIsBeingDispatched: unique symbol = Symbol('kIsBeingDispatched') as typeof kIsBeingDispatched;
const kStop: unique symbol = Symbol('kStop') as typeof kStop;
const kTarget: unique symbol = Symbol('kTarget') as typeof kTarget;
const kHandlers: unique symbol = Symbol('kHandlers') as typeof kHandlers;
const kWeakHandler: unique symbol = Symbol('kWeak') as typeof kWeakHandler;
const kResistStopPropagation: unique symbol = Symbol('kResistStopPropagation') as typeof kResistStopPropagation;

const kHybridDispatch: unique symbol = SymbolFor('nodejs.internal.kHybridDispatch') as typeof kHybridDispatch;
const kRemoveWeakListenerHelper: unique symbol =
  Symbol('kRemoveWeakListenerHelper') as typeof kRemoveWeakListenerHelper;
const kCreateEvent: unique symbol = Symbol('kCreateEvent') as typeof kCreateEvent;
const kNewListener: unique symbol = Symbol('kNewListener') as typeof kNewListener;
const kRemoveListener: unique symbol = Symbol('kRemoveListener') as typeof kRemoveListener;
const kIsNodeStyleListener: unique symbol = Symbol('kIsNodeStyleListener') as typeof kIsNodeStyleListener;
const kTrustEvent: unique symbol = Symbol('kTrustEvent') as typeof kTrustEvent;

const kType: unique symbol = Symbol('type') as typeof kType;
const kDetail: unique symbol = Symbol('detail') as typeof kDetail;
const kInPassiveListener: unique symbol = Symbol('kInPassiveListener') as typeof kInPassiveListener;

/** A listener as `addEventListener` takes it: a function, or an object with `handleEvent`. */
export type EventListener =
  ((this: EventTarget, event: Event) => unknown) | { handleEvent?(event: Event): unknown };

export interface EventListenerOptions {
  __proto__?: null;
  capture?: boolean;
}

export interface AddEventListenerOptions extends EventListenerOptions {
  once?: boolean;
  passive?: boolean;
  signal?: AbortSignal;
  /** Node's: the listener runs even after `stopImmediatePropagation()`. */
  [kResistStopPropagation]?: boolean;
  /** Node's: the listener is held weakly, kept alive by this object. */
  [kWeakHandler]?: object;
  /** Node's: the listener gets the value `NodeEventTarget.emit` was given, not an Event. */
  [kIsNodeStyleListener]?: boolean;
}

/** The options `addEventListener` reads, flattened (`validateEventListenerOptions`). */
interface FlatListenerOptions {
  once?: boolean;
  capture?: boolean;
  passive?: boolean;
  signal?: AbortSignal;
  weak?: object;
  resistStopPropagation?: boolean;
  isNodeStyleListener?: boolean;
}

export interface EventInit {
  __proto__?: null;
  bubbles?: boolean;
  cancelable?: boolean;
  composed?: boolean;
  /** Node's: the event is trusted (`isTrusted`). */
  [kTrustEvent]?: boolean;
}

export interface CustomEventInit extends EventInit {
  detail?: unknown;
}

/** The warning `kNewListener` emits when a type has more listeners than the target's maximum. */
interface MaxListenersExceededWarning extends Error {
  target: EventTarget;
  type: string;
  count: number;
}

/** The warning `addEventListener` emits for a listener that is neither a function nor an object. */
interface ListenerArgumentTypeWarning extends Error {
  target: EventTarget;
  type: string | symbol;
}

const isTrustedSet: WeakSet<object> = new SafeWeakSet();
const isTrusted = ObjectGetOwnPropertyDescriptor({
  get isTrusted(): boolean {
    return isTrustedSet.has(this);
  },
}, 'isTrusted')?.get;

const isTrustedDescriptor: PropertyDescriptor = {
  __proto__: null,
  configurable: false,
  enumerable: true,
  get: isTrusted,
};

/** What an Event check reads: its type, whatever the value is. */
interface MaybeEvent {
  [kType]?: unknown;
  [kDetail]?: unknown;
}

function isEvent(value: unknown): value is Event {
  return typeof (value as MaybeEvent | null | undefined)?.[kType] === 'string';
}

class Event {
  #cancelable = false;
  #bubbles = false;
  #composed = false;
  #defaultPrevented = false;
  #timestamp = now();
  #propagationStopped = false;

  declare [kType]: string;
  declare [kTarget]: EventTarget | null;
  declare [kIsBeingDispatched]: boolean;
  declare [kInPassiveListener]: boolean;
  declare [kStop]?: boolean;
  declare readonly isTrusted: boolean;
  declare static readonly NONE: 0;
  declare static readonly CAPTURING_PHASE: 1;
  declare static readonly AT_TARGET: 2;
  declare static readonly BUBBLING_PHASE: 3;

  /**
   * @param {string} type
   * @param {{
   *   bubbles?: boolean,
   *   cancelable?: boolean,
   *   composed?: boolean,
   * }} [options]
   */
  constructor(type: string, options: EventInit | null | undefined = undefined) {
    if (arguments.length === 0)
      throw new ERR_MISSING_ARGS('type');
    if (options != null)
      validateObject(options, 'options');
    this.#bubbles = !!options?.bubbles;
    this.#cancelable = !!options?.cancelable;
    this.#composed = !!options?.composed;

    this[kType] = `${type}`;
    if (options?.[kTrustEvent]) {
      isTrustedSet.add(this);
    }

    this[kTarget] = null;
    this[kIsBeingDispatched] = false;
    this[kInPassiveListener] = false;
  }

  /**
   * @param {string} type
   * @param {boolean} [bubbles]
   * @param {boolean} [cancelable]
   */
  initEvent(type: string, bubbles = false, cancelable = false): void {
    if (arguments.length === 0)
      throw new ERR_MISSING_ARGS('type');

    if (this[kIsBeingDispatched]) {
      return;
    }
    this[kType] = `${type}`;
    this.#bubbles = !!bubbles;
    this.#cancelable = !!cancelable;
  }

  [customInspectSymbol](depth: number, options: InspectOptions): string {
    if (!isEvent(this))
      throw new ERR_INVALID_THIS('Event');
    const name = this.constructor.name;
    if (depth < 0)
      return name;

    const opts = ObjectAssign({}, options, {
      // Vela: NumberIsInteger does not narrow for TypeScript; the depth is a number here.
      depth: NumberIsInteger(options.depth) ? (options.depth as number) - 1 : options.depth,
    });

    return `${name} ${inspect({
      type: this[kType],
      defaultPrevented: this.#defaultPrevented,
      cancelable: this.#cancelable,
      timeStamp: this.#timestamp,
    }, opts)}`;
  }

  stopImmediatePropagation(): void {
    if (!isEvent(this))
      throw new ERR_INVALID_THIS('Event');
    // Spec mention "stopImmediatePropagation should set both "stop propagation"
    // and "stop immediate propagation" flags"
    // cf: from https://dom.spec.whatwg.org/#dom-event-stopimmediatepropagation
    this.stopPropagation();
    this[kStop] = true;
  }

  preventDefault(): void {
    if (!isEvent(this))
      throw new ERR_INVALID_THIS('Event');
    if (!this.#cancelable || this[kInPassiveListener]) return;
    this.#defaultPrevented = true;
  }

  /**
   * @type {EventTarget}
   */
  get target(): EventTarget | null {
    if (!isEvent(this))
      throw new ERR_INVALID_THIS('Event');
    return this[kTarget];
  }

  /**
   * @type {EventTarget}
   */
  get currentTarget(): EventTarget | null {
    if (!isEvent(this))
      throw new ERR_INVALID_THIS('Event');
    return this[kIsBeingDispatched] ? this[kTarget] : null;
  }

  /**
   * @type {EventTarget}
   */
  get srcElement(): EventTarget | null {
    if (!isEvent(this))
      throw new ERR_INVALID_THIS('Event');
    return this[kTarget];
  }

  /**
   * @type {string}
   */
  get type(): string {
    if (!isEvent(this))
      throw new ERR_INVALID_THIS('Event');
    return this[kType];
  }

  /**
   * @type {boolean}
   */
  get cancelable(): boolean {
    if (!isEvent(this))
      throw new ERR_INVALID_THIS('Event');
    return this.#cancelable;
  }

  /**
   * @type {boolean}
   */
  get defaultPrevented(): boolean {
    if (!isEvent(this))
      throw new ERR_INVALID_THIS('Event');
    return this.#cancelable && this.#defaultPrevented;
  }

  /**
   * @type {number}
   */
  get timeStamp(): number {
    if (!isEvent(this))
      throw new ERR_INVALID_THIS('Event');
    return this.#timestamp;
  }


  // The following are non-op and unused properties/methods from Web API Event.
  // These are not supported in Node.js and are provided purely for
  // API completeness.
  /**
   * @returns {EventTarget[]}
   */
  composedPath(): (EventTarget | null)[] {
    if (!isEvent(this))
      throw new ERR_INVALID_THIS('Event');
    return this[kIsBeingDispatched] ? [this[kTarget]] : [];
  }

  /**
   * @type {boolean}
   */
  get returnValue(): boolean {
    if (!isEvent(this))
      throw new ERR_INVALID_THIS('Event');
    return !this.#cancelable || !this.#defaultPrevented;
  }

  /**
   * @type {boolean}
   */
  set returnValue(value: boolean) {
    if (!isEvent(this))
      throw new ERR_INVALID_THIS('Event');

    if (!value) {
      if (!this.#cancelable || this[kInPassiveListener]) return;
      this.#defaultPrevented = true;
    }
  }

  /**
   * @type {boolean}
   */
  get bubbles(): boolean {
    if (!isEvent(this))
      throw new ERR_INVALID_THIS('Event');
    return this.#bubbles;
  }

  /**
   * @type {boolean}
   */
  get composed(): boolean {
    if (!isEvent(this))
      throw new ERR_INVALID_THIS('Event');
    return this.#composed;
  }

  /**
   * @type {number}
   */
  get eventPhase(): number {
    if (!isEvent(this))
      throw new ERR_INVALID_THIS('Event');
    return this[kIsBeingDispatched] ? Event.AT_TARGET : Event.NONE;
  }

  /**
   * @type {boolean}
   */
  get cancelBubble(): boolean {
    if (!isEvent(this))
      throw new ERR_INVALID_THIS('Event');
    return this.#propagationStopped;
  }

  /**
   * @type {boolean}
   */
  set cancelBubble(value: boolean) {
    if (!isEvent(this))
      throw new ERR_INVALID_THIS('Event');
    if (value) {
      this.#propagationStopped = true;
    }
  }

  stopPropagation(): void {
    if (!isEvent(this))
      throw new ERR_INVALID_THIS('Event');
    this.#propagationStopped = true;
  }
}

ObjectDefineProperties(
  Event.prototype, {
    [SymbolToStringTag]: {
      __proto__: null,
      writable: false,
      enumerable: false,
      configurable: true,
      value: 'Event',
    },
    initEvent: kEnumerableProperty,
    stopImmediatePropagation: kEnumerableProperty,
    preventDefault: kEnumerableProperty,
    target: kEnumerableProperty,
    currentTarget: kEnumerableProperty,
    srcElement: kEnumerableProperty,
    type: kEnumerableProperty,
    cancelable: kEnumerableProperty,
    defaultPrevented: kEnumerableProperty,
    timeStamp: kEnumerableProperty,
    composedPath: kEnumerableProperty,
    returnValue: kEnumerableProperty,
    bubbles: kEnumerableProperty,
    composed: kEnumerableProperty,
    eventPhase: kEnumerableProperty,
    cancelBubble: kEnumerableProperty,
    stopPropagation: kEnumerableProperty,
    // Don't conform to the spec with isTrusted. The spec defines it as
    // LegacyUnforgeable but defining it in the constructor has a big
    // performance impact and the property doesn't seem to be useful outside of
    // browsers.
    isTrusted: isTrustedDescriptor,
  });

const staticProps = ['NONE', 'CAPTURING_PHASE', 'AT_TARGET', 'BUBBLING_PHASE'];

ObjectDefineProperties(
  Event,
  ArrayPrototypeReduce(staticProps, (result: PropertyDescriptorMap, staticProp: string, index = 0) => {
    result[staticProp] = {
      __proto__: null,
      writable: false,
      configurable: false,
      enumerable: true,
      value: index,
    };
    return result;
  }, {}),
);

function isCustomEvent(value: unknown): value is CustomEvent {
  return isEvent(value) && ((value as MaybeEvent)?.[kDetail] !== undefined);
}

class CustomEvent<T = unknown> extends Event {
  declare [kDetail]: T | null;

  /**
   * @param {string} type
   * @param {{
   *   bubbles?: boolean,
   *   cancelable?: boolean,
   *   composed?: boolean,
   *   detail?: any,
   * }} [options]
   */
  constructor(type: string, options: CustomEventInit & { detail?: T } = kEmptyObject) {
    if (arguments.length === 0)
      throw new ERR_MISSING_ARGS('type');
    super(type, options);
    this[kDetail] = options?.detail ?? null;
  }

  /**
   * @type {any}
   */
  get detail(): T | null {
    if (!isCustomEvent(this))
      throw new ERR_INVALID_THIS('CustomEvent');
    return this[kDetail];
  }
}

ObjectDefineProperties(CustomEvent.prototype, {
  [SymbolToStringTag]: {
    __proto__: null,
    writable: false,
    enumerable: false,
    configurable: true,
    value: 'CustomEvent',
  },
  detail: kEnumerableProperty,
});

/** What the weak listener registry is told about a listener: where to remove it from. */
interface WeakListenerHeld {
  __proto__?: null;
  eventTarget: WeakReference<EventTarget>;
  listener: Listener;
  eventType: string;
}

/** The registry that removes collected weak listeners, and what keeps each one alive. */
interface WeakListenersState {
  registry: FinalizationRegistration<WeakListenerHeld>;
  map: WeakMap<object, Set<EventListener>>;
}

// Weak listener cleanup
// This has to be lazy for snapshots to work
let weakListenersState: FinalizationRegistration<WeakListenerHeld> | null = null;
// The resource needs to retain the callback so that it doesn't
// get garbage collected now that it's weak.
let objectToWeakListenerMap: WeakMap<object, Set<EventListener>> | null = null;
function weakListeners(): WeakListenersState {
  weakListenersState ??= new SafeFinalizationRegistry<WeakListenerHeld>(
    ({ eventTarget, listener, eventType }) => eventTarget.deref()?.[kRemoveWeakListenerHelper](eventType, listener),
  );
  objectToWeakListenerMap ??= new SafeWeakMap();
  return { registry: weakListenersState, map: objectToWeakListenerMap };
}

const kFlagOnce = 1 << 0;
const kFlagCapture = 1 << 1;
const kFlagPassive = 1 << 2;
const kFlagNodeStyle = 1 << 3;
const kFlagWeak = 1 << 4;
const kFlagRemoved = 1 << 5;
const kFlagResistStopPropagation = 1 << 6;

/** What an event type's listeners hang from: the head of the list. */
export interface ListenerRoot {
  size: number;
  next: Listener | undefined;
  resistStopPropagation: boolean;
}

/** What a listener calls: the listener, or for an object, its `handleEvent`. */
type ListenerCallback = (this: EventTarget, arg: Event) => unknown;

/** A listener, or a weak listener's reference to it, with `deref` telling them apart. */
type HeldListener = (EventListener & { deref?: undefined }) | WeakReference<EventListener & object>;

// The listeners for an EventTarget are maintained as a linked list.
// Unfortunately, the way EventTarget is defined, listeners are accounted
// using the tuple [handler,capture], and even if we don't actually make
// use of capture or bubbling, in order to be spec compliant we have to
// take on the additional complexity of supporting it. Fortunately, using
// the linked list makes dispatching faster, even if adding/removing is
// slower.
class Listener {
  next: Listener | undefined;
  previous: Listener | ListenerRoot | undefined;
  listener: HeldListener;
  flags: number;
  callback: ListenerCallback | WeakReference<ListenerCallback> | undefined;
  weakKeyRef: WeakReference<object> | undefined;

  constructor(eventTarget: EventTarget, eventType: string, previous: Listener | ListenerRoot | undefined,
              listener: EventListener, once: boolean | undefined, capture: boolean | undefined,
              passive: boolean | undefined, isNodeStyleListener: boolean | undefined,
              weak: object | undefined, resistStopPropagation: boolean | undefined) {
    this.next = undefined;
    if (previous !== undefined)
      previous.next = this;
    this.previous = previous;
    this.listener = listener;

    let flags = 0b0;
    if (once)
      flags |= kFlagOnce;
    if (capture)
      flags |= kFlagCapture;
    if (passive)
      flags |= kFlagPassive;
    if (isNodeStyleListener)
      flags |= kFlagNodeStyle;
    if (weak)
      flags |= kFlagWeak;
    if (resistStopPropagation)
      flags |= kFlagResistStopPropagation;
    this.flags = flags;

    this.removed = false;

    if (this.weak && weak !== undefined) {
      // Vela: a weak listener is a function (the only kind Node's code adds).
      const weakListener = listener as ListenerCallback;
      const callback = new SafeWeakRef(weakListener);
      this.callback = callback;
      weakListeners().registry.register(weakListener, {
        __proto__: null,
        // Weak ref so the listener won't hold the eventTarget alive
        eventTarget: new SafeWeakRef(eventTarget),
        listener: this,
        eventType,
      }, this);
      // Store only a WeakRef to the retainer here. Listener instances are
      // Strongly reachable from the EventTarget's listener list for as long
      // as they're registered, so a plain strong reference would keep the
      // retainer (and listener) alive forever, defeating weak retention
      this.weakKeyRef = new SafeWeakRef(weak);
      let retained = weakListeners().map.get(weak);
      if (retained === undefined) {
        retained = new SafeSet();
        weakListeners().map.set(weak, retained);
      }
      retained.add(listener);
      this.listener = callback;
    } else if (typeof listener === 'function') {
      this.callback = listener;
      this.listener = listener;
    } else {
      this.callback = async (...args: [Event]) => {
        if (listener.handleEvent)
          await ReflectApply(listener.handleEvent, listener, args);
      };
      this.listener = listener;
    }
  }

  get once(): boolean {
    return Boolean(this.flags & kFlagOnce);
  }
  get capture(): boolean {
    return Boolean(this.flags & kFlagCapture);
  }
  get passive(): boolean {
    return Boolean(this.flags & kFlagPassive);
  }
  get isNodeStyleListener(): boolean {
    return Boolean(this.flags & kFlagNodeStyle);
  }
  get weak(): boolean {
    return Boolean(this.flags & kFlagWeak);
  }
  get resistStopPropagation(): boolean {
    return Boolean(this.flags & kFlagResistStopPropagation);
  }
  get removed(): boolean {
    return Boolean(this.flags & kFlagRemoved);
  }
  set removed(value: boolean) {
    if (value)
      this.flags |= kFlagRemoved;
    else
      this.flags &= ~kFlagRemoved;
  }

  same(listener: unknown, capture: boolean): boolean {
    const myListener = this.listener.deref !== undefined ? this.listener.deref() : this.listener;
    return myListener === listener && this.capture === capture;
  }

  remove(): void {
    if (this.previous !== undefined)
      this.previous.next = this.next;
    if (this.next !== undefined)
      this.next.previous = this.previous;
    this.removed = true;
    if (this.weak) {
      weakListeners().registry.unregister(this);
      const weakKey = this.weakKeyRef?.deref();
      const listener = derefCallback(this.callback);
      if (weakKey !== undefined && listener !== undefined) {
        const retained = weakListeners().map.get(weakKey);
        if (retained !== undefined) {
          retained.delete(listener);
          if (retained.size === 0)
            weakListeners().map.delete(weakKey);
        }
      }
    }
  }
}

// Vela: Node writes `handler.weak ? handler.callback.deref() : handler.callback`; the
// reference's `deref` tells the two kinds apart for TypeScript (a function has none).
function derefCallback(callback: ListenerCallback | WeakReference<ListenerCallback> | undefined): ListenerCallback | undefined {
  return typeof callback === 'function' ? callback : callback?.deref();
}

function initEventTarget(self: EventTarget): void {
  self[kEvents] = undefined;
  self[kMaxEventTargetListeners] = EventEmitter.defaultMaxListeners;
  self[kMaxEventTargetListenersWarned] = false;
  self[kHandlers] = undefined;
}

function getEventsMap(self: EventTarget): Map<string | symbol, ListenerRoot> {
  if (self[kEvents] === undefined)
    self[kEvents] = new SafeMap();
  return self[kEvents];
}

/** An `on<event>` handler as `defineEventHandler` keeps it: a wrapper calling `handler`. */
interface EventHandlerWrapper {
  (this: EventTarget, ...args: [Event]): unknown;
  handler: unknown;
}

class EventTarget {
  // Used in checking whether an object is an EventTarget. This is a well-known
  // symbol as EventTarget may be used cross-realm.
  // Ref: https://github.com/nodejs/node/pull/33661
  static [kIsEventTarget] = true;

  /** Each event type's listeners. The types are strings: a symbol finds nothing. */
  declare [kEvents]: Map<string | symbol, ListenerRoot> | undefined;
  declare [kMaxEventTargetListeners]: number;
  declare [kMaxEventTargetListenersWarned]: boolean;
  declare [kHandlers]: Map<string, EventHandlerWrapper> | undefined;

  constructor() {
    initEventTarget(this);
  }

  [kNewListener](size: number, type: string, listener: unknown, once: boolean | undefined,
                 capture: boolean | undefined, passive: boolean | undefined, weak: object | undefined): void {
    if (this[kMaxEventTargetListeners] > 0 &&
        size > this[kMaxEventTargetListeners] &&
        !this[kMaxEventTargetListenersWarned]) {
      this[kMaxEventTargetListenersWarned] = true;
      // No error code for this since it is a Warning
      // eslint-disable-next-line no-restricted-syntax
      const w = new Error('Possible EventTarget memory leak detected. ' +
                          `${size} ${type} listeners ` +
                          `added to ${inspect(this, { depth: -1 })}. MaxListeners is ${this[kMaxEventTargetListeners]}. Use ` +
                          'events.setMaxListeners() to increase limit') as MaxListenersExceededWarning;
      w.name = 'MaxListenersExceededWarning';
      w.target = this;
      w.type = type;
      w.count = size;
      process.emitWarning(w);
    }
  }
  [kRemoveListener](size: number, type: string, listener: unknown, capture: boolean): void {}

  /**
   * @callback EventTargetCallback
   * @param {Event} event
   */

  /**
   * @typedef {{ handleEvent: EventTargetCallback }} EventListener
   */

  /**
   * @param {string} type
   * @param {EventTargetCallback|EventListener} listener
   * @param {{
   *   capture?: boolean,
   *   once?: boolean,
   *   passive?: boolean,
   *   signal?: AbortSignal
   * }} [options]
   */
  addEventListener(type: string | symbol, listener: EventListener | null | undefined,
                   options: AddEventListenerOptions | boolean | null = kEmptyObject): void {
    if (!isEventTarget(this))
      throw new ERR_INVALID_THIS('EventTarget');
    if (arguments.length < 2)
      throw new ERR_MISSING_ARGS('type', 'listener');

    let once: boolean | undefined = false;
    let capture: boolean | undefined = false;
    let passive: boolean | undefined = false;
    let isNodeStyleListener: boolean | undefined = false;
    let weak: object | undefined;
    let resistStopPropagation: boolean | undefined = false;

    if (options !== kEmptyObject) {
      // We validateOptions before the validateListener check because the spec
      // requires us to hit getters.
      // Vela: the flattened options in a binding of their own type.
      const flatOptions = validateEventListenerOptions(options);

      once = flatOptions.once;
      capture = flatOptions.capture;
      passive = flatOptions.passive;
      isNodeStyleListener = flatOptions.isNodeStyleListener;
      weak = flatOptions.weak;
      resistStopPropagation = flatOptions.resistStopPropagation;

      const signal = flatOptions.signal;

      validateAbortSignal(signal, 'options.signal');

      if (signal) {
        if (signal.aborted) {
          return;
        }
        signal.addEventListener('abort', () => {
          this.removeEventListener(type, listener, flatOptions);
        }, { __proto__: null, once: true, [kWeakHandler]: this, [kResistStopPropagation]: true });
      }
    }

    if (!validateEventListener(listener)) {
      // The DOM silently allows passing undefined as a second argument
      // No error code for this since it is a Warning
      // eslint-disable-next-line no-restricted-syntax
      const w = new Error(`addEventListener called with ${listener}` +
                          ' which has no effect.') as ListenerArgumentTypeWarning;
      w.name = 'AddEventListenerArgumentTypeWarning';
      w.target = this;
      w.type = type;
      process.emitWarning(w);
      return;
    }

    type = converters.DOMString(type);

    const eventsMap = getEventsMap(this);
    let root = eventsMap.get(type);

    if (root === undefined) {
      root = { size: 1, next: undefined, resistStopPropagation: Boolean(resistStopPropagation) };
      // This is the first handler in our linked list.
      new Listener(this, type, root, listener, once, capture, passive,
                   isNodeStyleListener, weak, resistStopPropagation);
      this[kNewListener](
        root.size,
        type,
        listener,
        once,
        capture,
        passive,
        weak);
      eventsMap.set(type, root);
      return;
    }

    let handler = root.next;
    let previous: Listener | ListenerRoot = root;

    // We have to walk the linked list to see if we have a match
    while (handler !== undefined && !handler.same(listener, Boolean(capture))) {
      previous = handler;
      handler = handler.next;
    }

    if (handler !== undefined) { // Duplicate! Ignore
      return;
    }

    new Listener(this, type, previous, listener, once, capture, passive,
                 isNodeStyleListener, weak, resistStopPropagation);
    root.size++;
    root.resistStopPropagation ||= Boolean(resistStopPropagation);
    this[kNewListener](root.size, type, listener, once, capture, passive, weak);
  }

  /**
   * @param {string} type
   * @param {EventTargetCallback|EventListener} listener
   * @param {{
   *   capture?: boolean,
   * }} [options]
   */
  removeEventListener(type: string | symbol, listener: EventListener | null | undefined,
                      options: EventListenerOptions | boolean | null = kEmptyObject): void {
    if (!isEventTarget(this))
      throw new ERR_INVALID_THIS('EventTarget');
    if (arguments.length < 2)
      throw new ERR_MISSING_ARGS('type', 'listener');
    if (!validateEventListener(listener))
      return;

    type = converters.DOMString(type);
    // Flatten the options argument like addEventListener does.
    // Refs: https://dom.spec.whatwg.org/#concept-flatten-options
    const capture = typeof options === 'boolean' ?
      options : options?.capture === true;

    if (this[kEvents] === undefined)
      return;

    const root = this[kEvents].get(type);
    if (root === undefined || root.next === undefined)
      return;

    let handler: Listener | undefined = root.next;
    while (handler !== undefined) {
      if (handler.same(listener, capture)) {
        handler.remove();
        root.size--;
        if (root.size === 0)
          this[kEvents].delete(type);
        this[kRemoveListener](root.size, type, listener, capture);
        break;
      }
      handler = handler.next;
    }
  }

  [kRemoveWeakListenerHelper](type: string, listener: Listener): void {
    if (this[kEvents] === undefined)
      return;

    const root = this[kEvents].get(type);
    if (root === undefined || root.next === undefined)
      return;

    const capture = listener.capture === true;

    let handler: Listener | undefined = root.next;
    while (handler !== undefined) {
      if (handler === listener) {
        handler.remove();
        root.size--;
        if (root.size === 0)
          this[kEvents].delete(type);
        // Undefined is passed as the listener as the listener was GCed
        this[kRemoveListener](root.size, type, undefined, capture);
        break;
      }
      handler = handler.next;
    }
  }

  /**
   * @param {Event} event
   * @returns {boolean}
   */
  dispatchEvent(event: Event): boolean {
    if (!isEventTarget(this))
      throw new ERR_INVALID_THIS('EventTarget');
    if (arguments.length < 1)
      throw new ERR_MISSING_ARGS('event');

    if (!(event instanceof Event))
      throw new ERR_INVALID_ARG_TYPE('event', 'Event', event);

    if (event[kIsBeingDispatched])
      throw new ERR_EVENT_RECURSION(event.type);

    this[kHybridDispatch](event, event.type, event);
    return event.defaultPrevented !== true;
  }

  [kHybridDispatch](nodeValue: unknown, type: string, event?: Event): true | undefined {
    if (event !== undefined) {
      event[kTarget] = this;
      event[kIsBeingDispatched] = true;
    }

    const root = this[kEvents]?.get(type);
    if (root === undefined || root.next === undefined) {
      if (event !== undefined)
        event[kIsBeingDispatched] = false;
      return true;
    }

    let handler: Listener | undefined = root.next;
    let next: Listener | undefined;

    while (handler !== undefined &&
           (root.resistStopPropagation || handler.passive || event?.[kStop] !== true)) {
      // Cache the next item in case this iteration removes the current one
      next = handler.next;

      if (handler.removed || (event?.[kStop] === true && !handler.resistStopPropagation)) {
        // Deal with the case an event is removed while event handlers are
        // Being processed (removeEventListener called from a listener)
        // And the case of event.stopImmediatePropagation() being called
        // For events not flagged as resistStopPropagation
        handler = next;
        continue;
      }
      if (handler.once) {
        handler.remove();
        root.size--;
        const { listener, capture } = handler;
        this[kRemoveListener](root.size, type, listener, capture);
      }

      // Vela: the Event a listener gets, or for a Node-style listener, the value.
      let arg: unknown;
      try {
        if (handler.isNodeStyleListener) {
          arg = nodeValue;
        } else {
          if (event === undefined) {
            event = this[kCreateEvent](nodeValue, type);
            event[kTarget] = this;
            event[kIsBeingDispatched] = true;
          }
          arg = event;
        }
        // Vela: `handler.weak ? handler.callback.deref() : handler.callback`.
        const callback = derefCallback(handler.callback);
        let result: unknown;
        if (callback) {
          if (handler.passive && !handler.isNodeStyleListener) {
            (arg as Event)[kInPassiveListener] = true;
          }
          result = FunctionPrototypeCall(callback, this, arg);
          if (!handler.isNodeStyleListener) {
            (arg as Event)[kIsBeingDispatched] = false;
          }
        }
        if (result !== undefined && result !== null)
          addCatch(result);
      } catch (err) {
        emitUncaughtException(err);
      } finally {
        if ((arg as NodeStyleValue | null | undefined)?.[kInPassiveListener])
          (arg as NodeStyleValue)[kInPassiveListener] = false;
      }

      handler = next;
    }

    if (event !== undefined)
      event[kIsBeingDispatched] = false;
  }

  [kCreateEvent](nodeValue: unknown, type: string): Event {
    return new CustomEvent(type, { detail: nodeValue });
  }
  // Vela: what inspect shows in the target's place; a subclass's may be any value
  // (AbortSignal's gives the signal itself below depth 0).
  [customInspectSymbol](depth: number, options: InspectOptions): unknown {
    const name = this.constructor.name;
    if (depth < 0)
      return name;

    const opts = ObjectAssign({}, options, {
      // Vela: NumberIsInteger does not narrow for TypeScript; the depth is a number here.
      depth: NumberIsInteger(options.depth) ? (options.depth as number) - 1 : options.depth,
    });

    return `${name} ${inspect({}, opts)}`;
  }
}

/**
 * Vela: what `kHybridDispatch` reads of the value it gave a listener (an Event, or for
 * a Node-style listener, any value): the passive flag.
 */
interface NodeStyleValue {
  [kInPassiveListener]?: boolean;
  [kIsBeingDispatched]?: boolean;
}

ObjectDefineProperties(EventTarget.prototype, {
  addEventListener: kEnumerableProperty,
  removeEventListener: kEnumerableProperty,
  dispatchEvent: kEnumerableProperty,
  [SymbolToStringTag]: {
    __proto__: null,
    writable: false,
    enumerable: false,
    configurable: true,
    value: 'EventTarget',
  },
});

function initNodeEventTarget(self: NodeEventTarget): void {
  initEventTarget(self);
}

/** A listener `NodeEventTarget`'s EventEmitter-style methods take: it gets the emitted value. */
type NodeStyleListener = (this: EventTarget, arg: unknown) => unknown;

class NodeEventTarget extends EventTarget {
  static [kIsNodeEventTarget] = true;
  static defaultMaxListeners = 10;

  constructor() {
    super();
    initNodeEventTarget(this);
  }

  /**
   * @param {number} n
   */
  setMaxListeners(n: number): void {
    if (!isNodeEventTarget(this))
      throw new ERR_INVALID_THIS('NodeEventTarget');
    EventEmitter.setMaxListeners(n, this);
  }

  /**
   * @returns {number}
   */
  getMaxListeners(): number {
    if (!isNodeEventTarget(this))
      throw new ERR_INVALID_THIS('NodeEventTarget');
    return this[kMaxEventTargetListeners];
  }

  /**
   * @returns {string[]}
   */
  eventNames(): (string | symbol)[] {
    if (!isNodeEventTarget(this))
      throw new ERR_INVALID_THIS('NodeEventTarget');
    if (this[kEvents] === undefined)
      return [];
    return ArrayFrom(this[kEvents].keys());
  }

  /**
   * @param {string} type
   * @returns {number}
   */
  listenerCount(type: string): number {
    if (!isNodeEventTarget(this))
      throw new ERR_INVALID_THIS('NodeEventTarget');
    if (this[kEvents] === undefined)
      return 0;
    const root = this[kEvents].get(String(type));
    return root !== undefined ? root.size : 0;
  }

  /**
   * @param {string} type
   * @param {EventTargetCallback|EventListener} listener
   * @param {{
   *   capture?: boolean,
   * }} [options]
   * @returns {NodeEventTarget}
   */
  off(type: string, listener: NodeStyleListener, options?: EventListenerOptions | boolean): this {
    if (!isNodeEventTarget(this))
      throw new ERR_INVALID_THIS('NodeEventTarget');
    this.removeEventListener(type, listener, options);
    return this;
  }

  /**
   * @param {string} type
   * @param {EventTargetCallback|EventListener} listener
   * @param {{
   *   capture?: boolean,
   * }} [options]
   * @returns {NodeEventTarget}
   */
  removeListener(type: string, listener: NodeStyleListener, options?: EventListenerOptions | boolean): this {
    if (!isNodeEventTarget(this))
      throw new ERR_INVALID_THIS('NodeEventTarget');
    this.removeEventListener(type, listener, options);
    return this;
  }

  /**
   * @param {string} type
   * @param {EventTargetCallback|EventListener} listener
   * @returns {NodeEventTarget}
   */
  on(type: string, listener: NodeStyleListener): this {
    if (!isNodeEventTarget(this))
      throw new ERR_INVALID_THIS('NodeEventTarget');
    this.addEventListener(type, listener, { [kIsNodeStyleListener]: true });
    return this;
  }

  /**
   * @param {string} type
   * @param {EventTargetCallback|EventListener} listener
   * @returns {NodeEventTarget}
   */
  addListener(type: string, listener: NodeStyleListener): this {
    if (!isNodeEventTarget(this))
      throw new ERR_INVALID_THIS('NodeEventTarget');
    this.addEventListener(type, listener, { [kIsNodeStyleListener]: true });
    return this;
  }

  /**
   * @param {string} type
   * @param {any} arg
   * @returns {boolean}
   */
  emit(type: string, arg?: unknown): boolean {
    if (!isNodeEventTarget(this))
      throw new ERR_INVALID_THIS('NodeEventTarget');
    validateString(type, 'type');
    const hadListeners = this.listenerCount(type) > 0;
    this[kHybridDispatch](arg, type);
    return hadListeners;
  }

  /**
   * @param {string} type
   * @param {EventTargetCallback|EventListener} listener
   * @returns {NodeEventTarget}
   */
  once(type: string, listener: NodeStyleListener): this {
    if (!isNodeEventTarget(this))
      throw new ERR_INVALID_THIS('NodeEventTarget');
    this.addEventListener(type, listener,
                          { once: true, [kIsNodeStyleListener]: true });
    return this;
  }

  /**
   * @param {string} [type]
   * @returns {NodeEventTarget}
   */
  removeAllListeners(type?: string): this {
    if (!isNodeEventTarget(this))
      throw new ERR_INVALID_THIS('NodeEventTarget');
    if (this[kEvents] === undefined)
      return this;
    if (type !== undefined)
      this[kEvents].delete(String(type));
    else
      this[kEvents].clear();

    return this;
  }
}

ObjectDefineProperties(NodeEventTarget.prototype, {
  setMaxListeners: kEnumerableProperty,
  getMaxListeners: kEnumerableProperty,
  eventNames: kEnumerableProperty,
  listenerCount: kEnumerableProperty,
  off: kEnumerableProperty,
  removeListener: kEnumerableProperty,
  on: kEnumerableProperty,
  addListener: kEnumerableProperty,
  once: kEnumerableProperty,
  emit: kEnumerableProperty,
  removeAllListeners: kEnumerableProperty,
});

// EventTarget API

function validateEventListener(listener: unknown): listener is EventListener {
  if (typeof listener === 'function' ||
      typeof (listener as { handleEvent?: unknown } | null | undefined)?.handleEvent === 'function') {
    return true;
  }

  if (listener == null)
    return false;

  if (typeof listener === 'object') {
    // Require `handleEvent` lazily.
    return true;
  }

  throw new ERR_INVALID_ARG_TYPE('listener', 'EventListener', listener);
}

function validateEventListenerOptions(options: AddEventListenerOptions | boolean | null): FlatListenerOptions {
  if (typeof options === 'boolean')
    return { capture: options };

  if (options === null)
    return kEmptyObject;
  validateObject(options, 'options', kValidateObjectAllowObjects);
  return {
    once: Boolean(options.once),
    capture: Boolean(options.capture),
    passive: Boolean(options.passive),
    signal: options.signal,
    weak: options[kWeakHandler],
    resistStopPropagation: options[kResistStopPropagation] ?? false,
    isNodeStyleListener: Boolean(options[kIsNodeStyleListener]),
  };
}

/** What `isEventTarget` reads of a value: its constructor's brand. */
interface MaybeBranded {
  constructor?: {
    [kIsEventTarget]?: boolean;
    [kIsNodeEventTarget]?: boolean;
  };
}

// Test whether the argument is an event object. This is far from a fool-proof
// test, for example this input will result in a false positive:
// > isEventTarget({ constructor: EventTarget })
// It stands in its current implementation as a compromise.
// Ref: https://github.com/nodejs/node/pull/33661
function isEventTarget(obj: unknown): obj is EventTarget {
  // Vela: `!!` so it is a boolean (Node gives the brand itself, `true` or undefined).
  return !!(obj as MaybeBranded | null | undefined)?.constructor?.[kIsEventTarget];
}

function isNodeEventTarget(obj: unknown): obj is NodeEventTarget {
  return !!(obj as MaybeBranded | null | undefined)?.constructor?.[kIsNodeEventTarget];
}

function addCatch(promise: unknown): void {
  const then = (promise as { then?: unknown }).then;
  if (typeof then === 'function') {
    FunctionPrototypeCall(then, promise, undefined, function(err: unknown) {
      // The callback is called with nextTick to avoid a follow-up
      // rejection from this promise.
      emitUncaughtException(err);
    });
  }
}

function emitUncaughtException(err: unknown): void {
  process.nextTick(() => { throw err; });
}

function makeEventHandler(handler: unknown): EventHandlerWrapper {
  // Event handlers are dispatched in the order they were first set
  // See https://github.com/nodejs/node/pull/35949#issuecomment-722496598
  function eventHandler(this: EventTarget, ...args: [Event]): unknown {
    if (typeof eventHandler.handler !== 'function') {
      return;
    }
    return ReflectApply(eventHandler.handler, this, args);
  }
  eventHandler.handler = handler;
  return eventHandler;
}

function defineEventHandler(emitter: object, name: string, event: string = name): void {
  // 8.1.5.1 Event handlers - basically `on[eventName]` attributes
  const propName = `on${name}`;
  function get(this: EventTarget): unknown {
    validateThisInternalField(this, kHandlers, 'EventTarget');
    return this[kHandlers]?.get(event)?.handler ?? null;
  }
  ObjectDefineProperty(get, 'name', {
    __proto__: null,
    value: `get ${propName}`,
  });

  function set(this: EventTarget, value: unknown): void {
    validateThisInternalField(this, kHandlers, 'EventTarget');
    // Event handler IDL attributes are [LegacyTreatNonObjectAsNull]: values
    // that are neither callable nor objects deactivate the handler.
    // Refs: https://html.spec.whatwg.org/multipage/webappapis.html#event-handler-idl-attributes
    if (typeof value !== 'function' &&
        (typeof value !== 'object' || value === null)) {
      value = null;
    }
    if (this[kHandlers] === undefined)
      this[kHandlers] = new SafeMap();
    let wrappedHandler = this[kHandlers].get(event);
    if (wrappedHandler) {
      const eventsMap = getEventsMap(this);
      if (typeof wrappedHandler.handler === 'function') {
        const root = eventsMap.get(event);
        if (root !== undefined) {
          root.size--;
          this[kRemoveListener](root.size, event, wrappedHandler.handler, false);
        }
      }
      wrappedHandler.handler = value;
      if (typeof wrappedHandler.handler === 'function') {
        const root = eventsMap.get(event);
        if (root !== undefined) {
          root.size++;
          this[kNewListener](root.size, event, value, false, false, false, undefined);
        } else {
          // The wrapper was externally removed from kEvents (e.g. via
          // removeEventListener); re-register it so the handler fires.
          this.addEventListener(event, wrappedHandler);
        }
      }
    } else {
      wrappedHandler = makeEventHandler(value);
      this.addEventListener(event, wrappedHandler);
    }
    this[kHandlers].set(event, wrappedHandler);
  }
  ObjectDefineProperty(set, 'name', {
    __proto__: null,
    value: `set ${propName}`,
  });

  ObjectDefineProperty(emitter, propName, {
    __proto__: null,
    get,
    set,
    configurable: true,
    enumerable: true,
  });
}

export default {
  Event,
  CustomEvent,
  EventTarget,
  NodeEventTarget,
  defineEventHandler,
  initEventTarget,
  initNodeEventTarget,
  kCreateEvent,
  kNewListener,
  kTrustEvent,
  kRemoveListener,
  kEvents,
  kIsBeingDispatched,
  kTarget,
  kWeakHandler,
  kResistStopPropagation,
  isEventTarget,
};
export {
  Event,
  CustomEvent,
  EventTarget,
  NodeEventTarget,
  defineEventHandler,
  initEventTarget,
  initNodeEventTarget,
  kCreateEvent,
  kNewListener,
  kTrustEvent,
  kRemoveListener,
  kEvents,
  kIsBeingDispatched,
  kTarget,
  kWeakHandler,
  kResistStopPropagation,
  isEventTarget,
};
