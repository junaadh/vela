// What the ported modules see that Node's typings do not give: Vela's host modules
// (Node's `internalBinding`), and `process` as the prelude makes it.

declare module 'vela:node/process' {
  export function platform(): string;
  export function arch(): string;
  export function cwd(): string;
  /** The environment as `[name, value, name, value, ...]`. */
  export function environment(): string[];
  /** Node's `process.reallyExit`: ends the run with `code`; nothing catches it. */
  export function reallyExit(code: number): never;
  /** Writes `text` (as UTF-8) to file descriptor 1 or 2, whole, before returning. */
  export function writeString(fd: number, text: string): void;
  /** Writes `bytes` to file descriptor 1 or 2, whole, before returning. */
  export function writeBytes(fd: number, bytes: Uint8Array): void;
  /** Whether file descriptor `fd` is a terminal. */
  export function isatty(fd: number): boolean;
  /** `process.argv` as the embedder set it: `[execPath, entry, ...args]`. */
  export function argv(): string[];
  export function execPath(): string;
  /** Vela's own version (`process.versions.vela`). */
  export function velaVersion(): string;
  export function pid(): number;
  export function ppid(): number;
  /** Seconds and nanoseconds since an arbitrary point (monotonic). */
  export function hrtime(): [number, number];
  /** Seconds since the process started. */
  export function uptime(): number;
  /** libuv's uv_os_umask: sets the mask (when given), giving the one before. */
  export function umask(mask?: number): number;
  /** Changes the working directory: 0, or libuv's (negative) error number. */
  export function chdir(directory: string): number;
  /**
   * Node's process._kill (uv_kill): sends `signal` (0 only checks) to process `pid`, to
   * the process group `-pid` when negative, to its own group when 0: 0, or libuv's
   * (negative) error number.
   */
  export function kill(pid: number, signal: number): number;
  export function getuid(): number;
  export function geteuid(): number;
  export function getgid(): number;
  export function getegid(): number;
  /** Ends the process at once, as abort(3) does. */
  export function abort(): never;
}

// Node's TypedArray and TypedArrayConstructor (its typings/globals.d.ts): any of the kinds.
type TypedArray =
  | Uint8Array
  | Uint8ClampedArray
  | Uint16Array
  | Uint32Array
  | Int8Array
  | Int16Array
  | Int32Array
  | Float16Array
  | Float32Array
  | Float64Array
  | BigUint64Array
  | BigInt64Array;

type TypedArrayConstructor =
  | typeof Uint8Array
  | typeof Uint8ClampedArray
  | typeof Uint16Array
  | typeof Uint32Array
  | typeof Int8Array
  | typeof Int16Array
  | typeof Int32Array
  | typeof Float16Array
  | typeof Float32Array
  | typeof Float64Array
  | typeof BigUint64Array
  | typeof BigInt64Array;

// Node's code writes descriptors as `{ __proto__: null, ... }`, so no
// `Object.prototype.get` a program adds can make one an accessor.
interface PropertyDescriptor {
  __proto__?: null;
}

// Node's code writes a disposable it returns as `{ __proto__: null, [SymbolDispose]() {...} }`.
interface Disposable {
  __proto__?: null;
}

// What Node's typings leave out: the safe classes primordials.js makes, and V8's
// additions to `Error`.
declare namespace primordials {
  export const SafeMap: MapConstructor;
  export const SafeSet: SetConstructor;
  export const SafeWeakMap: WeakMapConstructor;
  export const SafeWeakSet: WeakSetConstructor;
  export const SafeArrayIterator: new <T>(array: T[]) => IterableIterator<T>;
  export const SafeStringIterator: new (string: string) => IterableIterator<string>;
  export const AsyncFunctionPrototype: object;
  export const AsyncGeneratorFunctionPrototype: object;
  export const GeneratorFunctionPrototype: object;
  // Vela has no `WeakRef` or `FinalizationRegistry` yet, so neither has these safe
  // classes: undefined until it does.
  export const SafeWeakRef: WeakRefConstructor | undefined;
  export const SafeFinalizationRegistry: FinalizationRegistryConstructor | undefined;
}

interface ErrorConstructor {
  stackTraceLimit: number;
  captureStackTrace(target: object, constructorOpt?: Function): void;
}

