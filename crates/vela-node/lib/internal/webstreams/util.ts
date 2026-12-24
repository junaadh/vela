// Ported from Node.js v26.12.1, lib/internal/webstreams/util.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and `copyArrayBuffer` written in JavaScript.
// Streams are not transferred between threads yet, so there is no `lazyTransfer`.

const {
  Array,
  ArrayBufferPrototypeGetByteLength,
  ArrayBufferPrototypeGetDetached,
  ArrayBufferPrototypeSlice,
  DataViewPrototypeGetBuffer,
  DataViewPrototypeGetByteLength,
  DataViewPrototypeGetByteOffset,
  FunctionPrototypeCall,
  MathMax,
  NumberIsNaN,
  ObjectFreeze,
  Promise,
  PromisePrototypeThen,
  PromiseReject,
  PromiseResolve,
  Symbol,
  TypedArrayPrototypeGetBuffer,
  TypedArrayPrototypeGetByteLength,
  TypedArrayPrototypeGetByteOffset,
  TypedArrayPrototypeSet,
  Uint8Array,
} = primordials;

import { codes } from 'node:internal/errors';
import { inspect, type InspectOptionsStylized } from 'node:internal/util/inspect';
import assert from 'node:internal/assert';
import { isDataView } from 'node:internal/util/types';
import { validateFunction } from 'node:internal/validators';

const { ERR_INVALID_ARG_VALUE } = codes;

const {
  constants: { kPending },
  getPromiseDetails,
} = internalBinding('util');

export const kState: unique symbol = Symbol('kState') as typeof kState;
export const kType: unique symbol = Symbol('kType') as typeof kType;

/** A promise with its resolvers, both gone once nothing may settle it. */
export interface PromiseRecord<T = unknown> {
  promise: Promise<T>;
  // Methods, so that a record of any value may stand where one of `unknown` is kept.
  resolve?(value: T): void;
  reject?(reason: unknown): void;
}

export function getNonWritablePropertyDescriptor<T>(value: T): PropertyDescriptor & { __proto__: null } {
  return {
    __proto__: null,
    configurable: true,
    value,
  };
}

export function extractHighWaterMark(value: unknown, defaultHWM: number): number {
  if (value === undefined) return defaultHWM;
  const coercedValue = +(value as number);
  if (NumberIsNaN(coercedValue) ||
      coercedValue < 0)
    throw new ERR_INVALID_ARG_VALUE.RangeError('strategy.highWaterMark', value);
  return coercedValue;
}

export type SizeAlgorithm = (chunk: unknown) => unknown;

// The default size algorithm is never exposed to user code, so a single
// shared function avoids one closure allocation per stream.
export const defaultSizeAlgorithm: SizeAlgorithm = () => 1;

export function extractSizeAlgorithm(size: unknown): SizeAlgorithm {
  if (size === undefined) return defaultSizeAlgorithm;
  validateFunction(size, 'strategy.size');
  return size as SizeAlgorithm;
}

// Node returns `this` when too deep, which in a plain call is undefined.
export function customInspect(depth: number, options: InspectOptionsStylized, name: string, data: object): string | undefined {
  if (depth < 0)
    return undefined;

  const opts = {
    ...options,
    depth: options.depth == null ? null : options.depth - 1,
  };

  return `${name} ${inspect(data, opts)}`;
}

// These use the original prototype getters so that user tampering with
// the buffer, byteLength, and byteOffset properties is not observed.

export function ArrayBufferViewGetBuffer(view: ArrayBufferView): ArrayBuffer {
  return (isDataView(view) ?
    DataViewPrototypeGetBuffer(view as DataView) :
    TypedArrayPrototypeGetBuffer(view as Uint8Array)) as ArrayBuffer;
}

export function ArrayBufferViewGetByteLength(view: ArrayBufferView): number {
  return isDataView(view) ?
    DataViewPrototypeGetByteLength(view as DataView) :
    TypedArrayPrototypeGetByteLength(view as Uint8Array);
}

