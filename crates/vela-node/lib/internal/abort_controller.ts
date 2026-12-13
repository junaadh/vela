// Ported from Node.js v26.12.1, lib/internal/abort_controller.js (MIT: see
// crates/vela-node/LICENSE). The code is Node's; Vela's changes are types and ES module
// imports and exports, and two things Vela lacks:
// - WeakRef and FinalizationRegistry: internal/vela/weak's stand-ins hold signals
//   strongly, so a timeout or composite signal is never collected (its timer is still
//   unref'd, so it does not keep the process alive).
// - Workers and structured clone: nothing can transfer a signal, so the transfer hooks
//   (`kTransfer`, `kTransferList`, `kDeserialize`, `markTransferMode`) are left out;
//   `transferableAbortSignal` and `transferableAbortController` validate and give out
//   the signal as it is.
// `DOMException`, Node's `internalBinding('messaging').DOMException`, is the class of
// internal/per_context/domexception.

// Modeled very closely on the AbortController implementation
// in https://github.com/mysticatea/abort-controller (MIT license)

import {
  defineEventHandler,
  EventTarget,
  Event,
  kTrustEvent,
  kNewListener,
  kRemoveListener,
  kResistStopPropagation,
  kWeakHandler,
} from 'node:internal/event_target';
import EventEmitter from 'node:events';
import {
  customInspectSymbol,
  kEmptyObject,
  kEnumerableProperty,
} from 'node:internal/util';
import { inspect } from 'node:internal/util/inspect';
import type { InspectOptions } from 'node:internal/util/inspect';
import { codes } from 'node:internal/errors';
import {
  converters,
  createInterfaceConverter,
  createSequenceConverter,
} from 'node:internal/webidl';
import {
  validateObject,
  validateUint32,
  kValidateObjectAllowObjects,
} from 'node:internal/validators';
import { DOMException } from 'node:internal/per_context/domexception';
import {
  clearTimeout,
  setTimeout,
} from 'node:timers';
import assert from 'node:internal/assert';
import { SafeFinalizationRegistry, SafeWeakRef } from 'node:internal/vela/weak';
import type { WeakReference } from 'node:internal/vela/weak';

const {
  ArrayPrototypePush,
  ObjectAssign,
  ObjectDefineProperties,
  ObjectDefineProperty,
  ObjectSetPrototypeOf,
  PromiseResolve,
  PromiseWithResolvers,
  SafeSet,
  Symbol,
  SymbolToStringTag,
} = primordials;

// A unique symbol keeps its type only in a binding that declares it.
const kMaxEventTargetListeners: typeof EventEmitter.kMaxEventTargetListeners = EventEmitter.kMaxEventTargetListeners;
const {
  ERR_ILLEGAL_CONSTRUCTOR,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_THIS,
} = codes;

const kDontThrowSymbol: unique symbol = Symbol('kDontThrowSymbol') as typeof kDontThrowSymbol;

/** What `AbortSignal.any`'s cleanup is told: the source and the signal following it. */
interface DependantSignalHeld {
  sourceSignalRef: WeakReference<AbortSignal>;
  dependantSignalRef: WeakReference<AbortSignal>;
}

/** What a source's cleanup is told: the source and the composite signal it feeds. */
interface SourceSignalHeld {
  sourceSignalRef: WeakReference<AbortSignal>;
  composedSignalRef: WeakReference<AbortSignal>;
}

const clearTimeoutRegistry = new SafeFinalizationRegistry(clearTimeout);
const dependantSignalsCleanupRegistry = new SafeFinalizationRegistry<DependantSignalHeld>(
  ({ sourceSignalRef, dependantSignalRef }) => {
    sourceSignalsCleanupRegistry.unregister(dependantSignalRef);

    const sourceSignal = sourceSignalRef.deref();
    if (sourceSignal === undefined) {
      return;
    }
    sourceSignal[kDependantSignals]?.delete(dependantSignalRef);
  });

const gcPersistentSignals: Set<AbortSignal> = new SafeSet();

const sourceSignalsCleanupRegistry = new SafeFinalizationRegistry<SourceSignalHeld>(({ sourceSignalRef, composedSignalRef }) => {
  const composedSignal = composedSignalRef.deref();
  if (composedSignal !== undefined) {
    composedSignal[kSourceSignals]?.delete(sourceSignalRef);

    if (composedSignal[kSourceSignals]?.size === 0) {
      // This signal will no longer abort. There's no need to keep it in the gcPersistentSignals set.
      gcPersistentSignals.delete(composedSignal);
    }
  }
});

