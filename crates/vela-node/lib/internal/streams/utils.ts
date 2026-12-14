// Ported from Node.js v26.12.1, lib/internal/streams/utils.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`. The checks take any value; where Node's read a property
// off `obj &&`, Vela's first tells `obj` can have properties (`hasProperties`), which
// gives the same answers.

const {
  Symbol,
  SymbolFor,
} = primordials;
// A unique symbol keeps its type only in a binding that declares it.
const SymbolAsyncIterator: typeof globalThis.Symbol.asyncIterator = primordials.SymbolAsyncIterator;
const SymbolIterator: typeof globalThis.Symbol.iterator = primordials.SymbolIterator;

import type { EventEmitter } from 'node:events';

// We need to use SymbolFor to make these globally available
// for interoperability with readable-stream, i.e. readable-stream
// and node core needs to be able to read/write private state
// from each other for proper interoperability.
const kIsDestroyed: unique symbol = SymbolFor('nodejs.stream.destroyed') as typeof kIsDestroyed;
const kIsErrored: unique symbol = SymbolFor('nodejs.stream.errored') as typeof kIsErrored;
const kIsReadable: unique symbol = SymbolFor('nodejs.stream.readable') as typeof kIsReadable;
const kIsWritable: unique symbol = SymbolFor('nodejs.stream.writable') as typeof kIsWritable;
const kIsDisturbed: unique symbol = SymbolFor('nodejs.stream.disturbed') as typeof kIsDisturbed;

const kOnConstructed: unique symbol = Symbol('kOnConstructed') as typeof kOnConstructed;

const kIsClosedPromise: unique symbol = SymbolFor('nodejs.webstream.isClosedPromise') as typeof kIsClosedPromise;
const kControllerErrorFunction: unique symbol =
  SymbolFor('nodejs.webstream.controllerErrorFunction') as typeof kControllerErrorFunction;

const kState: unique symbol = Symbol('kState') as typeof kState;
const kObjectMode = 1 << 0;
const kErrorEmitted = 1 << 1;
const kAutoDestroy = 1 << 2;
const kEmitClose = 1 << 3;
const kDestroyed = 1 << 4;
const kClosed = 1 << 5;
const kCloseEmitted = 1 << 6;
const kErrored = 1 << 7;
const kConstructed = 1 << 8;

/**
 * A stream's `_readableState` or `_writableState` as code outside the stream classes reads
 * it: Node's, or another library's (readable-stream), so any of it may be missing.
 */
export interface StreamStateLike {
  [kState]?: number;
  readable?: boolean | undefined;
  writable?: boolean | undefined;
  destroyed?: boolean;
  /** The error the stream failed with (any value a stream was destroyed with), or null. */
  errored?: unknown;
  ended?: boolean;
  ending?: boolean;
  finished?: boolean;
  length?: number;
  endEmitted?: boolean;
  closed?: boolean;
  autoDestroy?: boolean;
  emitClose?: boolean;
  errorEmitted?: boolean;
  pendingcb?: number;
  objectMode?: boolean;
  highWaterMark?: number;
}

/** A callback a stream calls with the error it ended with, if any. */
export type StreamCallback = (err?: Error | null) => void;

/**
 * A Node stream, or an object that looks like one (a legacy stream, an http message, a
 * readable-stream one): an emitter with whatever of a stream's members it has. The
 * functions that take one test for what they use.
 */