export function ArrayBufferViewGetByteOffset(view: ArrayBufferView): number {
  return isDataView(view) ?
    DataViewPrototypeGetByteOffset(view as DataView) :
    TypedArrayPrototypeGetByteOffset(view as Uint8Array);
}

export function cloneAsUint8Array(view: ArrayBufferView): Uint8Array {
  const buffer = ArrayBufferViewGetBuffer(view);
  const byteOffset = ArrayBufferViewGetByteOffset(view);
  const byteLength = ArrayBufferViewGetByteLength(view);
  return new Uint8Array(
    ArrayBufferPrototypeSlice(buffer, byteOffset, byteOffset + byteLength),
  );
}

export function canCopyArrayBuffer(
  toBuffer: ArrayBuffer, toIndex: number, fromBuffer: ArrayBuffer, fromIndex: number, count: number,
): boolean {
  return toBuffer !== fromBuffer &&
    !ArrayBufferPrototypeGetDetached(toBuffer) &&
    !ArrayBufferPrototypeGetDetached(fromBuffer) &&
    toIndex + count <= ArrayBufferPrototypeGetByteLength(toBuffer) &&
    fromIndex + count <= ArrayBufferPrototypeGetByteLength(fromBuffer);
}

export function copyArrayBuffer(
  toBuffer: ArrayBuffer, toIndex: number, fromBuffer: ArrayBuffer, fromIndex: number, count: number,
): void {
  TypedArrayPrototypeSet(new Uint8Array(toBuffer, toIndex, count), new Uint8Array(fromBuffer, fromIndex, count));
}

export function isBrandCheck<T>(brand: string): (value: unknown) => value is T {
  return (value: unknown): value is T => {
    const branded = value as { [kState]?: unknown; [kType]?: unknown } | null | undefined;
    return branded != null &&
           branded[kState] !== undefined &&
           branded[kType] === brand;
  };
}

// Backing store for the spec's [[queue]]: a power-of-two ring buffer
// instead of a plain array. Default readable/writable controller queues
// store each entry as (value, size) in two consecutive slots via the *Pair
// methods; the byte controller queue stores its records in single slots.
export class Queue<T = unknown> {
  head = 0;
  tail = 0;
  length = 0;
  capacityMask: number;
  list: unknown[];
  dequeuedSize = 0;

  constructor(listLength = 8) {
    this.capacityMask = listLength - 1;
    this.list = new Array(listLength);
  }

  push(entry: T): void {
    if (this.length === this.list.length) this.grow();
    const tail = this.tail;
    this.list[tail] = entry;
    this.tail = (tail + 1) & this.capacityMask;
    this.length++;
  }

  shift(): T {
    const head = this.head;
    const list = this.list;
    const entry = list[head];
    list[head] = undefined;
    this.head = (head + 1) & this.capacityMask;
    if (--this.length === 0) this.rewind();
    return entry as T;
  }

  peek(): T {
    return this.list[this.head] as T;
  }

  pushPair(value: unknown, size: unknown): void {
    if (this.length * 2 === this.list.length) this.grow();
    const tail = this.tail;
    const list = this.list;
    list[tail] = value;
    list[tail + 1] = size;
    this.tail = (tail + 2) & this.capacityMask;
    this.length++;
  }

  shiftPair(): unknown {
    const head = this.head;
    const list = this.list;
    const value = list[head];
    this.dequeuedSize = list[head + 1] as number;
    list[head] = undefined;
    list[head + 1] = undefined;
    this.head = (head + 2) & this.capacityMask;
    if (--this.length === 0) this.rewind();
    return value;
  }

  peekPairValue(): unknown {
    return this.list[this.head];
  }