// Node's `internalBinding`, for the bindings the prelude gives (see its bindings.ts);
// Node's typings give their types.
interface VelaInternalBindings {
  types: import('./internalBinding/types').TypesBinding;
  util: import('./internalBinding/util').UtilBinding;
  buffer: {
    /**
     * Node's `internalBinding('buffer').compare`: the bytes two views cover, as `memcmp`
     * over the shorter length, then by length: -1, 0 or 1. A TypeError (code
     * ERR_INVALID_ARG_TYPE, 'argument must be a buffer') unless both are views.
     */
    compare(a: unknown, b: unknown): -1 | 0 | 1;
  };
  errors: {
    /** V8's SetPrepareStackTraceCallback. The trace is the frames' text for now. */
    setPrepareStackTraceCallback(callback: (global: object, error: Error, trace: string[]) => unknown): void;
    /**
     * Node's: reports `error` as an exception nothing caught, as if thrown from the top of
     * the stack (`fromPromise`: it comes from a rejected promise). Process's
     * 'uncaughtException' listeners see it; with none, the process prints it and exits.
     * Returns when a listener handled it.
     */
    triggerUncaughtException(error: unknown, fromPromise: boolean): void;
  };
  /** Vela's: the event loop's end. */
  vela_loop: {
    /**
     * What the loop runs once nothing keeps it alive: `beforeExit` (the loop goes on if it
     * queued work), then `exit`, which gives the process's exit code. Node's C++ emits
     * `process`'s 'beforeExit' and 'exit' there.
     */
    setExitHooks(beforeExit: () => void, exit: () => number, fatal: (error: unknown) => number): void;
  };
}
declare function internalBinding<T extends keyof VelaInternalBindings>(binding: T): VelaInternalBindings[T];
// Node's `global`: the global object, as bootstrap/node.js sets it.
declare var global: typeof globalThis;

// Node's internal `require`: a built-in module, run the first time it is asked for (its
// namespace object). Only for the built-in sources, and only with a literal name. A
// module the built-ins require lazily gets an entry in `VelaBuiltins`, which gives the
// namespace its type; others are `unknown`.
interface VelaBuiltins {
  'node:internal/validators': typeof import('node:internal/validators');
  'node:util': typeof import('node:util');
  'node:internal/util/colors': typeof import('node:internal/util/colors');
  'node:internal/util/comparisons': typeof import('node:internal/util/comparisons');
  'node:path': typeof import('node:path');
  'node:internal/util/inspect': typeof import('node:internal/util/inspect');
  'node:internal/console/global': typeof import('node:internal/console/global');
  'node:internal/process/warning': typeof import('node:internal/process/warning');
}
declare function require<Id extends keyof VelaBuiltins>(id: Id): VelaBuiltins[Id];
declare function require(id: string): unknown;

declare module 'vela:node/os' {
  /** Node's `internalBinding('constants').os.signals`: name to number. */
  export function signals(): Record<string, number>;
}

/** A listener of an event emitter. */
type VelaListener = (...args: any[]) => unknown;

/** The event emitter methods `process` and its streams have (Node's `EventEmitter`). */
interface VelaEmitter {
  on(event: string | symbol, listener: VelaListener): this;
  addListener(event: string | symbol, listener: VelaListener): this;
  prependListener(event: string | symbol, listener: VelaListener): this;
  once(event: string | symbol, listener: VelaListener): this;
  prependOnceListener(event: string | symbol, listener: VelaListener): this;
  off(event: string | symbol, listener: VelaListener): this;
  removeListener(event: string | symbol, listener: VelaListener): this;
  removeAllListeners(event?: string | symbol): this;
  emit(event: string | symbol, ...args: unknown[]): boolean;
  listenerCount(event: string | symbol, listener?: VelaListener): number;
  listeners(event: string | symbol): VelaListener[];
}

/** The part of a writable stream's `_writableState` the ported modules read. */
interface VelaWritableState {
  /** Whether the stream has emitted `'error'`. */
  readonly errorEmitted: boolean;
}

/** `process.stdout` and `process.stderr`: a writable stream over a file descriptor. */
interface VelaWriteStream extends VelaEmitter {
  /** Node's `stream.Writable` state, as far as the ported modules read it. */
  readonly _writableState: VelaWritableState;
  readonly fd: number;
  readonly isTTY: boolean;
  readonly writable: boolean;
  columns?: number;
  write(chunk: string | Uint8Array, callback?: (error?: Error | null) => void): boolean;
  write(chunk: string | Uint8Array, encoding?: string, callback?: (error?: Error | null) => void): boolean;
  getColorDepth?(env?: Record<string, string | undefined>): number;
  hasColors?(count?: number, env?: Record<string, string | undefined>): boolean;
}

/** `process.hrtime`. */
interface VelaHrtime {
  (time?: [number, number]): [number, number];
  bigint(): bigint;
}