export interface NodeStream extends EventEmitter {
  _readableState?: StreamStateLike | null;
  _writableState?: StreamStateLike | null;
  readable?: boolean;
  writable?: boolean;
  destroyed?: boolean;
  closed?: boolean;
  allowHalfOpen?: boolean;
  readableEnded?: boolean;
  readableErrored?: unknown;
  readableDidRead?: boolean;
  readableAborted?: boolean;
  readableObjectMode?: boolean;
  readableHighWaterMark?: number;
  writableEnded?: boolean;
  writableFinished?: boolean;
  writableErrored?: unknown;
  writableObjectMode?: boolean;
  writableHighWaterMark?: number;
  writableNeedDrain?: boolean;
  [kIsDestroyed]?: boolean;
  [kIsErrored]?: boolean;
  [kIsReadable]?: boolean | null;
  [kIsWritable]?: boolean | null;
  [kIsDisturbed]?: boolean;
  pipe?(destination: NodeStream, options?: { end?: boolean }): unknown;
  write?(chunk: unknown, encoding?: unknown, callback?: unknown): boolean;
  end?(chunk?: unknown, encoding?: unknown, callback?: unknown): unknown;
  read?(n?: number): unknown;
  pause?(): unknown;
  resume?(): unknown;
  destroy?(error?: unknown, callback?: unknown): unknown;
  close?(): unknown;
  // An http message's members, which some of the checks read.
  aborted?: boolean;
  req?: NodeStream | null;
  socket?: unknown;
  setHeader?(...args: never[]): unknown;
  abort?(): void;
  upgradeOrConnect?: unknown;
  _closed?: boolean;
  _defaultKeepAlive?: boolean;
  _removedConnection?: boolean;
  _removedContLen?: boolean;
  _sent100?: boolean;
  _consuming?: boolean;
  _dumped?: boolean;
}

/** A web stream as the checks see one: what tells it apart, and what the stream code reads. */
export interface WebStreamLike {
  pipeThrough?: unknown;
  getReader?: unknown;
  getWriter?: unknown;
  cancel?: unknown;
  abort?: unknown;
  readable?: unknown;
  writable?: unknown;
  [kIsClosedPromise]?: { promise: Promise<unknown> };
  [kControllerErrorFunction]?: (error: Error) => void;
}

/** Any value as the checks read it: they read properties off whatever has them. */
interface MaybeStream extends Omit<NodeStream, 'readable' | 'writable' | 'req' | 'abort' | keyof EventEmitter>, WebStreamLike {
  abort?: unknown;
  readable?: unknown;
  writable?: unknown;
  req?: { upgradeOrConnect?: unknown } | null;
  on?: unknown;
  _events?: unknown;
  [SymbolAsyncIterator]?: unknown;
  [SymbolIterator]?: unknown;
}

// Vela: whether `obj` has properties to read (it is neither null nor undefined).
function hasProperties(obj: unknown): obj is MaybeStream {
  return obj != null;
}

function isReadableNodeStream(obj: unknown, strict = false): obj is NodeStream {
  return !!(
    hasProperties(obj) && obj &&
    typeof obj.pipe === 'function' &&
    typeof obj.on === 'function' &&
    (
      !strict ||
      (typeof obj.pause === 'function' && typeof obj.resume === 'function')
    ) &&
    (!obj._writableState || obj._readableState?.readable !== false) && // Duplex
    (!obj._writableState || obj._readableState) // Writable has .pipe.
  );
}

function isWritableNodeStream(obj: unknown): obj is NodeStream {
  return !!(
    hasProperties(obj) && obj &&
    typeof obj.write === 'function' &&
    typeof obj.on === 'function' &&
    (!obj._readableState || obj._writableState?.writable !== false) // Duplex
  );
}

function isDuplexNodeStream(obj: unknown): obj is NodeStream {
  return !!(
    hasProperties(obj) && obj &&
    (typeof obj.pipe === 'function' && obj._readableState) &&
    typeof obj.on === 'function' &&
    typeof obj.write === 'function'
  );
}

// Vela: a boolean (Node's gives whichever operand decided, which callers only test).
function isNodeStream(obj: unknown): obj is NodeStream {
  return !!(
    hasProperties(obj) && obj &&
    (
      obj._readableState ||
      obj._writableState ||
      (typeof obj.write === 'function' && typeof obj.on === 'function') ||
      (typeof obj.pipe === 'function' && typeof obj.on === 'function')
    )
  );
}

function isReadableStream(obj: unknown): obj is WebStreamLike {
  return !!(
    hasProperties(obj) && obj &&
    !isNodeStream(obj) &&
    typeof obj.pipeThrough === 'function' &&
    typeof obj.getReader === 'function' &&
    typeof obj.cancel === 'function'
  );
}