  grow(): void {
    const list = this.list;
    const capacity = list.length;
    const head = this.head;
    if (head !== 0) {
      const relinearized = new Array(capacity * 2);
      let n = 0;
      for (let i = head; i < capacity; i++) relinearized[n++] = list[i];
      for (let i = 0; i < head; i++) relinearized[n++] = list[i];
      this.list = relinearized;
      this.head = 0;
    } else {
      list.length = capacity * 2;
    }
    this.tail = capacity;
    this.capacityMask = (capacity * 2) - 1;
  }

  rewind(): void {
    this.head = 0;
    this.tail = 0;
    if (this.list.length > 1024) {
      this.list.length = 8;
      this.capacityMask = 0b111;
    }
  }
}

// Controllers start out with (and are reset to) this shared immutable
// empty queue, so constructing a stream never allocates queue storage.
export const kEmptyQueue: Queue<never> = ObjectFreeze(new Queue<never>(0));

/** The part of a controller's state that holds its queue. */
export interface QueueState {
  queue: Queue;
  queueTotalSize: number;
}

export interface Queued {
  [kState]: QueueState;
}

export function materializeQueue<T>(state: { queue: Queue<T> }): Queue<T> {
  const queue = state.queue;
  if (queue === kEmptyQueue)
    return state.queue = new Queue<T>();
  return queue;
}

export function dequeueValue(controller: Queued): unknown {
  const state = controller[kState];
  const queue = state.queue;
  assert(queue.length);
  const value = queue.shiftPair();
  state.queueTotalSize = MathMax(0, state.queueTotalSize - queue.dequeuedSize);
  return value;
}

export function resetQueue(controller: Queued): void {
  const state = controller[kState];
  state.queue = kEmptyQueue;
  state.queueTotalSize = 0;
}

export function peekQueueValue(controller: Queued): unknown {
  const state = controller[kState];
  assert(state.queue.length);
  return state.queue.peekPairValue();
}

export function enqueueValueWithSize(controller: Queued, value: unknown, size: unknown): void {
  const state = controller[kState];
  const coercedSize = +(size as number);
  if (NumberIsNaN(coercedSize) ||
      coercedSize < 0 ||
      coercedSize === Infinity) {
    throw new ERR_INVALID_ARG_VALUE.RangeError('size', size);
  }
  materializeQueue(state).pushPair(value, coercedSize);
  state.queueTotalSize += coercedSize;
}

// The exact number of arguments passed through to the user callback is
// observable and must be preserved.
export function createPromiseCallbackNoParams(name: string, fn: unknown, thisArg: unknown): () => Promise<unknown> {
  validateFunction(fn, name);
  return async () => FunctionPrototypeCall(fn as () => unknown, thisArg);
}

// Raw variants that skip the async wrapper's implicit result promise.
// Consumers of a raw callback invoke it inside try/catch and route the
// result through thenAlgorithmResult() below.
export function createRawCallback1Param(name: string, fn: unknown, thisArg: unknown): (arg: unknown) => unknown {
  validateFunction(fn, name);
  return (arg: unknown) => FunctionPrototypeCall(fn as (arg: unknown) => unknown, thisArg, arg);
}

export function createRawCallback2Params(
  name: string, fn: unknown, thisArg: unknown,
): (arg1: unknown, arg2: unknown) => unknown {
  validateFunction(fn, name);
  return (arg1: unknown, arg2: unknown) =>
    FunctionPrototypeCall(fn as (a: unknown, b: unknown) => unknown, thisArg, arg1, arg2);
}

// A single shared, forever-resolved promise used to enqueue a reaction at
// the next microtask checkpoint without allocating a fresh promise.
export const kResolvedPromise: Promise<undefined> = PromiseResolve(undefined);

// Returned by an internal algorithm to signal that it parked the
// operation and takes responsibility for delivering the fulfilled (or
// rejected) continuation itself later, instead of settling a promise
// (see the transform stream source pull algorithm).
export const kParkedAlgorithmResult: unique symbol = Symbol('kParkedAlgorithmResult') as typeof kParkedAlgorithmResult;