const kAborted: unique symbol = Symbol('kAborted') as typeof kAborted;
const kReason: unique symbol = Symbol('kReason') as typeof kReason;
const kTimeout: unique symbol = Symbol('kTimeout') as typeof kTimeout;
const kMakeTransferable: unique symbol = Symbol('kMakeTransferable') as typeof kMakeTransferable;
const kComposite: unique symbol = Symbol('kComposite') as typeof kComposite;
const kFollowing: unique symbol = Symbol('kFollowing') as typeof kFollowing;
const kResultSignalWeakRef: unique symbol = Symbol('kResultSignalWeakRef') as typeof kResultSignalWeakRef;
const kSourceSignals: unique symbol = Symbol('kSourceSignals') as typeof kSourceSignals;
const kDependantSignals: unique symbol = Symbol('kDependantSignals') as typeof kDependantSignals;

function customInspect(self: AbortSignal | AbortController, obj: object, depth: number,
                       options: InspectOptions): AbortSignal | AbortController | string {
  if (depth < 0)
    return self;

  const opts = ObjectAssign({}, options, {
    // Vela: a depth that is not null is a number here.
    depth: options.depth === null ? null : (options.depth as number) - 1,
  });

  return `${self.constructor.name} ${inspect(obj, opts)}`;
}

/** What the brand check reads: a signal has its aborted flag. */
interface MaybeAbortSignal {
  [kAborted]?: boolean;
}

function validateThisAbortSignal(obj: unknown): asserts obj is AbortSignal {
  if ((obj as MaybeAbortSignal | null | undefined)?.[kAborted] === undefined)
    throw new ERR_INVALID_THIS('AbortSignal');
}

function refreshCompositeSignal(signal: AbortSignal): void {
  if (!signal[kComposite] || signal[kAborted] || !signal[kSourceSignals]?.size) {
    return;
  }

  for (const sourceSignalWeakRef of signal[kSourceSignals]) {
    const sourceSignal = sourceSignalWeakRef.deref();
    if (sourceSignal === undefined) {
      signal[kSourceSignals].delete(sourceSignalWeakRef);
      continue;
    }

    if (sourceSignal[kAborted]) {
      abortSignal(signal, sourceSignal[kReason]);
      return;
    }
  }
}

function followCompositeSignal(signal: AbortSignal): void {
  if (signal[kFollowing] || signal[kAborted] || !signal[kSourceSignals]?.size) {
    return;
  }

  const resultSignalWeakRef = signal[kResultSignalWeakRef] ??= new SafeWeakRef(signal);

  for (const sourceSignalWeakRef of signal[kSourceSignals]) {
    const sourceSignal = sourceSignalWeakRef.deref();
    if (sourceSignal === undefined) {
      signal[kSourceSignals].delete(sourceSignalWeakRef);
      continue;
    }

    if (sourceSignal[kAborted]) {
      abortSignal(signal, sourceSignal[kReason]);
      return;
    }

    sourceSignal[kDependantSignals] ??= new SafeSet();
    sourceSignal[kDependantSignals].add(resultSignalWeakRef);
    dependantSignalsCleanupRegistry.register(signal, {
      sourceSignalRef: sourceSignalWeakRef,
      dependantSignalRef: resultSignalWeakRef,
    });
    // Nested composites share their sources' WeakRefs, so use this signal's
    // own WeakRef as the unregister token. Otherwise collecting an inner
    // composite would also unregister the outer composite from its sources.
    sourceSignalsCleanupRegistry.register(sourceSignal, {
      sourceSignalRef: sourceSignalWeakRef,
      composedSignalRef: resultSignalWeakRef,
    }, resultSignalWeakRef);
  }

  signal[kFollowing] = true;
}

// Because the AbortSignal timeout cannot be canceled, we don't want the
// presence of the timer alone to keep the AbortSignal from being garbage
// collected if it otherwise no longer accessible. We also don't want the
// timer to keep the Node.js process open on it's own. Therefore, we wrap
// the AbortSignal in a WeakRef and have the setTimeout callback close
// over the WeakRef rather than directly over the AbortSignal, and we unref
// the created timer object. Separately, we add the signal to a
// FinalizerRegistry that will clear the timeout when the signal is gc'd.
function setWeakAbortSignalTimeout(weakRef: WeakReference<AbortSignal>, delay: number): VelaTimeout {
  const timeout = setTimeout(() => {
    const signal = weakRef.deref();
    if (signal !== undefined) {
      clearTimeoutRegistry.unregister(signal);
      gcPersistentSignals.delete(signal);
      abortSignal(
        signal,
        new DOMException(
          'The operation was aborted due to timeout',
          'TimeoutError'));
    }
  }, delay);
  timeout.unref();
  return timeout;
}