function isWritableStream(obj: unknown): obj is WebStreamLike {
  return !!(
    hasProperties(obj) && obj &&
    !isNodeStream(obj) &&
    typeof obj.getWriter === 'function' &&
    typeof obj.abort === 'function'
  );
}

function isTransformStream(obj: unknown): obj is WebStreamLike {
  return !!(
    hasProperties(obj) && obj &&
    !isNodeStream(obj) &&
    typeof obj.readable === 'object' &&
    typeof obj.writable === 'object'
  );
}

function isWebStream(obj: unknown): obj is WebStreamLike {
  return isReadableStream(obj) || isWritableStream(obj) || isTransformStream(obj);
}

function isIterable(obj: unknown, isAsync?: boolean): obj is Iterable<unknown> | AsyncIterable<unknown> {
  if (!hasProperties(obj)) return false;
  if (isAsync === true) return typeof obj[SymbolAsyncIterator] === 'function';
  if (isAsync === false) return typeof obj[SymbolIterator] === 'function';
  return typeof obj[SymbolAsyncIterator] === 'function' ||
    typeof obj[SymbolIterator] === 'function';
}

function isDestroyed(stream: unknown): boolean | null {
  if (!isNodeStream(stream)) return null;
  const wState = stream._writableState;
  const rState = stream._readableState;
  const state = wState || rState;
  return !!(stream.destroyed || stream[kIsDestroyed] || state?.destroyed);
}

// Have been end():d.
function isWritableEnded(stream: unknown): boolean | null {
  if (!isWritableNodeStream(stream)) return null;
  if (stream.writableEnded === true) return true;
  const wState = stream._writableState;
  if (wState?.errored) return false;
  if (typeof wState?.ended !== 'boolean') return null;
  return wState.ended;
}

// Have emitted 'finish'.
function isWritableFinished(stream: unknown, strict?: boolean): boolean | null {
  if (!isWritableNodeStream(stream)) return null;
  if (stream.writableFinished === true) return true;
  const wState = stream._writableState;
  if (wState?.errored) return false;
  if (typeof wState?.finished !== 'boolean') return null;
  return !!(
    wState.finished ||
    (strict === false && wState.ended === true && wState.length === 0)
  );
}

// Have been push(null):d.
function isReadableEnded(stream: unknown): boolean | null {
  if (!isReadableNodeStream(stream)) return null;
  if (stream.readableEnded === true) return true;
  const rState = stream._readableState;
  if (!rState || rState.errored) return false;
  if (typeof rState?.ended !== 'boolean') return null;
  return rState.ended;
}

// Have emitted 'end'.
function isReadableFinished(stream: unknown, strict?: boolean): boolean | null {
  if (!isReadableNodeStream(stream)) return null;
  const rState = stream._readableState;
  if (rState?.errored) return false;
  if (typeof rState?.endEmitted !== 'boolean') return null;
  return !!(
    rState.endEmitted ||
    (strict === false && rState.ended === true && rState.length === 0)
  );
}

function isReadable(stream: unknown): boolean | null {
  if (hasProperties(stream) && stream && stream[kIsReadable] != null) return stream[kIsReadable];
  if (typeof (hasProperties(stream) ? stream.readable : undefined) !== 'boolean') return null;
  if (isDestroyed(stream)) return false;
  return isReadableNodeStream(stream) &&
    !!stream.readable &&
    !isReadableFinished(stream);
}

function isWritable(stream: unknown): boolean | null {
  if (hasProperties(stream) && stream && stream[kIsWritable] != null) return stream[kIsWritable];
  if (typeof (hasProperties(stream) ? stream.writable : undefined) !== 'boolean') return null;
  if (isDestroyed(stream)) return false;
  return isWritableNodeStream(stream) &&
    !!stream.writable &&
    !isWritableEnded(stream);
}

/** Which sides `isFinished` looks at. */
interface FinishedOptions {
  readable?: boolean;
  writable?: boolean;
}

