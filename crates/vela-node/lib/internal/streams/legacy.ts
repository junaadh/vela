// Ported from Node.js v26.12.1, lib/internal/streams/legacy.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

const {
  ArrayIsArray,
  ObjectSetPrototypeOf,
  ReflectOwnKeys,
} = primordials;

import EE from 'node:events';
import type { EventEmitter, EventEmitterConstructor, EventEmitterOptions, Listener } from 'node:events';
import type { NodeStream } from 'node:internal/streams/utils';

/** What `pipe` takes besides the destination. */
export interface PipeOptions {
  /** End the destination when the source ends (true by default). */
  end?: boolean;
}

/** What a stream pipes to: a writable stream, as far as `pipe` uses one. */
export interface PipeDestination extends NodeStream {
  /** Set on `process.stdout` and `process.stderr`, which a pipe does not end. */
  _isStdio?: boolean;
  write(chunk: unknown, encoding?: unknown, callback?: unknown): boolean;
  end(chunk?: unknown, encoding?: unknown, callback?: unknown): unknown;
  destroy(error?: unknown, callback?: unknown): unknown;
}

/** Node's oldest stream: an emitter that can pipe its 'data' to a destination. */
export interface Stream extends EventEmitter {
  readable?: boolean;
  pause?(): unknown;
  resume?(): unknown;
  pipe(dest: PipeDestination, options?: PipeOptions): PipeDestination;
}

/**
 * `Stream`: a function (older code makes its streams with `Stream.call(this)`), whose
 * properties node:stream adds; see lib/stream.ts.
 */
export interface StreamConstructor extends Omit<EventEmitterConstructor, 'prototype'> {
  new (opts?: EventEmitterOptions): Stream;
  (this: Stream, opts?: EventEmitterOptions): void;
  readonly prototype: Stream;
}

// Vela: an anonymous function expression (named `Stream` by its binding), typed as the
// constructor it is.
const Stream: StreamConstructor = function(this: Stream, opts?: EventEmitterOptions): void {
  EE.call(this, opts);
} as StreamConstructor;
ObjectSetPrototypeOf(Stream.prototype, EE.prototype);
ObjectSetPrototypeOf(Stream, EE);

Stream.prototype.pipe = function(this: Stream, dest: PipeDestination, options?: PipeOptions): PipeDestination {
  const source = this;

  function ondata(chunk: unknown): void {
    if (dest.writable && dest.write(chunk) === false && source.pause) {
      source.pause();
    }
  }

  source.on('data', ondata);

  function ondrain(): void {
    if (source.readable && source.resume) {
      source.resume();
    }
  }

  dest.on('drain', ondrain);

  // If the 'end' option is not supplied, dest.end() will be called when
  // source gets the 'end' or 'close' events.  Only dest.end() once.
  if (!dest._isStdio && (!options || options.end !== false)) {
    source.on('end', onend);
    source.on('close', onclose);
  }

  let didOnEnd = false;
  function onend(): void {
    if (didOnEnd) return;
    didOnEnd = true;

    dest.end();
  }


  function onclose(): void {
    if (didOnEnd) return;
    didOnEnd = true;

    if (typeof dest.destroy === 'function') dest.destroy();
  }

  // Don't leave dangling pipes when there are errors.
  function onerror(this: EventEmitter, er: unknown): void {
    cleanup();
    // If we removed the last error handler, trigger an unhandled error event.
    if (this.listenerCount?.('error') === 0) {
      this.emit('error', er);
    }
  }

  prependListener(source, 'error', onerror);
  prependListener(dest, 'error', onerror);

  // Remove all the event listeners that were added.
  function cleanup(): void {
    source.removeListener('data', ondata);
    dest.removeListener('drain', ondrain);

    source.removeListener('end', onend);
    source.removeListener('close', onclose);

    source.removeListener('error', onerror);
    dest.removeListener('error', onerror);

    source.removeListener('end', cleanup);
    source.removeListener('close', cleanup);

    dest.removeListener('close', cleanup);
  }

  source.on('end', cleanup);
  source.on('close', cleanup);

  dest.on('close', cleanup);
  dest.emit('pipe', source);

  // Allow for unix-like usage: A.pipe(B).pipe(C)
  return dest;
};

Stream.prototype.eventNames = function eventNames(this: Stream): (string | symbol)[] {
  const names: (string | symbol)[] = [];
  // Vela: an emitter has `_events` once EventEmitter's constructor has run.
  const events = this._events!;
  for (const key of ReflectOwnKeys(events)) {
    const listeners = events[key];
    if (typeof listeners === 'function' || (ArrayIsArray(listeners) && listeners.length > 0)) {
      names.push(key);
    }
  }
  return names;
};

/**
 * An emitter `prependListener` can add to: Node's, or one another library bundles, which
 * may lack `prependListener`.
 */
interface PrependableEmitter {
  prependListener?(event: string | symbol, fn: Listener): unknown;
  on(event: string | symbol, fn: Listener): unknown;
  _events?: { [event: string | symbol]: Listener | Listener[] | undefined };
}

function prependListener(emitter: PrependableEmitter, event: string | symbol, fn: Listener): unknown {
  // Sadly this is not cacheable as some libraries bundle their own
  // event emitter implementation with them.
  if (typeof emitter.prependListener === 'function')
    return emitter.prependListener(event, fn);

  // This is a hack to make sure that our error handler is attached before any
  // userland ones.  NEVER DO THIS. This is here only because this code needs
  // to continue to work with older versions of Node.js that do not include
  // the prependListener() method. The goal is to eventually remove this hack.
  const listeners = emitter._events?.[event];
  if (!emitter._events || !listeners)
    emitter.on(event, fn);
  else if (ArrayIsArray(listeners))
    listeners.unshift(fn);
  else
    emitter._events[event] = [fn, listeners];
}

export default { Stream, prependListener };
export { Stream, prependListener };