/** What an AbortSignal is made with (Node's private constructor's `init`). */
interface AbortSignalInit {
  aborted?: boolean;
  reason?: unknown;
  transferable?: boolean;
  composite?: boolean;
}

class AbortSignal extends EventTarget {
  #brand: undefined;

  declare [kAborted]: boolean;
  declare [kReason]: unknown;
  declare [kComposite]: boolean;
  declare [kTimeout]?: boolean;
  declare [kFollowing]?: boolean;
  declare [kResultSignalWeakRef]?: WeakReference<AbortSignal>;
  declare [kSourceSignals]?: Set<WeakReference<AbortSignal>>;
  declare [kDependantSignals]?: Set<WeakReference<AbortSignal>>;
  declare onabort: ((this: AbortSignal, event: Event) => unknown) | null;

  static {
    converters.AbortSignal = createInterfaceConverter(
      'AbortSignal',
      (value): value is AbortSignal => typeof value === 'object' && value !== null && #brand in value,
    );
  }

  /**
   * @param {symbol | undefined} dontThrowSymbol
   * @param {{
   *   aborted? : boolean,
   *   reason? : any,
   *   transferable? : boolean,
   *   composite? : boolean,
   * }} [init]
   * @private
   */
  constructor(dontThrowSymbol: symbol | undefined = undefined, init: AbortSignalInit = kEmptyObject) {
    if (dontThrowSymbol !== kDontThrowSymbol) {
      throw new ERR_ILLEGAL_CONSTRUCTOR();
    }
    super();

    this[kMaxEventTargetListeners] = 0;
    const {
      aborted = false,
      reason = undefined,
      composite = false,
    } = init;
    this[kAborted] = aborted;
    this[kReason] = reason;
    this[kComposite] = composite;
    // Vela: `if (transferable) markTransferMode(this, false, true);` (nothing transfers).
  }

  /**
   * @type {boolean}
   */
  get aborted(): boolean {
    validateThisAbortSignal(this);
    refreshCompositeSignal(this);
    return !!this[kAborted];
  }

  /**
   * @type {any}
   */
  get reason(): unknown {
    validateThisAbortSignal(this);
    refreshCompositeSignal(this);
    return this[kReason];
  }

  throwIfAborted(): void {
    validateThisAbortSignal(this);
    refreshCompositeSignal(this);
    if (this[kAborted]) {
      throw this[kReason];
    }
  }

  [customInspectSymbol](depth: number, options: InspectOptions): AbortSignal | AbortController | string {
    return customInspect(this, {
      aborted: this.aborted,
    }, depth, options);
  }

  /**
   * @param {any} [reason]
   * @returns {AbortSignal}
   */
  static abort(
    reason: unknown = new DOMException('This operation was aborted', 'AbortError')): AbortSignal {
    return new AbortSignal(kDontThrowSymbol, { aborted: true, reason });
  }

  /**
   * @param {number} delay
   * @returns {AbortSignal}
   */
  static timeout(delay: number): AbortSignal {
    validateUint32(delay, 'delay', false);
    const signal = new AbortSignal(kDontThrowSymbol);
    signal[kTimeout] = true;
    clearTimeoutRegistry.register(
      signal,
      setWeakAbortSignalTimeout(new SafeWeakRef(signal), delay),
      signal);
    return signal;
  }