/** Node's `process`: the prelude makes the object, Node's bootstrap fills it in. */
interface VelaProcess extends VelaEmitter {
  readonly platform: string;
  readonly arch: string;
  env: Record<string, string | undefined>;
  cwd(): string;
  nextTick(callback: (...args: any[]) => void, ...args: unknown[]): void;
  exitCode: number | string | null | undefined;
  exit(code?: number | string | null): never;
  readonly argv: string[];
  argv0: string;
  readonly execArgv: string[];
  readonly execPath: string;
  readonly pid: number;
  readonly ppid: number;
  readonly version: string;
  readonly versions: Record<string, string>;
  readonly release: { name: string; lts?: string; sourceUrl?: string; headersUrl?: string };
  readonly stdout: VelaWriteStream;
  readonly stderr: VelaWriteStream;
  emitWarning(warning: string | Error, type?: string | { type?: string; code?: string; detail?: string; ctor?: Function }, code?: string | Function, ctor?: Function): void;
  hrtime: VelaHrtime;
  uptime(): number;
  noDeprecation?: boolean;
  throwDeprecation?: boolean;
  traceDeprecation?: boolean;
  traceProcessWarnings?: boolean;
  /** Set while `process.exit` or the end of the run emits `'exit'`. */
  _exiting: boolean;
  umask(mask?: number | string): number;
  chdir(directory: string): void;
  kill(pid: number, signal?: string | number): true;
  _kill(pid: number, signal: number): number;
  getuid(): number;
  geteuid(): number;
  getgid(): number;
  getegid(): number;
  abort(): never;
  _rawDebug(...args: unknown[]): void;
  /** Ends the run with `code` without emitting anything (Node's, monkey-patchable). */
  reallyExit(code: number | string): never;
  /** Node's `process.release.name` etc. read from here too. */
  readonly title: string;
  readonly features: Record<string, boolean>;
  readonly config: object;
}

declare const process: VelaProcess;


declare module 'vela:node/builtins' {
  /**
   * Node's `BuiltinModule.exists(id)` (internal/bootstrap/realm): whether `id` (without
   * `node:`, as 'fs' or 'internal/util') names one of the built-in modules, internal
   * ones included.
   */
  export function exists(id: string): boolean;
}

declare module 'vela:node/icu' {
  /**
   * Node's `internalBinding('icu').getStringWidth` (src/node_i18n.cc): the columns `str`
   * takes in a terminal. Per code point: 0 for a zero-width one (combining marks,
   * format and control characters, zero-width space and joiners, and the like); 2 for
   * East Asian Wide or Fullwidth ones (Ambiguous ones too when `ambiguousAsFullWidth`),
   * and for an emoji presentation sequence unless `expandEmojiSequence` is false; 1 for
   * the rest. Defaults: `ambiguousAsFullWidth` false, `expandEmojiSequence` true.
   */
  export function getStringWidth(str: string, ambiguousAsFullWidth?: boolean, expandEmojiSequence?: boolean): number;
}


declare module 'vela:node/errors' {
  /** Line `line` (1-based) of the file at `path` (or a `file:` URL), without its end. */
  export function sourceLine(path: string, line: number): string | undefined;
}

declare module 'vela:node/uv' {
  /**
   * Node's `internalBinding('uv')` errors, as `[number, name, message]`: libuv's error
   * number (negative: minus the platform's errno, or libuv's own), its name ('ENOENT'),
   * and `uv_strerror`'s message ('no such file or directory').
   */
  export function errorList(): [err: number, name: string, message: string][];
  /** libuv's `uv_strerror`: for a number libuv does not know, 'Unknown system error <err>'. */
  export function getErrorMessage(err: number): string;
}




declare module 'vela:node/diagnostics_channel' {
  // Node's `internalBinding('diagnostics_channel')`: the channels the host publishes to.
  /**
   * The subscriber count of each native channel, by its index. The host may replace the
   * array when it adds channels, so read it anew each time.
   */
  export function subscribers(): Uint32Array;
  /**
   * Gives the host the function that makes (or finds) the JS channel for a native one,
   * with the channel's index; the host calls it for each native channel.
   */
  export function linkNativeChannel(callback: (name: string, index: number) => object | undefined): void;
  /** A native channel got its first subscriber or store. */
  export function notifyChannelActive(index: number): void;
  /** A native channel lost its last subscriber and store. */
  export function notifyChannelInactive(index: number): void;
}