function isFinished(stream: unknown, opts?: FinishedOptions): boolean | null {
  if (!isNodeStream(stream)) {
    return null;
  }

  if (isDestroyed(stream)) {
    return true;
  }

  if (opts?.readable !== false && isReadable(stream)) {
    return false;
  }

  if (opts?.writable !== false && isWritable(stream)) {
    return false;
  }

  return true;
}

function isWritableErrored(stream: unknown): unknown {
  if (!isNodeStream(stream)) {
    return null;
  }

  if (stream.writableErrored) {
    return stream.writableErrored;
  }

  return stream._writableState?.errored ?? null;
}

function isReadableErrored(stream: unknown): unknown {
  if (!isNodeStream(stream)) {
    return null;
  }

  if (stream.readableErrored) {
    return stream.readableErrored;
  }

  return stream._readableState?.errored ?? null;
}

function isClosed(stream: unknown): boolean | null | undefined {
  if (!isNodeStream(stream)) {
    return null;
  }

  if (typeof stream.closed === 'boolean') {
    return stream.closed;
  }

  const wState = stream._writableState;
  const rState = stream._readableState;

  if (
    typeof wState?.closed === 'boolean' ||
    typeof rState?.closed === 'boolean'
  ) {
    return wState?.closed || rState?.closed;
  }

  if (typeof stream._closed === 'boolean' && isOutgoingMessage(stream)) {
    return stream._closed;
  }

  return null;
}

function isOutgoingMessage(stream: NodeStream): boolean {
  return (
    typeof stream._closed === 'boolean' &&
    typeof stream._defaultKeepAlive === 'boolean' &&
    typeof stream._removedConnection === 'boolean' &&
    typeof stream._removedContLen === 'boolean'
  );
}

function isServerResponse(stream: NodeStream): boolean {
  return (
    typeof stream._sent100 === 'boolean' &&
    isOutgoingMessage(stream)
  );
}

function isServerRequest(stream: NodeStream): boolean {
  return (
    typeof stream._consuming === 'boolean' &&
    typeof stream._dumped === 'boolean' &&
    stream.req?.upgradeOrConnect === undefined
  );
}

function willEmitClose(stream: unknown): boolean | null {
  if (!isNodeStream(stream)) return null;

  const wState = stream._writableState;
  const rState = stream._readableState;
  const state = wState || rState;

  return (!state && isServerResponse(stream)) || !!(
    state?.autoDestroy &&
    state.emitClose &&
    state.closed === false
  );
}

function isDisturbed(stream: unknown): boolean {
  return !!(hasProperties(stream) && stream && (
    stream[kIsDisturbed] ??
    (stream.readableDidRead || stream.readableAborted)
  ));
}

function isErrored(stream: unknown): boolean {
  return !!(hasProperties(stream) && stream && (
    stream[kIsErrored] ??
    stream.readableErrored ??
    stream.writableErrored ??
    stream._readableState?.errorEmitted ??
    stream._writableState?.errorEmitted ??
    stream._readableState?.errored ??
    stream._writableState?.errored
  ));
}

export {
  kOnConstructed,
  isDestroyed,
  kIsDestroyed,
  isDisturbed,
  kIsDisturbed,
  isErrored,
  kIsErrored,
  isReadable,
  kIsReadable,
  kIsClosedPromise,
  kControllerErrorFunction,
  kIsWritable,
  isClosed,
  isDuplexNodeStream,
  isFinished,
  isIterable,
  isReadableNodeStream,
  isReadableStream,
  isReadableEnded,
  isReadableFinished,
  isReadableErrored,
  isNodeStream,
  isWebStream,
  isWritable,
  isWritableNodeStream,
  isWritableStream,
  isWritableEnded,
  isWritableFinished,
  isWritableErrored,
  isServerRequest,
  isServerResponse,
  willEmitClose,
  isTransformStream,
  kState,
  // bitfields
  kObjectMode,
  kErrorEmitted,
  kAutoDestroy,
  kEmitClose,
  kDestroyed,
  kClosed,
  kCloseEmitted,
  kErrored,
  kConstructed,
};