  /**
   * @param {AbortSignal[]} signals
   * @returns {AbortSignal}
   */
  static any(signals: Iterable<AbortSignal>): AbortSignal {
    const signalsArray = converters['sequence<AbortSignal>'](
      signals,
      { __proto__: null, context: 'signals' },
    );

    const resultSignal = new AbortSignal(kDontThrowSymbol, { composite: true });
    if (!signalsArray.length) {
      return resultSignal;
    }

    const resultSourceSignals: Set<WeakReference<AbortSignal>> = resultSignal[kSourceSignals] = new SafeSet();

    // Track if we have any timeout signals
    let hasTimeoutSignals = false;

    for (let i = 0; i < signalsArray.length; i++) {
      const signal = signalsArray[i];

      // Check if this is a timeout signal
      if (signal[kTimeout]) {
        hasTimeoutSignals = true;

        // Add the timeout signal to gcPersistentSignals to keep it alive
        // This is what the kNewListener method would do when adding abort listeners
        gcPersistentSignals.add(signal);
      }

      refreshCompositeSignal(signal);
      if (signal[kAborted]) {
        abortSignal(resultSignal, signal[kReason]);
        return resultSignal;
      }

      if (!signal[kComposite]) {
        const signalWeakRef = new SafeWeakRef(signal);
        resultSourceSignals.add(signalWeakRef);
      } else if (!signal[kSourceSignals]) {
        continue;
      } else {
        for (const sourceSignalWeakRef of signal[kSourceSignals]) {
          const sourceSignal = sourceSignalWeakRef.deref();
          if (!sourceSignal) {
            continue;
          }
          assert(!sourceSignal[kComposite]);

          if (sourceSignal[kAborted]) {
            abortSignal(resultSignal, sourceSignal[kReason]);
            return resultSignal;
          }

          if (resultSourceSignals.has(sourceSignalWeakRef)) {
            continue;
          }
          resultSourceSignals.add(sourceSignalWeakRef);
        }
      }
    }

    if (hasTimeoutSignals && resultSourceSignals.size > 0) {
      resultSignal[kTimeout] = true;
    }

    // Preserve abort state even if sources are collected before this signal is
    // observed. Following uses weak references so unused signals can be collected.
    followCompositeSignal(resultSignal);

    return resultSignal;
  }

  [kNewListener](size: number, type: string, listener: unknown, once: boolean | undefined,
                 capture: boolean | undefined, passive: boolean | undefined, weak: object | undefined): void {
    super[kNewListener](size, type, listener, once, capture, passive, weak);

    if (this[kComposite] && type === 'abort' && !this.aborted && size === 1) {
      followCompositeSignal(this);
    }

    const isTimeoutOrNonEmptyCompositeSignal = this[kTimeout] || (this[kComposite] && this[kSourceSignals]?.size);
    if (isTimeoutOrNonEmptyCompositeSignal &&
        type === 'abort' &&
        !this.aborted &&
        !weak &&
        size === 1) {
      // If this is a timeout signal, or a non-empty composite signal, and we're adding a non-weak abort
      // listener, then we don't want it to be gc'd while the listener
      // is attached and the timer still hasn't fired. So, we retain a
      // strong ref that is held for as long as the listener is registered.
      gcPersistentSignals.add(this);
    }
  }

  [kRemoveListener](size: number, type: string, listener: unknown, capture: boolean): void {
    super[kRemoveListener](size, type, listener, capture);
    const isTimeoutOrNonEmptyCompositeSignal = this[kTimeout] || (this[kComposite] && this[kSourceSignals]?.size);
    if (isTimeoutOrNonEmptyCompositeSignal && type === 'abort' && size === 0) {
      gcPersistentSignals.delete(this);
    }
  }
}

converters['sequence<AbortSignal>'] = createSequenceConverter(converters.AbortSignal);

function ClonedAbortSignal(): AbortSignal {
  return new AbortSignal(kDontThrowSymbol, { transferable: true });
}

ObjectDefineProperties(AbortSignal.prototype, {
  aborted: kEnumerableProperty,
});

ObjectDefineProperty(AbortSignal.prototype, SymbolToStringTag, {
  __proto__: null,
  writable: false,
  enumerable: false,
  configurable: true,
  value: 'AbortSignal',
});

defineEventHandler(AbortSignal.prototype, 'abort');