// Wires the (possibly non-thenable) result of an underlying algorithm
// callback to its fulfilled/rejected continuations. A non-thenable result
// means fulfillment is guaranteed and no then() lookup is observable, so
// the fulfillment step is enqueued directly at the exact microtask
// position the coerced promise's reaction would have had.
export function thenAlgorithmResult(
  result: unknown, onFulfilled: () => void, onRejected: (error: unknown) => void,
): void {
  if (result === kParkedAlgorithmResult)
    return;
  if (result === null ||
      (typeof result !== 'object' && typeof result !== 'function')) {
    PromisePrototypeThen(kResolvedPromise, onFulfilled);
  } else {
    PromisePrototypeThen(PromiseResolve(result), onFulfilled, onRejected);
  }
}

export function createPromiseCallback1Param(
  name: string, fn: unknown, thisArg: unknown,
): (arg: unknown) => Promise<unknown> {
  validateFunction(fn, name);
  return async (arg: unknown) => FunctionPrototypeCall(fn as (arg: unknown) => unknown, thisArg, arg);
}

export function createPromiseCallback2Params(
  name: string, fn: unknown, thisArg: unknown,
): (arg1: unknown, arg2: unknown) => Promise<unknown> {
  validateFunction(fn, name);
  return async (arg1: unknown, arg2: unknown) =>
    FunctionPrototypeCall(fn as (a: unknown, b: unknown) => unknown, thisArg, arg1, arg2);
}

export function isPromisePending(promise: Promise<unknown> | undefined): boolean {
  if (promise === undefined) return false;
  const details = getPromiseDetails(promise);
  return details?.[0] === kPending;
}

// Shared shapes for lazily-materialized { promise, resolve, reject }
// records whose settlement is already known.
export function resolvedRecord(): PromiseRecord<undefined> {
  return {
    promise: PromiseResolve(undefined),
    resolve: undefined,
    reject: undefined,
  };
}

export function rejectedHandledRecord(error: unknown): PromiseRecord<never> {
  const record: PromiseRecord<never> = {
    promise: PromiseReject(error),
    resolve: undefined,
    reject: undefined,
  };
  setPromiseHandled(record.promise);
  return record;
}

// A single shared, forever-pending promise carried by the duck-typed
// promise records that pipeTo and tee install on their internal reader
// and writer: the probes on the erroring/release paths see a pending
// promise, and setPromiseHandled skips it so that no reaction ever
// accumulates on it.
export const kPendingPromise: Promise<never> = new Promise<never>(() => {});

export function setPromiseHandled(promise: Promise<unknown>): void {
  if (promise === kPendingPromise)
    return;
  PromisePrototypeThen(promise, undefined, () => {});
}

export async function nonOpFlush(): Promise<void> {}

// Shared non-op for the start/pull/write algorithm callbacks.
export function nonOpCallback(): void {}

export async function nonOpCancel(): Promise<void> {}

const utilExports = {
  ArrayBufferViewGetBuffer,
  ArrayBufferViewGetByteLength,
  ArrayBufferViewGetByteOffset,
  Queue,
  canCopyArrayBuffer,
  cloneAsUint8Array,
  copyArrayBuffer,
  createPromiseCallbackNoParams,
  createPromiseCallback1Param,
  createPromiseCallback2Params,
  createRawCallback1Param,
  createRawCallback2Params,
  customInspect,
  defaultSizeAlgorithm,
  dequeueValue,
  enqueueValueWithSize,
  extractHighWaterMark,
  extractSizeAlgorithm,
  getNonWritablePropertyDescriptor,
  isBrandCheck,
  isPromisePending,
  kEmptyQueue,
  kParkedAlgorithmResult,
  kPendingPromise,
  kResolvedPromise,
  kState,
  kType,
  materializeQueue,
  nonOpCallback,
  nonOpCancel,
  nonOpFlush,
  peekQueueValue,
  rejectedHandledRecord,
  resetQueue,
  resolvedRecord,
  setPromiseHandled,
  thenAlgorithmResult,
};

export { utilExports as 'module.exports' };
export default utilExports;