declare module 'vela:node/trace_events' {
  // Node's `internalBinding('trace_events')`.
  /** Records a trace event (a no-op while tracing is off). */
  export function trace(phase: number, category: string, name: string, id: number, data?: number): void;
  /** Whether the tracing controller records `category`. */
  export function isTraceCategoryEnabled(category: string): boolean;
  /** The category's enabled flag as a one-byte view, or undefined when the host keeps none. */
  export function getCategoryEnabledBuffer(category: string): Uint8Array | undefined;
  /** The binding's `usePerfetto` value: whether tracing goes through Perfetto. */
  export function usePerfetto(): boolean;
}

// Node's modules the ported ones `require` lazily before they are ported themselves: the
// part of each they use, as Node's code has it. An ambient module hides a real one from the
// checker, so delete each of these when its lib/ file comes.

declare module 'node:internal/event_target' {
  import type EventEmitter from 'node:events';
  import type { AbortSignal } from 'node:internal/abort_controller';

  export const kEvents: unique symbol;
  export const kIsBeingDispatched: unique symbol;
  export const kResistStopPropagation: unique symbol;
  export const kTarget: unique symbol;
  export const kTrustEvent: unique symbol;

  /** A listener as `addEventListener` takes it: a function, or an object with `handleEvent`. */
  export type EventListener =
    ((this: EventTarget, event: Event) => unknown) | { handleEvent(event: Event): unknown };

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
  }

  /** One registered listener: a node of the list that starts at its type's root. */
  export interface Listener {
    readonly next: Listener | undefined;
    /** The callback; for a weak listener, a `WeakRef` to it. */
    readonly listener: (EventListener & { deref?: undefined }) | WeakRef<EventListener & object> | undefined;
  }

  /** The head of an event type's listeners. */
  export interface ListenerRoot {
    readonly size: number;
    readonly next: Listener | undefined;
  }

  export interface EventInit {
    __proto__?: null;
    bubbles?: boolean;
    cancelable?: boolean;
    composed?: boolean;
    /** Node's: the event is trusted (`isTrusted`). */
    [kTrustEvent]?: boolean;
  }

  export class Event {
    constructor(type: string, options?: EventInit | null);
    readonly type: string;
    readonly isTrusted: boolean;
    readonly target: EventTarget | null;
    readonly currentTarget: EventTarget | null;
    readonly defaultPrevented: boolean;
    readonly timeStamp: number;
    preventDefault(): void;
    stopPropagation(): void;
    stopImmediatePropagation(): void;
    [kTarget]: EventTarget | null;
    [kIsBeingDispatched]: boolean;
  }

  export class EventTarget {
    /**
     * `type` goes through Web IDL's DOMString conversion: any value is made a string, and
     * a symbol throws a TypeError.
     */
    addEventListener(type: string | symbol, listener: EventListener | null, options?: AddEventListenerOptions | boolean): void;
    removeEventListener(type: string | symbol, listener: EventListener | null, options?: EventListenerOptions | boolean): void;
    dispatchEvent(event: Event): boolean;
    /** Each event type's listeners. The types are strings: a symbol finds nothing. */
    [kEvents]: Map<string | symbol, ListenerRoot>;
    [EventEmitter.kMaxEventTargetListeners]: number;
    [EventEmitter.kMaxEventTargetListenersWarned]: boolean;
  }

  export function isEventTarget(value: unknown): value is EventTarget;
}

declare module 'node:internal/abort_controller' {
  import type { EventTarget } from 'node:internal/event_target';

  export class AbortSignal extends EventTarget {
    readonly aborted: boolean;
    readonly reason: unknown;
    throwIfAborted(): void;
    static abort(reason?: unknown): AbortSignal;
    static timeout(delay: number): AbortSignal;
    static any(signals: AbortSignal[]): AbortSignal;
  }

  export class AbortController {
    readonly signal: AbortSignal;
    abort(reason?: unknown): void;
  }
}

declare module 'node:internal/process/task_queues' {
  /** Node's `queueMicrotask`, which runs the callback in the async context it was queued in. */
  export function queueMicrotask(callback: () => void): void;
}

declare module 'node:async_hooks' {
  export interface AsyncResourceOptions {
    triggerAsyncId?: number;
    requireManualDestroy?: boolean;
  }

  export class AsyncResource {
    constructor(type: string, options?: number | AsyncResourceOptions);
    runInAsyncScope<This, Args extends unknown[], Result>(
      fn: (this: This, ...args: Args) => Result, thisArg?: This, ...args: Args): Result;
    emitDestroy(): this;
    asyncId(): number;
    triggerAsyncId(): number;
  }
}