// https://dom.spec.whatwg.org/#dom-abortsignal-abort
function abortSignal(signal: AbortSignal, reason: unknown): void {
  // 1. If signal is aborted, then return.
  if (signal[kAborted]) return;

  // 2. Set signal's abort reason to reason if it is given;
  //    otherwise to a new "AbortError" DOMException.
  signal[kAborted] = true;
  signal[kReason] = reason;

  // 3. Let dependentSignalsToAbort be a new list.
  const dependentSignalsToAbort: AbortSignal[] = ObjectSetPrototypeOf([], null);

  // 4. For each dependentSignal of signal's dependent signals:
  signal[kDependantSignals]?.forEach((s) => {
    const dependentSignal = s.deref();
    // 1. If dependentSignal is not aborted, then:
    if (dependentSignal && !dependentSignal[kAborted]) {
      // 1. Set dependentSignal's abort reason to signal's abort reason.
      dependentSignal[kReason] = reason;
      dependentSignal[kAborted] = true;
      // 2. Append dependentSignal to dependentSignalsToAbort.
      ArrayPrototypePush(dependentSignalsToAbort, dependentSignal);
    }
  });

  // 5. Run the abort steps for signal
  runAbort(signal);

  // 6. For each dependentSignal of dependentSignalsToAbort,
  //    run the abort steps for dependentSignal.
  for (let i = 0; i < dependentSignalsToAbort.length; i++) {
    const dependentSignal = dependentSignalsToAbort[i];
    runAbort(dependentSignal);
    // A transitively-aborted dependent signal can never abort again, so there
    // is no longer any reason to keep it alive. Dropping it from
    // gcPersistentSignals lets it be collected, which in turn prunes its
    // WeakRef from its sources' kDependantSignals sets. Otherwise, an observed
    // composite that follows a long-lived source stays retained forever and
    // its entry accumulates in that source's kDependantSignals.
    gcPersistentSignals.delete(dependentSignal);
  }

  // Clean up the signal from gcPersistentSignals
  gcPersistentSignals.delete(signal);

  // If this is a composite signal, also remove all of its source signals from gcPersistentSignals
  // when they get dereferenced from the signal's kSourceSignals set
  if (signal[kComposite] && signal[kSourceSignals]) {
    signal[kSourceSignals].forEach((sourceWeakRef) => {
      const sourceSignal = sourceWeakRef.deref();
      if (sourceSignal) {
        gcPersistentSignals.delete(sourceSignal);
      }
    });
  }
}

// To run the abort steps for an AbortSignal signal
function runAbort(signal: AbortSignal): void {
  const event = new Event('abort', {
    [kTrustEvent]: true,
  });
  signal.dispatchEvent(event);
}

class AbortController {
  #signal: AbortSignal | undefined;

  /**
   * @type {AbortSignal}
   */
  get signal(): AbortSignal {
    this.#signal ??= new AbortSignal(kDontThrowSymbol);

    return this.#signal;
  }

  /**
   * @param {any} [reason]
   */
  abort(reason: unknown = new DOMException('This operation was aborted', 'AbortError')): void {
    abortSignal(this.#signal ??= new AbortSignal(kDontThrowSymbol), reason);
  }

  [customInspectSymbol](depth: number, options: InspectOptions): AbortSignal | AbortController | string {
    return customInspect(this, {
      signal: this.signal,
    }, depth, options);
  }

  static [kMakeTransferable](): AbortController {
    const controller = new AbortController();
    controller.#signal = new AbortSignal(kDontThrowSymbol, { transferable: true });
    return controller;
  }
}

/**
 * Enables the AbortSignal to be transferable using structuredClone/postMessage.
 * @param {AbortSignal} signal
 * @returns {AbortSignal}
 */
function transferableAbortSignal(signal: AbortSignal): AbortSignal {
  if ((signal as MaybeAbortSignal | null | undefined)?.[kAborted] === undefined)
    throw new ERR_INVALID_ARG_TYPE('signal', 'AbortSignal', signal);
  // Vela: `markTransferMode(signal, false, true);` (nothing transfers).
  return signal;
}

/**
 * Creates an AbortController with a transferable AbortSignal
 * @returns {AbortController}
 */
function transferableAbortController(): AbortController {
  return AbortController[kMakeTransferable]();
}

/**
 * @param {AbortSignal} signal
 * @param {any} resource
 * @returns {Promise<void>}
 */
async function aborted(signal: AbortSignal, resource: object): Promise<Event | void> {
  converters.AbortSignal(signal, { __proto__: null, context: 'signal' });
  validateObject(resource, 'resource', kValidateObjectAllowObjects);
  if (signal.aborted)
    return PromiseResolve();
  const abortPromise = PromiseWithResolvers<Event | void>();
  const opts = { __proto__: null, [kWeakHandler]: resource, once: true, [kResistStopPropagation]: true };
  signal.addEventListener('abort', abortPromise.resolve, opts);
  return abortPromise.promise;
}

ObjectDefineProperties(AbortController.prototype, {
  signal: kEnumerableProperty,
  abort: kEnumerableProperty,
});

ObjectDefineProperty(AbortController.prototype, SymbolToStringTag, {
  __proto__: null,
  writable: false,
  enumerable: false,
  configurable: true,
  value: 'AbortController',
});

export default {
  AbortController,
  AbortSignal,
  ClonedAbortSignal,
  abortSignal,
  aborted,
  transferableAbortSignal,
  transferableAbortController,
};
export {
  AbortController,
  AbortSignal,
  ClonedAbortSignal,
  abortSignal,
  aborted,
  transferableAbortSignal,
  transferableAbortController,
};
