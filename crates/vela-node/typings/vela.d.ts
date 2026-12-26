// What the ported modules see that Node's typings do not give: Vela's host modules
// (Node's `internalBinding`), and `process` as the prelude makes it.

declare module 'vela:node/process' {
  /** Replaces the program; only a failure returns: the errno, and the system's words for it. `env` is names and values in turn. */
  export function execve(path: string, args: string[], env: string[]): [number, string];
  /** `setuid` (0), `seteuid` (1), `setgid` (2) or `setegid` (3): the errno, 0 when it worked, and its text. */
  export function setCredential(kind: number, id: number): [number, string];
  export function setgroups(groups: number[]): [number, string];
  export function initgroups(user: string, group: number): [number, string];
  /** The id of a user or group by name, -1 for none. */
  export function userId(name: string): number;
  export function groupId(name: string): number;
  export function userName(id: number): string | undefined;
  export function platform(): string;
  /** `UV_THREADPOOL_SIZE` was given this, or removed: the threads for files, names and ciphers. */
  export function setThreads(size: string | undefined): void;
  /** `process.env` of the main thread set or, with `undefined`, removed a variable: `getenv` sees it. */
  export function setVariable(name: string, value: string | undefined): void;
  export function arch(): string;
  /** `undefined` when the call failed: `ctx` then says why. */
  export function cwd(ctx: { errno?: number; code?: string; message?: string; syscall?: string }): string | undefined;
  /** The environment as `[name, value, name, value, ...]`. */
  export function environment(): string[];
  /** Node's `process.reallyExit`: ends the run with `code`; nothing catches it. */
  export function reallyExit(code: number): never;
  /**
   * A pending host call on an `unref`'d handle (`-1` as it starts, `+1` as it
   * settles) does not keep the event loop alive.
   */
  export function adjustKeepAlive(delta: number): void;
  /** Writes `text` (as UTF-8) to file descriptor 1 or 2, whole, before returning. */
  export function writeString(fd: number, text: string): void;
  /** Writes `bytes` to file descriptor 1 or 2, whole, before returning. */
  export function writeBytes(fd: number, bytes: Uint8Array): void;
  /** Whether file descriptor `fd` is a terminal. */
  export function isatty(fd: number): boolean;
  /** What file descriptor `fd` is: TCP, TTY, UDP, FILE, PIPE or unknown, from 0. */
  export function handleType(fd: number): number;
  export function setRawMode(fd: number, raw: boolean): void;
  /** A descriptor of its own for the terminal `fd`, or `fd` where there is none to have. */
  export function openTerminal(fd: number): number;
  /** Settles once `fd`, a non-blocking one, can be read, or `cancelReadable(fd)` gave up on it; rejects where the system cannot wait for it. */
  export function waitReadable(fd: number): Promise<void>;
  export function cancelReadable(fd: number): void;
  /** `process.argv` as the embedder set it: `[execPath, entry, ...args]`. */
  export function argv(): string[];
  /** `process.execArgv`: Vela's own options, those before the entry file. */
  export function execArgv(): string[];
  /** What the files of `--env-file` set: names and values in turn. */
  export function envFiles(): string[];
  /** Node's `Dotenv::ParseContent`: what a `.env` file's text sets, names and values in turn. */
  export function parseEnv(content: string): string[];
  export function nodeOptions(): string[];
  /** The files loaded since the last call, when `WATCH_REPORT_DEPENDENCIES` asks for them. */
  export function takeDependencies(): string[];
  export function sleep(ms: number): void;
  /** V8's `--allow-natives-syntax`: whether code read from now on may have `%Name()` calls. */
  export function allowNativesSyntax(allowed?: boolean): boolean;
  export function requestGC(): void;
  /** Has calls clear every variable, so that a collection frees what a program can see it free. */
  export function exposeGC(): void;
  /** What the event loop did: iterations, events, and events that waited for it. */
  export function loopMetrics(): [number, number, number];
  /**
   * Milliseconds from the process's start to the event loop's first iteration and to its
   * end (-1: not yet), and how long it slept.
   */
  export function loopTimes(): [number, number, number];
  /** `uv_getrusage`, in the order of `process.resourceUsage()`. */
  export function resourceUsage(): number[];
  /** The heap's bytes: total, used, external, `ArrayBuffer`s, ever allocated, limit. */
  export function heapStatistics(): [number, number, number, number, number, number];
  /** Walks the heap when it returns, with the numbers in it or without; `heapSnapshot` gives what was found, once. */
  export function requestHeapSnapshot(numbers: boolean): void;
  export function heapSnapshot(): Uint8Array;
  /** `uv_resident_set_memory`, in bytes. */
  export function residentMemory(): number;
  /** `uv_get_available_memory`, in bytes. */
  export function availableMemory(): number;
  /** User and system CPU time of process `pid` in microseconds; undefined once it is gone. */
  export function processCpuUsage(pid: number): [number, number] | undefined;
  /** In a worker: it ends once its parent, process `pid`, has, and removes `files`, which the parent then cannot. */
  export function endWith(pid: number, files: string[]): void;
  /** In a worker: shares its event loop's times through the file its parent made. */
  export function shareLoop(path: string): void;
  /** Makes the file a worker shares them through: a number to read them by, or 0. */
  export function watchLoop(path: string): number;
  /** Milliseconds since the worker's loop started (-1: not yet), and those it slept. */
  export function watchedLoop(id: number): [number, number];
  export function unwatchLoop(id: number): void;
  /** Removes the file `watchLoop` made, if it is there. */
  export function removeLoopFile(path: string): void;
  /** `uv_getrusage_thread`: user and system CPU time in microseconds. */
  export function threadCpuUsage(): [number, number];
  /** The source `-e` or `-p` gave. */
  export function evalSource(): string | undefined;
  export function execPath(): string;
  export function pid(): number;
  export function ppid(): number;
  /** Seconds and nanoseconds since an arbitrary point (monotonic). */
  export function hrtime(): [number, number];
  /** Seconds since the process started. */
  export function uptime(): number;
  export function getAsyncContext(): unknown;
  export function setAsyncContext(value: unknown): unknown;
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
  export function getgroups(): number[];
  /** What the program was started as. */
  export function argv0(): string;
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
  export const StringPrototypeAt: (self: string, index: number) => string | undefined;
  export const SafeSet: SetConstructor;
  export const SafeWeakMap: WeakMapConstructor;
  export const SafeWeakSet: WeakSetConstructor;
  export const SafeArrayIterator: new <T>(array: T[]) => IterableIterator<T>;
  export const SafeStringIterator: new (string: string) => IterableIterator<string>;
  export const AsyncFunctionPrototype: object;
  export const AsyncGeneratorFunctionPrototype: object;
  export const GeneratorFunctionPrototype: object;
  export const SafeWeakRef: WeakRefConstructor;
  export const SafeFinalizationRegistry: FinalizationRegistryConstructor;
}

interface ErrorConstructor {
  stackTraceLimit: number;
  captureStackTrace(target: object, constructorOpt?: Function): void;
}

// Node's `internalBinding`, for the bindings the prelude gives (see its bindings.ts);
// Node's typings give their types.
interface VelaInternalBindings {
  builtins: {
    /** `process.moduleLoadList`. */
    readonly moduleLoadList: string[];
    /** Adds a built-in module to it: the last thing each does (build.rs). */
    loaded(id: string): void;
  };
  types: import('./internalBinding/types').TypesBinding;
  util: import('./internalBinding/util').UtilBinding;
  timers: {
    /** Node's `internalBinding('timers').getLibuvNow`: the loop clock in milliseconds. */
    getLibuvNow(): number;
  };
  symbols: {
    readonly vm_context_no_contextify: symbol;
    readonly vm_dynamic_import_default_internal: symbol;
    readonly vm_dynamic_import_main_context_default: symbol;
    readonly vm_dynamic_import_missing_flag: symbol;
    readonly vm_dynamic_import_no_callback: symbol;
  };
  contextify: import('./internalBinding/contextify').ContextifyBinding;
  errors: {
    /** V8's SetPrepareStackTraceCallback. The trace is the frames' record ids. */
    setPrepareStackTraceCallback(callback: (global: object, error: Error, trace: number[]) => unknown): void;
    /** The `\n    at ...` lines of those frames. */
    formatFrames(ids: number[]): string;
    /** One frame's text and parts (see `CallSite` in internal/errors). */
    frameParts(id: number): unknown[] | undefined;
    /** Bootstrap installs how `triggerUncaughtException` reports. True when a listener handled it. */
    setTriggerUncaughtException(report: (error: unknown, fromPromise: boolean) => boolean): void;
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
    setExitHooks(beforeExit: () => void, exit: (unsettled: boolean) => number, fatal: (error: unknown, entry: string | undefined) => number): void;
    /** What tells why a module written as CommonJS failed: `awaits` when it awaits at its top level. */
    setExplainFailure(explain: (error: unknown, url: string, awaits: boolean) => void): void;
    /**
     * What the report of an uncaught throw shows values with: `field` one of the error's
     * properties, `whole` all that Node prints for it, when its own report is asked for.
     */
    setReportHooks(field: (value: unknown) => string, whole: (thrown: unknown) => string | undefined): void;
    /**
     * How a rejection nothing handled is reported: true when a listener took it, else
     * it ends the program as an uncaught exception (Node's `--unhandled-rejections=throw`).
     */
    setRejectionHook(emit: (reason: unknown, promise: unknown) => boolean, handled?: () => void): void;
    /** Whether a reaction or `markPromiseAsHandled` has taken `promise`. */
    promiseHandled(promise: unknown): boolean;
    /** How a timer reports a delay outside 1 to 2^31 - 1 (Node's Timeout*Warning). */
    setTimerWarning(emit: (message: string, type: string) => void): void;
    /** Optional async_hooks context capture/restore for timers and immediates. */
    setAsyncContextHooks(
      capture: (() => unknown) | undefined,
      run: ((ctx: unknown, asyncId: number, triggerAsyncId: number, fn: () => void) => void) | undefined,
    ): void;
    /** Promise init/resolve/before/after for `async_hooks`. */
    setPromiseHooks(
      init: ((promise: object, parent?: object) => void) | undefined,
      resolve: ((promise: object) => void) | undefined,
      before: ((promise: object) => void) | undefined,
      after: ((promise: object) => void) | undefined,
    ): void;
    /** How many timeouts and immediates keep the loop running. */
    activeTimers(): [number, number];
    runMicrotasks(): void;
    /** The `nextTick` queue and the microtasks, as after a callback the event loop made. */
    runJobs(): void;
    /** How many async functions are running, and ends the hooks of those past `depth`. */
    asyncDepth(): number;
    leaveAsync(depth: number): void;
    /** Timeout/Immediate init for `async_hooks`. Returns the async id. */
    setResourceInitHook(init: ((resource: object, type: string) => number) | undefined): void;
    /** `TickObject` destroy after `process.nextTick`, for `async_hooks`. */
    /** Node's `Environment::SetImmediate`: keeps the loop alive unless `unref`. */
    setNativeImmediate(callback: () => void, unref?: boolean): void;
    /** What the loop runs, before the check phase, once there are garbage collections to take. */
    setCollectionHook(run: () => void): void;
    /** Calls back from the poll phase, where the promise of a host call settled: the callback of a request. */
    setCompleted(callback: () => void): void;
    /** What serves the sockets that are ready, and the handles that were closed: one callback a call. */
    setStreamHooks(ready: () => boolean, closed: () => boolean): void;
    /** What to do once listeners took an uncaught exception, which `uncaughtHandled` does. */
    setUncaughtHandledHook(handled: () => void): void;
    uncaughtHandled(): void;
    setResourceDestroyHook(destroy: ((asyncId: number) => void) | undefined): void;
    /** Registers `Buffer.prototype.equals`, `Buffer.prototype.copy` and `Buffer.concat` as VM directs. */
    setBufferDirects(
      equals: unknown,
      copy: unknown,
      concat: unknown,
      bufferCtor: unknown,
      fastBufferCtor: unknown,
      fastBufferProto: unknown,
      poolState: unknown,
    ): void;
  };
}
declare function internalBinding<T extends keyof VelaInternalBindings>(binding: T): VelaInternalBindings[T];
declare function internalBinding(binding: string): object;
// Node's `global`: the global object, as bootstrap/node.js sets it.
declare const __vela_node_version: number;
declare const evalIntrinsic: { value: unknown };
declare var global: typeof globalThis;

// Globals installed by internal/bootstrap/node. Use the port's own types
// so checking the built-ins does not depend on DOM or external Node typings.
type Buffer = import('node:buffer').Buffer;
declare var Buffer: typeof import('node:buffer').Buffer;
type BufferSource = ArrayBuffer | ArrayBufferView;
type URL = import('node:internal/url').URL;
declare var URL: typeof import('node:internal/url').URL;
type URLSearchParams = import('node:internal/url').URLSearchParams;
declare var URLSearchParams: typeof import('node:internal/url').URLSearchParams;
declare var TextEncoder: typeof import('node:internal/encoding').TextEncoder;
declare var TextDecoder: typeof import('node:internal/encoding').TextDecoder;
declare var DOMException: typeof import('node:internal/per_context/domexception').DOMException;
declare var performance: typeof import('node:perf_hooks').performance;
declare var console: typeof import('node:internal/console/global').default;

// Node's internal `require`: a built-in module, run the first time it is asked for (its
// namespace object). Only for the built-in sources, and only with a literal name. A
// module the built-ins require lazily gets an entry in `VelaBuiltins`, which gives the
// namespace its type; others are `unknown`.
interface VelaBuiltins {
  'node:buffer': typeof import('node:buffer');
  'node:os': typeof import('node:os');
  'node:internal/per_context/domexception': typeof import('node:internal/per_context/domexception');
  'node:module': typeof import('node:module');
  'node:internal/errors': typeof import('node:internal/errors');
  'node:internal/validators': typeof import('node:internal/validators');
  'node:util': typeof import('node:util');
  'node:internal/util/colors': typeof import('node:internal/util/colors');
  'node:internal/util/comparisons': typeof import('node:internal/util/comparisons');
  'node:path': typeof import('node:path');
  'node:internal/node_api': typeof import('node:internal/node_api');
  'node:internal/util/inspect': typeof import('node:internal/util/inspect');
  'node:internal/console/global': typeof import('node:internal/console/global');
  'node:internal/process/warning': typeof import('node:internal/process/warning');
  'node:querystring': typeof import('node:querystring');
  'node:internal/querystring': typeof import('node:internal/querystring');
  'node:url': typeof import('node:url');
  'node:timers/promises': typeof import('node:timers/promises');
  'node:crypto': typeof import('node:crypto');
  'node:internal/url': typeof import('node:internal/url');
  'node:fs': typeof import('node:fs');
  'node:internal/fs/utils': typeof import('node:internal/fs/utils');
  'node:internal/fs/read/context': typeof import('node:internal/fs/read/context');
  'node:internal/fs/rimraf': typeof import('node:internal/fs/rimraf');
  'node:internal/event_target': typeof import('node:internal/event_target');
  'node:internal/abort_controller': typeof import('node:internal/abort_controller');
}
declare function require<Id extends keyof VelaBuiltins>(id: Id): VelaBuiltins[Id];
declare function require(id: string): unknown;

/** What a binding puts in its `ctx` when the call failed (Node's `CollectUVExceptionInfo`). */
interface VelaUVContext {
  errno?: number;
  code?: string;
  message?: string;
  syscall?: string;
}

declare module 'vela:node/performance' {
  /** Microseconds from 1970 to this process's start. */
  export function startedAt(): number;
  /**
   * Nanoseconds from this process's start to when it read its command line (0), had a VM (1),
   * began a program (2), had Node's library ready (3), and to its loop's start (4) and exit
   * (5); -1 for what has not come.
   */
  export function milestone(which: number): number;
  export function markBootstrapComplete(): void;
  export function trackCollections(on: boolean): void;
  /** Of each garbage collection: when it began (as `milestone`), its nanoseconds, 1 if it was asked for,
   * and the heap's total, used and external bytes before and after it. `vela:node/collections` reads them. */
  export function takeCollections(): Float64Array;
}

/** What the event loop records in histograms of `vela:node/histogram`. */
declare module 'vela:node/loop_delay' {
  /** Every `resolution` milliseconds, or each iteration when undefined: a number for `stop`. */
  export function start(histogram: object, resolution: number | undefined): number;
  export function stop(monitor: number): void;
}

/** The histograms, each attached to an object: `histogram` is one that has it, `bare` one to give it to. */
declare module 'vela:node/histogram' {
  type Integer = number | bigint;
  type Columns<Keys> = [Keys, BigInt64Array];
  /** False when no histogram can have the options, undefined when a BigInt does not fit. */
  export function create(bare: object, lowest: Integer, highest: Integer, figures: number, halfLife: number, threshold: number): boolean | undefined;
  export function share(bare: object, histogram: object): void;
  export function measure(histogram: object, which: number): number;
  export function measureBigInt(histogram: object, which: number): bigint;
  /** Whether `value` is in range. */
  export function record(histogram: object, value: Integer): boolean;
  /** 0, or which argument is out of range: 1 or 2. */
  export function recordCorrected(histogram: object, value: Integer, expectedInterval: Integer): number;
  export function recordDelta(histogram: object): void;
  export function reset(histogram: object): void;
  export function add(histogram: object, other: object): number;
  export function subtract(histogram: object, other: object): number;
  export function cdf(histogram: object, value: number): number;
  export function countAt(histogram: object, value: number): number;
  export function percentile(histogram: object, percentile: number): number;
  export function percentileBigInt(histogram: object, percentile: number): bigint;
  export function percentiles(histogram: object): Columns<Float64Array>;
  export function percentilesAt(histogram: object, sorted: Float64Array): BigInt64Array;
  export function linearBuckets(histogram: object, step: number): Columns<BigInt64Array>;
  export function logBuckets(histogram: object, first: number, base: number): Columns<BigInt64Array>;
  export function meanCI(histogram: object, confidence: number): number[];
  export function percentileCI(histogram: object, percentile: number, confidence: number): number[];
  export function ksTest(histogram: object, other: object): number;
  export function welchTest(histogram: object, other: object, confidence: number): number[];
  export function mannWhitneyTest(histogram: object, other: object): number[];
  export function cohensD(histogram: object, other: object): number;
  export function cliffsD(histogram: object, other: object): number;
  export function exportBytes(histogram: object): Uint8Array;
  export function importBytes(bare: object, data: Uint8Array): boolean;
  export function snapshot(bare: object, histogram: object): void;
  /** 0, or 1: other options, 2: values were removed since, 3: `other` is no earlier copy. */
  export function diff(bare: object, histogram: object, other: object): 0 | 1 | 2 | 3;
  /** Gives `bare` the buckets for `qrde`: how many values and buckets there are. */
  export function buckets(bare: object, histogram: object, keep: boolean): [bigint, number];
  export function qrde(buckets: object, probabilities: Float64Array, mode: number): Promise<[quantiles: Float64Array, densities: Float64Array, corrections: number]>;
  export function createWindow(
    bare: object, lowest: Integer, highest: Integer, figures: number, chunks: number, timeBased: boolean, rotateAt: bigint,
  ): boolean | undefined;
  export function recordInWindow(window: object, value: Integer): boolean;
  export function windowSnapshot(bare: object, window: object): void;
  export function resetWindow(window: object): void;
}

declare module 'vela:node/path' {
  /** Node's function of this name in lib/path.js; `windows` for both separators and `\\` between segments. */
  export function normalizeString(path: string, allowAboveRoot: boolean, windows: boolean): string;
  /** `path.posix.relative` of two absolute paths, normal or not. */
  export function relative(from: string, to: string): string;
  /** `path.posix.dirname` of a path that is not empty. */
  export function dirname(path: string): string;
  /** `path.posix.basename`, and that with a suffix, which is not empty. */
  export function basename(path: string): string;
  export function basenameWithout(path: string, suffix: string): string;
  /** `path.posix.extname`. */
  export function extname(path: string): string;
}

declare module 'vela:node/os' {
  /** Node's `internalBinding('constants').os.signals`: name to number. */
  export function signals(): Record<string, number>;
  /** Node's `internalBinding('constants').os.errno`. */
  export function errno(): Record<string, number>;
  /** Node's `internalBinding('constants').os.dlopen`. */
  export function dlopen(): Record<string, number>;
  /** Each logical CPU (`uv_cpu_info`): model, speed (MHz), user, nice, sys, idle, irq (ms). */
  export function getCPUs(): [model: string, speed: number, user: number, nice: number, sys: number, idle: number, irq: number][];
  export function getFreeMem(): number;
  export function getTotalMem(): number;
  /** The 1, 5 and 15 minute load averages. */
  export function getLoadAvg(): number[];
  export function getAvailableParallelism(): number;
  export function isBigEndian(): boolean;
  /** `uv_os_uname`: type, version, release, machine. */
  export function getOSInformation(): [type: string, version: string, release: string, machine: string];
  export function getUptime(ctx: VelaUVContext): number | undefined;
  export function getHostname(ctx: VelaUVContext): string | undefined;
  /** The user database's home directory, for `uv_os_homedir` when `HOME` is unset. */
  export function getPasswdHome(ctx: VelaUVContext): string | undefined;
  /** `uv_interface_addresses`: name, address, netmask, family, MAC, internal, scope id (-1: none). */
  export function getInterfaceAddresses(ctx: VelaUVContext):
    [name: string, address: string, netmask: string, family: string, mac: string, internal: boolean, scopeid: number][] | undefined;
  export function getPriority(pid: number, ctx: VelaUVContext): number | undefined;
  /** 0, or -1 with `ctx` filled in. */
  export function setPriority(pid: number, priority: number, ctx: VelaUVContext): number;
  /** `uv_os_get_passwd` of the effective user: uid, gid, username, homedir, shell. */
  export function getUserInfo(ctx: VelaUVContext): [uid: number, gid: number, username: string, homedir: string, shell: string | null] | undefined;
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
  rawListeners(event: string | symbol): VelaListener[];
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
  send?: (
    message: unknown, handle?: unknown, options?: unknown, callback?: (error: Error | null) => void,
  ) => boolean;
  channel?: object | null;
  disconnect?: () => void;
  readonly platform: string;
  readonly arch: string;
  env: Record<string, string | undefined>;
  cwd(): string;
  nextTick(callback: (...args: any[]) => void, ...args: unknown[]): void;
  exitCode: number | string | null | undefined;
  exit(code?: number | string | null): never;
  readonly argv: string[];
  argv0: string;
  connected?: boolean;
  dlopen(module: { exports: unknown }, filename: string): void;
  getBuiltinModule(id: string): unknown;
  loadEnvFile(path?: string | URL | Uint8Array): void;
  execve(execPath: string, args?: readonly string[], env?: Record<string, string>): never;
  finalization: unknown;
  allowedNodeEnvironmentFlags: Set<string>;
  /** `import('node:internal/process/report').report`, loaded at the first read. */
  report: unknown;
  readonly sourceMapsEnabled: boolean;
  setSourceMapsEnabled(enabled: boolean): void;
  readonly execArgv: string[];
  readonly _eval?: string;
  readonly execPath: string;
  readonly pid: number;
  readonly ppid: number;
  readonly version: string;
  readonly versions: Record<string, string>;
  readonly release: { name: string; lts?: string; sourceUrl?: string; headersUrl?: string };
  readonly stdin: import('node:tty').ReadStream | import('node:internal/process/stdin').DescriptorReadStream;
  readonly stdout: VelaWriteStream;
  readonly stderr: VelaWriteStream;
  emitWarning(warning: string | Error, type?: string | { type?: string; code?: string; detail?: string; ctor?: Function }, code?: string | Function, ctor?: Function): void;
  hrtime: VelaHrtime;
  uptime(): number;
  memoryUsage: {
    (): { rss: number; heapTotal: number; heapUsed: number; external: number; arrayBuffers: number };
    rss(): number;
  };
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
  getgroups(): number[];
  openStdin(): VelaProcess['stdin'];
  abort(): never;
  _rawDebug(...args: unknown[]): void;
  /** Ends the run with `code` without emitting anything (Node's, monkey-patchable). */
  reallyExit(code: number | string): never;
  /** Node's `process.release.name` etc. read from here too. */
  readonly title: string;
  readonly features: Record<string, boolean>;
  readonly config: object;
  domain?: { listenerCount(event: string): number; emit(event: string, error: unknown): boolean } | null;
  hasUncaughtExceptionCaptureCallback(): boolean;
  addUncaughtExceptionCaptureCallback(fn: (err: unknown) => boolean | void): void;
  setUncaughtExceptionCaptureCallback(fn: ((err: unknown) => void) | null): void;
}

declare const process: VelaProcess;


declare module 'vela:node/fs' {
  // Node's `internalBinding('fs')` calls, as host functions (crates/vela-node/src/fs.rs).
  // Each `name` runs at once: its value, or `undefined` with `ctx` filled in when the
  // system call failed. Each `nameAsync` runs on the worker pool: `[0, value]`, or
  // `[errno]` (libuv's negative number). Paths are strings; descriptors numbers.
  /** What an async call settles with: `[0, value]`, or `[errno]`. */
  type Outcome<T> = [errno: number, value?: T];
  /** Node's `fs.constants` for this platform, in Node's order. */
  export function constants(): Record<string, number>;
  export function open(path: string, flags: number, mode: number, ctx: VelaUVContext): number | undefined;
  export function openAsync(path: string, flags: number, mode: number): Promise<Outcome<number>>;
  export function close(fd: number, ctx: VelaUVContext): void;
  export function closeAsync(fd: number): Promise<Outcome<void>>;
  /** Reads into `buffer[offset, offset + length)`, at `position` (-1: the file's offset). */
  export function read(fd: number, buffer: Uint8Array, offset: number, length: number, position: number,
                       ctx: VelaUVContext): number | undefined;
  /** The bytes read: up to `length`, at `position` (-1: the file's offset). */
  export function readAsync(fd: number, length: number, position: number): Promise<Outcome<Uint8Array>>;
  export function write(fd: number, buffer: Uint8Array, offset: number, length: number, position: number,
                        ctx: VelaUVContext): number | undefined;
  export function writeAsync(fd: number, bytes: Uint8Array, position: number): Promise<Outcome<number>>;
  /** Node's `statValues` layout: dev, mode, nlink, uid, gid, rdev, blksize, ino, size, blocks, then seconds and nanoseconds of atime, mtime, ctime, birthtime. */
  export function fstat(fd: number, ctx: VelaUVContext): Float64Array | undefined;
  export function fstatAsync(fd: number): Promise<Outcome<Float64Array>>;
  export function stat(path: string, ctx: VelaUVContext): Float64Array | undefined;
  export function statAsync(path: string): Promise<Outcome<Float64Array>>;
  export function lstat(path: string, ctx: VelaUVContext): Float64Array | undefined;
  /** What a stat gave, as BigInts. */
  export function bigStat(values: Float64Array): BigInt64Array;
  export function lstatAsync(path: string): Promise<Outcome<Float64Array>>;
  /** type, bsize, blocks, bfree, bavail, files, ffree. */
  export function statfs(path: string, ctx: VelaUVContext): Float64Array | undefined;
  export function statfsAsync(path: string): Promise<Outcome<Float64Array>>;
  export function access(path: string, mode: number, ctx: VelaUVContext): void;
  export function accessAsync(path: string, mode: number): Promise<Outcome<void>>;
  export function rename(from: string, to: string, ctx: VelaUVContext): void;
  export function renameAsync(from: string, to: string): Promise<Outcome<void>>;
  export function ftruncate(fd: number, length: number, ctx: VelaUVContext): void;
  export function ftruncateAsync(fd: number, length: number): Promise<Outcome<void>>;
  export function rmdir(path: string, ctx: VelaUVContext): void;
  export function rmdirAsync(path: string): Promise<Outcome<void>>;
  export function unlink(path: string, ctx: VelaUVContext): void;
  export function unlinkAsync(path: string): Promise<Outcome<void>>;
  export function fsync(fd: number, ctx: VelaUVContext): void;
  export function fsyncAsync(fd: number): Promise<Outcome<void>>;
  export function fdatasync(fd: number, ctx: VelaUVContext): void;
  export function fdatasyncAsync(fd: number): Promise<Outcome<void>>;
  /** With `recursive`, the first directory made (none when none was missing). */
  export function mkdir(path: string, mode: number, recursive: boolean, ctx: VelaUVContext): string | undefined;
  export function mkdirAsync(path: string, mode: number, recursive: boolean): Promise<Outcome<string | undefined>>;
  /** The entries' names and their `UV_DIRENT_*` types. */
  export function readdir(path: string, ctx: VelaUVContext): [names: string[], types: number[]] | undefined;
  export function readdirAsync(path: string): Promise<Outcome<[names: string[], types: number[]]>>;
  export function dirOpen(path: string, ctx: VelaUVContext): number | undefined;
  export function dirOpenAsync(path: string): Promise<Outcome<number>>;
  export function dirRead(id: number, count: number, ctx: VelaUVContext): [names: string[], types: number[]] | undefined;
  export function dirReadAsync(id: number, count: number): Promise<Outcome<[names: string[], types: number[]]>>;
  export function dirClose(id: number, ctx: VelaUVContext): void;
  export function dirCloseAsync(id: number): Promise<Outcome<void>>;
  export function readlink(path: string, ctx: VelaUVContext): string | undefined;
  export function readlinkAsync(path: string): Promise<Outcome<string>>;
  export function symlink(target: string, path: string, ctx: VelaUVContext): void;
  export function symlinkAsync(target: string, path: string): Promise<Outcome<void>>;
  export function link(existing: string, path: string, ctx: VelaUVContext): void;
  export function linkAsync(existing: string, path: string): Promise<Outcome<void>>;
  export function chmod(path: string, mode: number, ctx: VelaUVContext): void;
  export function chmodAsync(path: string, mode: number): Promise<Outcome<void>>;
  export function fchmod(fd: number, mode: number, ctx: VelaUVContext): void;
  export function fchmodAsync(fd: number, mode: number): Promise<Outcome<void>>;
  export function chown(path: string, uid: number, gid: number, ctx: VelaUVContext): void;
  export function chownAsync(path: string, uid: number, gid: number): Promise<Outcome<void>>;
  export function fchown(fd: number, uid: number, gid: number, ctx: VelaUVContext): void;
  export function fchownAsync(fd: number, uid: number, gid: number): Promise<Outcome<void>>;
  export function lchown(path: string, uid: number, gid: number, ctx: VelaUVContext): void;
  export function lchownAsync(path: string, uid: number, gid: number): Promise<Outcome<void>>;
  /** Times in seconds. */
  export function utimes(path: string, atime: number, mtime: number, ctx: VelaUVContext): void;
  export function utimesAsync(path: string, atime: number, mtime: number): Promise<Outcome<void>>;
  export function futimes(fd: number, atime: number, mtime: number, ctx: VelaUVContext): void;
  export function futimesAsync(fd: number, atime: number, mtime: number): Promise<Outcome<void>>;
  export function lutimes(path: string, atime: number, mtime: number, ctx: VelaUVContext): void;
  export function lutimesAsync(path: string, atime: number, mtime: number): Promise<Outcome<void>>;
  export function realpath(path: string, ctx: VelaUVContext): string | undefined;
  export function realpathAsync(path: string): Promise<Outcome<string>>;
  export function mkdtemp(prefix: string, ctx: VelaUVContext): string | undefined;
  export function mkdtempAsync(prefix: string): Promise<Outcome<string>>;
  export function copyFile(src: string, dest: string, mode: number, ctx: VelaUVContext): void;
  export function copyFileAsync(src: string, dest: string, mode: number): Promise<Outcome<void>>;
  /** A whole file's bytes: opened with `flags`, read, closed. */
  export function readFile(path: string, flags: number, ctx: VelaUVContext): Uint8Array | undefined;
  export function readFileAsync(path: string, flags: number): Promise<Outcome<Uint8Array>>;
  /** The rest of an open file's bytes. */
  /** Node's ReadFileJob: `[0, bytes]`; for a file of more than `limit` bytes its open fd and size; or the errno and the step that failed. */
  export function readFileJobAsync(path: string, flags: number, limit: number):
    Promise<[errno: number, bytes: Uint8Array<ArrayBuffer> | undefined, fdOrStep: number, size: number]>;
  export function readFileFd(fd: number, ctx: VelaUVContext): Uint8Array | undefined;
  export function readFileFdAsync(fd: number): Promise<Outcome<Uint8Array>>;
  export function readFileUtf8(path: string, flags: number, ctx: VelaUVContext): string | undefined;
  export function readFileUtf8Fd(fd: number, ctx: VelaUVContext): string | undefined;
  export function readFileUtf8FdAsync(fd: number): Promise<Outcome<string>>;
  export function writeFileUtf8(path: string, data: string, flags: number, mode: number, ctx: VelaUVContext): void;
  export function writeFile(path: string, data: Uint8Array, flags: number, mode: number, ctx: VelaUVContext): void;
  export function writeFileAsync(path: string, data: Uint8Array, flags: number, mode: number): Promise<Outcome<void>>;
  export function writeFileUtf8Fd(fd: number, data: string, ctx: VelaUVContext): void;
  export function writeFileUtf8FdAsync(fd: number, data: string): Promise<Outcome<void>>;
  /** Whether `access(path, F_OK)` succeeds. */
  export function existsSync(path: string): boolean;
  /** Node's `InternalModuleStat`: 0 for a file, 1 for a directory, else a negative errno. */
  export function internalModuleStat(path: string): number;
  /** Node's `RmSync`: 0; -1 for a directory without `recursive`; else the errno it ended with. */
  export function rmSync(path: string, maxRetries: number, recursive: boolean, retryDelay: number): number;
  /** What kept a copy from being made: its kind (`CpFailure`, 0 for none), errno and the system's words for that, the syscall, and the message or path. */
  export type CpOutcome = [kind: number, errno: number, words: string, syscall: string, text: string];
  export function cpCheckPaths(src: string, dest: string, dereference: boolean, recursive: boolean): CpOutcome;
  export function cpOverrideFile(src: string, dest: string, mode: number, preserveTimestamps: boolean): CpOutcome;
  /** `options` is a bit each for `force`, `dereference`, `errorOnExist`, `verbatimSymlinks` and `preserveTimestamps`. */
  export function cpCopyDir(src: string, dest: string, options: number): CpOutcome;
  export function cpCopyDirAsync(src: string, dest: string, options: number, mode: number): Promise<CpOutcome>;
}

declare module 'vela:node/encoding' {
  // The decoders under `TextDecoder` but UTF-8's (Node's `internalBinding('icu')` and its
  // single-byte decoder). `undefined` is an error of the data.
  /** The bytes in the single-byte encoding `table` (`SingleByte` in internal/encoding). */
  export function decodeSingleByte(table: number, view: Uint8Array, fatal: boolean): string | undefined;
  /** A whole input in another encoding (`Legacy` in internal/encoding). */
  export function decodeAll(encoding: number, view: Uint8Array, fatal: boolean, ignoreBom: boolean): string | undefined;
  /** A decoder for a stream in `encoding`, never 0; a `decodeChunk` with `flush` lets it go. */
  export function openDecoder(encoding: number, fatal: boolean, ignoreBom: boolean): number;
  /** The next chunk of the stream `handle` decodes. */
  export function decodeChunk(handle: number, view: Uint8Array, flush: boolean): string | undefined;
}

declare module 'vela:node/buffer' {
  // Node's `internalBinding('buffer')` (src/node_buffer.cc, src/string_bytes.cc): the
  // byte work, in place on a Uint8Array. `encoding` is Node's number for it
  // (`encodingsMap`). Indices are the caller's to check; out of range ones are clamped.
  /** V8's `Utf8Length`: the UTF-8 bytes of `string`, a lone surrogate as U+FFFD. */
  export function byteLengthUtf8(string: string): number;
  /** The UTF-8 bytes of `string`, a lone surrogate as U+FFFD. */
  export function encodeUtf8(string: string): Uint8Array;
  /** A WebSocket's mask, its first byte the lowest of `key`, over `view` in place. */
  export function mask(view: Uint8Array, key: number): void;
  /** `memcmp` over the shorter length, then the lengths: -1, 0 or 1. */
  export function compare(a: Uint8Array, b: Uint8Array): number;
  /** `compare` of `source[sourceStart, sourceEnd)` with `target[targetStart, targetEnd)`. */
  export function compareOffset(source: Uint8Array, target: Uint8Array, targetStart: number, sourceStart: number,
    targetEnd: number, sourceEnd: number): number;
  /** Copies `count` bytes (overlap allowed): the count copied. */
  export function copy(source: Uint8Array, target: Uint8Array, targetStart: number, sourceStart: number, count: number): number;
  /**
   * Fills `buf[start, end)` with `value` encoded, repeated: -2 when the range is out of
   * bounds, -1 when `value` encodes to no bytes, else the bytes one copy takes.
   */
  export function fillString(buf: Uint8Array, value: string, start: number, end: number, encoding: number): number;
  /** `fillString` with the bytes of `value`. */
  export function fillBuffer(buf: Uint8Array, value: Uint8Array, start: number, end: number): number;
  export function isAscii(view: Uint8Array): boolean;
  /** Whether the bytes are well-formed UTF-8. */
  export function isUtf8(view: Uint8Array): boolean;
  /**
   * The bytes as UTF-8, without a byte order mark unless `keepBom`. `undefined` for what is no
   * `Uint8Array` with a buffer, and with `fatal` for bytes that are not well-formed.
   */
  export function decodeUtf8(view: unknown, keepBom: boolean, fatal: boolean): string | undefined;
  /** Whether each code unit is at most U+00FF. */
  export function isLatin1(string: string): boolean;
  /** The length of the string `utf8Slice` makes of the bytes. */
  export function stringLengthUtf8(view: Uint8Array): number;
  /**
   * Node's `IndexOfString`: `needle` encoded as `encoding` (UTF-8, UCS-2 or latin1),
   * searched for in `buf[0, end)` from `offset`, forward or back: its index, or -1.
   */
  export function indexOfString(buf: Uint8Array, needle: string, offset: number, encoding: number, forward: boolean,
    end: number): number;
  /** Node's `IndexOfBuffer`: as `indexOfString`, of the bytes of `needle`. */
  export function indexOfBuffer(buf: Uint8Array, needle: Uint8Array, offset: number, encoding: number, forward: boolean,
    end: number): number;
  /** Node's `IndexOfNumber`: the byte `needle & 0xFF`. */
  export function indexOfNumber(buf: Uint8Array, needle: number, offset: number, forward: boolean, end: number): number;
  export function swap16(buf: Uint8Array): void;
  export function swap32(buf: Uint8Array): void;
  export function swap64(buf: Uint8Array): void;
  /**
   * WHATWG's forgiving-base64 decode, as a latin1 string; -2 for a character that does
   * not belong, -1 for one left over.
   */
  export function atob(input: string): string | -1 | -2;
  /** Base64 of the string's latin1 bytes; -1 when a character is past U+00FF. */
  export function btoa(input: string): string | -1;
  // The slices give undefined, and `write` -1, for arguments that Node's own checks convert
  // or refuse (see vela/buffer_binding.ts).
  export function asciiSlice(buf: unknown, start: unknown, end: unknown): string | undefined;
  export function latin1Slice(buf: unknown, start: unknown, end: unknown): string | undefined;
  export function ucs2Slice(buf: unknown, start: unknown, end: unknown): string | undefined;
  export function utf8Slice(buf: unknown, start: unknown, end: unknown): string | undefined;
  export function hexSlice(buf: unknown, start: unknown, end: unknown): string | undefined;
  export function base64Slice(buf: unknown, start: unknown, end: unknown): string | undefined;
  export function base64urlSlice(buf: unknown, start: unknown, end: unknown): string | undefined;
  /**
   * Node's `StringBytes::Write`: `string` as `encoding` into `buf` at `offset`, at most
   * `length` bytes (UTF-8 and UCS-2 whole characters; hex up to the first bad pair;
   * base64 and base64url leniently): the count written.
   */
  export function write(buf: unknown, string: unknown, offset: unknown, length: unknown, encoding: number): number;
  /** How far into `buffer` its bytes start at a multiple of `alignment`. */
  export function arrayBufferAlignedOffset(buffer: ArrayBuffer, alignment: number): number;
}

declare module 'vela:node/url' {
  // Node's `internalBinding('url')` (src/node_url.cc), parsing as ada does. Each function
  // that parses writes the URL's components into `components` (Node's `urlComponents`):
  // protocol_end, username_end, host_start, host_end, port, pathname_start, search_start,
  // hash_start and scheme_type, with 4294967295 for a part the URL omits.
  /** The href of `input` parsed against `base` (which must parse), or undefined when it fails. */
  export function parse(components: Uint32Array, input: string, base?: string): string | undefined;
  /** Whether `input` parses against `base`. */
  export function canParse(input: string, base?: string): boolean;
  /**
   * `href` with the part `action` names (Node's kProtocol 0 .. kHref 9) set to `value` as
   * the URL's setter sets it; undefined when the setter refuses the value.
   */
  export function update(components: Uint32Array, href: string, action: number, value: string): string | undefined;
  /** url.format of a WHATWG URL: `href` without the parts not wanted, its host in Unicode when `unicode`. */
  export function format(href: string, hash: boolean, unicode: boolean, search: boolean, auth: boolean): string;
  /**
   * The file: URL of the absolute path `path` (a Windows path when `windows`), with
   * `hostname` as its host on Windows; undefined when it does not parse.
   */
  export function pathToFileURL(components: Uint32Array, path: string, windows: boolean, hostname?: string): string | undefined;
  /** The ASCII form of a domain, as the URL parser makes a host; '' when it is not one. */
  export function domainToASCII(domain: string): string;
  /** The Unicode form of a domain; '' when it is not one. */
  export function domainToUnicode(domain: string): string;
  /** The serialized origin of `input`, which must parse. */
  export function getOrigin(input: string): string | undefined;
  /** Node's `internalBinding('encoding_binding').toASCII` (ada::idna::to_ascii): '' when it fails. */
  export function toASCII(input: string): string;
}

declare module 'vela:node/builtins' {
  /**
   * Node's `BuiltinModule.exists(id)` (internal/bootstrap/realm): whether `id` (without
   * `node:`, as 'fs' or 'internal/util') names one of the built-in modules, internal
   * ones included.
   */
  export function exists(id: string): boolean;
}

/** The application this executable is, if it is one (src/sea.rs). Paths are from its root. */
declare module 'vela:node/sea' {
  export function isSea(): boolean;
  /** Whether it has files. */
  export function isVfsEnabled(): boolean;
  /** Whether `vela compile` made it. */
  export function isProgram(): boolean;
  /** The folder they are in. */
  export function embeddedRoot(): string | undefined;
  export function isExperimentalSeaWarningNeeded(): boolean;
  /** The main script when it is no file: its path as it was given, its text, and whether it is a module. */
  export function mainScript(): [name: string, text: string, isModule: boolean] | undefined;
  export function getAsset(key: string): ArrayBuffer | undefined;
  export function getAssetKeys(): string[];
  /** A file's length; -1 for a folder, -2 for a link, -3 for nothing. */
  export function stat(path: string, follow: boolean): number;
  export function read(path: string): ArrayBuffer | undefined;
  export function list(path: string): string[] | undefined;
  export function realPath(path: string): string | undefined;
  export function link(path: string): string | undefined;
}

declare module 'vela:node/sqlite' {
  type NativeClass = new (...args: unknown[]) => object;
  interface Made {
    Database: NativeClass;
    Statement: NativeClass;
    Session: NativeClass;
    constants: Record<string, number>;
    limitNames: string[];
    /** Limit `index` of an open database, after it is set to `value` if that is given. */
    limit(database: object, index: number, value?: unknown): number;
    /** Takes the arguments of `backup`. There is no id when the backup cannot be made. */
    startBackup(...args: unknown[]): [id: number | undefined, rate: number, progress: Function | undefined, error: object | undefined];
  }
  /** What makes the classes, once. */
  export function prepareSetup(): (
    keys: typeof Object.keys,
    hasOwn: typeof Object.hasOwn,
    limitsOf: (database: object) => object,
    publish: (message: object) => void,
    iterator: symbol,
    dispose: symbol,
    type: symbol,
    iteratorPrototype: object,
  ) => Made;
  /** Whether queries are told of. */
  export function setTraced(on: boolean): void;
  /** Copies up to `pages` pages: SQLite's result, how many there are and how many are left. */
  export function stepBackup(id: number, pages: number): Promise<[result: number, total: number, left: number]>;
  export function endBackup(id: number): void;
  /** What went wrong with the copy. */
  export function backupError(id: number): object;
  /** The error for one of SQLite's results. */
  export function resultError(result: number): object;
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
  export function trace(phase: number, category: string, name: string, id: number, data?: unknown): void;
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

declare function queueMicrotask(callback: () => void): void;

declare module 'vela:node/net' {
  export function isIP(input: string): number;
  /** A stream (0: TCP, 1: a pipe, 2: one that handles go through) with no socket yet: its id, which the
   * calls below take. They give 0 or an error. */
  export function open(kind: number): number;
  /** Has the stream use the descriptor `fd`. */
  export function adopt(id: number, fd: number): number;
  export function bind(id: number, host: string, port: number, flags: number): number;
  export function bindPath(id: number, path: string): number;
  export function listen(id: number, backlog: number): number;
  export function connect(id: number, host: string, port: number): number;
  export function connectPath(id: number, path: string): number;
  /** With `intoMemory`, `nextEvent` only tells that there is something to `readInto`. */
  export function readStart(id: number, intoMemory: boolean): number;
  export function readStop(id: number): number;
  /** How many bytes came, 0 for none yet, or an error or the end. */
  export function readInto(id: number, memory: Uint8Array): number;
  /** An error, or twice how many bytes it is, plus one when some of them wait. */
  export function writeBuffer(id: number, data: Uint8Array): number;
  /** As `writeBuffer`, with a copy of the descriptor `fd` for who reads. */
  export function writePassing(id: number, data: Uint8Array, fd: number): number;
  /** The next descriptor that came with what was read: its type (-1: none), and the stream made of it. */
  export function receive(id: number): [type: number, id: number];
  /** As `writeBuffer`; `encoding` is 0 for Latin-1, 1 for UTF-8, 2 for UTF-16. */
  export function writeString(id: number, data: string, encoding: number): number;
  /** As `writeBuffer`; with `encoded`, each chunk is followed by its encoding. */
  export function writev(id: number, chunks: readonly unknown[], encoded: boolean): number;
  /** The chunks `writev` would write, as one. */
  export function joined(chunks: readonly unknown[], encoded: boolean): Uint8Array;
  export function shutdown(id: number): number;
  export function close(id: number, reset: boolean): number;
  /** The callbacks of a stream that was closed were made. */
  export function closed(): void;
  export function setRef(id: number, refed: boolean): number;
  export function descriptor(id: number): number;
  /** How many bytes wait to be written. */
  export function queued(id: number): number;
  export function sockname(id: number): [err: number, address: string, family: string, port: number];
  export function peername(id: number): [err: number, address: string, family: string, port: number];
  export function setNoDelay(id: number, enable: boolean): number;
  export function setKeepAlive(id: number, enable: boolean, delay: number, interval: number, count: number): number;
  export function setTypeOfService(id: number, value: number): number;
  export function typeOfService(id: number): number;
  export function setMode(id: number, mode: number): number;
  /** Whether the kernel's receive buffer holds bytes for it. */
  export function hasPendingRead(id: number): boolean;
  /**
   * The next thing that happened to a stream: `told` gets what (0: nothing more), the stream's id and the
   * outcome; for a child that ended (8), its id, what it returned and the signal. The bytes that were read
   * are the result.
   */
  export function nextEvent(told: Int32Array): ArrayBuffer | undefined;
  /** Whether the bytes read stay in the host for an HTTP parser: `nextEvent` then has none. */
  export function consume(id: number, on: boolean): void;
  /** A copy of the bytes read last for a stream that is consumed. */
  export function lastRead(): ArrayBuffer;
}

/** The parsers of vela/http_parser.ts, by id; 0 is none. */
declare module 'vela:node/llhttp' {
  export function create(): number;
  export function initialize(id: number, isRequest: boolean, maxHeaderSize: number, lenient: number, list: number): void;
  /** Parses `data` until there is something to tell, which `info` has: see src/http_parser.rs. */
  export function run(id: number, owner: object, info: Int32Array, at: number, asks: number, answer: number, data: Uint8Array): ArrayBuffer | unknown[] | false | undefined;
  /** As `run`, on the bytes the event loop read last. */
  export function runRead(id: number, owner: object, info: Int32Array, at: number, asks: number, answer: number): ArrayBuffer | unknown[] | false | undefined;
  export function finish(id: number, owner: object, info: Int32Array, asks: number, answer: number): ArrayBuffer | unknown[] | false | undefined;
  export function fail(id: number, callback: number): void;
  export function remove(id: number): void;
  export function pause(id: number, pauses: boolean): void;
  export function close(id: number): void;
  export function createList(): number;
  export function listAll(list: number): number[];
  export function listIdle(list: number): number[];
  export function listActive(list: number): number[];
  export function listExpired(list: number, headersTimeout: number, requestTimeout: number): number[];
}

declare module 'vela:node/tls' {
  /** What a `SecureContext` has: its number, or 0 and what is wrong. */
  export function createContext(settings: string[]): [id: number, message: string];
  export function freeContext(id: number): void;
  export function isRevocationList(pem: string): boolean;
  export function parsePfx(data: Uint8Array, passphrase: string): [boolean, string, string, string, string, string];
  /** Has other threads read the certificates that the next three give. */
  export function startLoadingCertificates(extraPath: string, system: boolean, debug: boolean): void;
  export function bundledCertificates(): string[];
  export function systemCertificates(): string[];
  /** The text of the file, or none, which it says on stderr. */
  export function extraCertificates(path: string): string;
  /** The number of a new session, or 0 and why there is none. */
  export function openClient(
    context: number,
    servername: string,
    alpn: Uint8Array,
    session: Uint8Array,
  ): [id: number, code: string, reason: string, message: string];
  export function openServer(): number;
  export function hello(id: number): [
    servername: string, alpn: Uint8Array, sessionId: Uint8Array, hasTicket: boolean, wantsOCSP: boolean];
  /** Answers a client's hello. `flags`: 1 asks for a certificate, 2 needs one, 4 tells of sessions. */
  export function proceed(
    id: number,
    contexts: [own: number, identity: number, keys: number],
    flags: number,
    alpn: Uint8Array,
    ocsp: Uint8Array,
    session: Uint8Array,
  ): void;
  export function feed(id: number, data: Uint8Array): void;
  /** Gives it what the event loop read last. */
  export function feedRead(id: number): void;
  /** What is to be told next: `told` gets it and whether there is output. What a record held is the result. */
  export function next(id: number, told: Int32Array): Uint8Array | undefined;
  export function approve(id: number): void;
  export function logKeys(id: number): void;
  export function setMaxSendFragment(id: number, size: number): void;
  export function write(id: number, data: Uint8Array): boolean;
  export function closeNotify(id: number): void;
  export function takeOutput(id: number): Uint8Array;
  export function takeKeylog(id: number): string[];
  export function takeOcsp(id: number): Uint8Array;
  export function takeTicket(id: number, keep: boolean): [id: Uint8Array, session: Uint8Array];
  export function failure(id: number): [code: string, reason: string, message: string];
  export function verifyPeer(id: number): [code: string, message: string];
  export function negotiated(id: number): string[];
  export function peerCertificates(id: number, complete: boolean): string[];
  export function localCertificate(id: number): string;
  export function sharedSigalgs(id: number): string[];
  export function exportKeyingMaterial(id: number, length: number, label: string, context?: Uint8Array): Uint8Array;
  export function closeSession(id: number): void;
}

declare module 'vela:node/processes' {
  /**
   * Starts a program: its id and process id, or an error and 0. `stdio` has two numbers for each stream:
   * 0 (none), 1 (a pipe, and the id of the stream that gets this end) or 2 (a descriptor). `options`
   * are whether it is detached, its user, its group (-1: this one's) and whether it is a worker's,
   * for which workers must be granted and not processes: `file` is then this program's own.
   */
  export function spawn(
    file: string, args: string[], cwd: string, env: string[], stdio: number[], options: number[],
  ): [id: number, pid: number];
  /**
   * Runs a program to its end. The number of a pipe says whether the program reads (1) and writes (2) it;
   * `options` go on with the timeout, how much it may write and the signal that stops it. The result is the
   * process id, what it returned (-1: it did not run), the signal that ended it, an error, and what it
   * wrote to each stream.
   */
  export function spawnSync(
    file: string, args: string[], cwd: string, env: string[], stdio: number[],
    inputs: (Uint8Array | undefined)[], options: number[],
  ): (number | ArrayBuffer | null)[];
  export function kill(pid: number, signal: number): number;
  export function setRef(id: number, refed: boolean): void;
  export function close(id: number): void;
}

declare module 'vela:node/dgram' {
  /** For a report: whether `unref()` was called, and the bytes and datagrams that wait here. */
  export function tell(id: number, unrefed: boolean, bytes: number, count: number): void;
  /** `asks`: it is one that asks a name server. */
  export function open(asks?: boolean): number;
  export function close(id: number): void;
  export function fd(id: number): number;
  export function adopt(id: number, fd: number): number;
  export function bind(
    id: number,
    v6: boolean,
    host: string,
    port: number,
    flags: number,
  ): number;
  export function connect(
    id: number,
    v6: boolean,
    host: string,
    port: number,
  ): number;
  export function disconnect(id: number): number;
  export function send(
    id: number,
    v6: boolean,
    bytes: Uint8Array,
    host: string,
    port: number,
  ): number;
  export function writable(id: number): Promise<void>;
  export function recvStart(id: number, v6: boolean): number;
  export function recv(id: number, started: number): Promise<[number, Uint8Array, string, string, number]>;
  export function recvStop(id: number): void;
  export function sockname(id: number): [number, string, string, number];
  export function peername(id: number): [number, string, string, number];
  export function setBroadcast(id: number, on: boolean): number;
  export function setTTL(id: number, ttl: number): number;
  export function setMulticastTTL(id: number, ttl: number): number;
  export function setMulticastLoopback(id: number, on: boolean): number;
  export function setMulticastInterface(id: number, address: string): number;
  export function membership(id: number, join: boolean, group: string, address?: string): number;
  export function sourceMembership(
    id: number,
    join: boolean,
    source: string,
    group: string,
    address?: string,
  ): number;
  export function bufferSize(id: number, size: number, receive: boolean): [number, number];
}

declare module 'vela:node/dns' {
  export function lookup(
    hostname: string,
    family: number,
  ): Promise<[number, string[], number[]]>;
  /** `resolv.conf` (0), `hosts` (1) or `services` (2) as latin1, empty when it cannot be read. */
  export function systemFile(which: number): string;
}

declare module 'vela:node/zlib' {
  /** Message, errno, code. */
  export type Failure = [string, number, string];
  /** How much input is left, and the output. */
  export type Written = [number, Uint8Array, Failure | undefined];
  export function openZlib(
    mode: number,
    windowBits: number,
    level: number,
    memLevel: number,
    strategy: number,
    dictionary: Uint8Array | undefined,
    rejectsGarbage: boolean,
  ): number;
  /** Brotli and zstd: `params` by key, -1 where there is none. */
  export function open(
    mode: number,
    params: Uint32Array,
    size: number | undefined,
    dictionary: Uint8Array | undefined,
    rejectsGarbage: boolean,
  ): [number, Failure | undefined];
  /** On the pool, one at a time. Without input it goes on with what is left of the last. */
  export function write(id: number, flush: number, input: Uint8Array | undefined, room: number): Promise<Written>;
  /** All of the input, and its output up to a byte past `limit`. */
  export function writeAll(id: number, flush: number, input: Uint8Array, limit: number): Written;
  /** Closes the stream when `object` is collected. */
  export function closeWith(id: number, object: object): void;
  /** `state` is the room for output; it gets the room and the input that are left. */
  export function writeSync(
    id: number,
    flush: number,
    input: Uint8Array,
    inputOffset: number,
    inputLength: number,
    output: Uint8Array,
    outputOffset: number,
    state: Uint32Array,
  ): Failure | undefined;
  export function params(id: number, level: number, strategy: number): Failure | undefined;
  export function reset(id: number): Failure | undefined;
  export function close(id: number): void;
  export function crc32(data: Uint8Array, initial: number): number;
}

declare module 'vela:addons' {
  export function version(): string;
  export function load(path: string, global: typeof globalThis, node: number): unknown;
  /** What Node-API uses of the library, whatever the program does to `globalThis` later. */
  export function setLibrary(library: () => typeof primordials, bufferPrototype: Buffer, nodeApi: () => object): void;
}

/** Node's permission model (src/permission.rs), which the host functions ask themselves. */
declare module 'vela:node/permission' {
  /** Whether `--permission` or `--permission-audit` was given. */
  export function enabled(): boolean;
  /** `--permission-audit`: what is not granted is told of, and done. */
  export function auditing(): boolean;
  /** `scope` is a name of `process.permission`; a path that is no text comes as its bytes. */
  export function has(scope: string, reference?: string, bytes?: Uint8Array): boolean;
  export function drop(scope: string, reference?: string, bytes?: Uint8Array): void;
  /** These throw when the path, the network, or workers, are not granted. */
  export function checkRead(path: string): void;
  export function checkWrite(path: string): void;
  export function checkNet(resource: string): void;
  export function checkWorker(): void;
  /** `callback` is told of what is refused or dropped, with the scope's number. */
  export function onPublish(callback: (scope: number, resource: string, dropped: boolean) => void): void;
}

/** What a program gives its worker, over the worker's channel and not in its environment. */
declare module 'vela:node/worker_start' {
  /**
   * To the worker at the other end of socket `fd`: its environment as `environment()` gives it, its
   * arguments, the code it runs if not a file (`module`: an ES module, else a script), its
   * `workerData` and its environment data. All of it is sent when this returns.
   */
  export function give(fd: number, variables: string[], args: string[], source: string | undefined, module: boolean,
    data: Uint8Array | undefined, environmentData: Uint8Array | undefined): void;
  /** Child process `pid` is worker `thread`. `loop` is what `watchLoop` gave, `channel` what `openChannel` did,
   * `pipes` are the descriptors to it. */
  export function isWorker(pid: number, thread: number, name: string, loop: number, channel: number, pipes: number[]): void;
  /** Asks worker process `pid` for what `bits` are (`ASK_*` of internal/channel): false when it cannot be. */
  export function ask(pid: number, loop: number, bits: number): boolean;
  /** In a worker: has `answer` hear what the parent asks, also while a script runs, which then is at `places`. */
  export function answerParent(answer: (bits: number, places?: string[]) => void): void;
  /** In a worker: the trigger of the report that was asked for. */
  export function reportTrigger(bits: number): string;
  /** Gives the parent that report. */
  export function giveReport(report: string): void;
  /** The writing end of the channel `fd`, by a number, which has a copy of the descriptor. */
  export function openChannel(fd: number): number;
  /** Never waits, and all of it arrives whatever this side does then. Dropped when the other side is gone.
   * `loop` is what `watchLoop` gave for the worker, 0 in one. */
  export function post(channel: number, loop: number, bytes: Uint8Array): void;
  /** How many bytes the other side has posted, those on their way too. */
  export function posted(loop: number): number;
  /** The other side reads the end, after what was posted. */
  export function endChannel(channel: number): void;
  export function closeChannel(channel: number): void;
  /** What has arrived on the channel `fd` and was not read, up to 64 KiB of it: when there is nothing yet,
   * after `ms` milliseconds at most (-1: whenever it comes). */
  export function arrived(fd: number, ms: number): Uint8Array | undefined;
  /** Whether the other side of the channel `fd` is gone: what it wrote can still be read. */
  export function isClosed(fd: number): boolean;
  /** In the worker, once: `workerData` (0) or the environment data (1). */
  export function take(which: number): Uint8Array | undefined;
}

declare module 'vela:node/shared' {
  export function directory(): string;
  export function joinDirectory(path: string): void;
  /** For `receive` in another process, once; -1 when it cannot be shared. */
  export function send(buffer: ArrayBuffer | SharedArrayBuffer): number;
  export function receive(id: number): ArrayBuffer;
  export function enqueue(
    buffer: ArrayBuffer | SharedArrayBuffer,
    array: ArrayBufferView,
    index: number,
    value: number | bigint,
  ): number;
  export function sleep(ticket: number, ms: number): Promise<boolean>;
}

/** Values of Temporal, whose classes are numbered from 1 for PlainDate: src/temporal.rs. */
declare module 'vela:node/temporal' {
  export function setClasses(protos: object[]): void;
  export function kind(value: unknown): number;
  export function get(value: unknown, kind: number, property: number): unknown;
  export function attachGetter(getter: Function, kind: number, property: number): void;
  export function init(object: object, kind: number, numbers: number[], calendar?: string): void;
  export function initDate(object: object, year: number, month: number, day: number, calendar?: string): void;
  export function initEpoch(object: object, epoch: bigint, timeZone?: string, calendar?: string): void;
  export function parse(kind: number, text: string, disambiguation: number, offset: number): object;
  export function fromDate(year: number, month: number, day: number, monthCode: string | undefined, overflow: number): object;
  /** Years to nanoseconds of a duration in text, without a Temporal.Duration. */
  export function durationFields(text: string): number[];
  export function fromFields(
    kind: number, numbers: number[], monthCode?: string, era?: string, calendar?: string, offset?: string, timeZone?: string,
  ): object;
  function change(value: object, numbers: number[], monthCode?: string, era?: string, offset?: string): object;
  export { change as with };
  export function convert(value: object, kind: number): object;
  export function withCalendar(value: object, calendar: string): object;
  export function withTime(value: object, time: object | undefined): object;
  export function toZoned(value: object, timeZone: string, time: object | undefined, disambiguation: number): object;
  export function complete(value: object, numbers: number[], era?: string): object;
  export function add(value: object, duration: object, negate: boolean, overflow: number): object;
  export function addSame(kind: number, value: unknown, duration: unknown, negate: boolean): object | null | undefined;
  export function addFields(kind: number, value: object, negate: boolean, overflow: number, numbers: number[]): object;
  export function difference(
    value: object, other: object, since: boolean, largest: number, smallest: number, increment: number, mode: number,
  ): object;
  export function differenceSame(kind: number, value: unknown, other: unknown, since: boolean): object | null;
  export function round(value: object, smallest: number, increment: number, mode: number): object;
  export function compare(a: object, b: object): number;
  export function compareSame(kind: number, a: unknown, b: unknown): number;
  export function equals(a: object, b: object): boolean;
  export function text(value: object, shown: number, digits: number, smallest: number, mode: number, timeZone?: string): string;
  export function textPlain(kind: number, value: unknown): string | null;
  export function instant(milliseconds: number): object;
  export function instantOf(epoch: bigint): object;
  export function now(): object;
  export function startOfDay(value: object): object;
  export function transition(value: object, next: boolean): object | null;
  export function epochMilliseconds(value: object): number;
  export function sameCalendars(a: object, b: object): boolean;
  export function calendar(text: string, strict: boolean): string;
  export function timeZone(text: string, strict: boolean): string;
  export function checkOffset(text: string): void;
  export function checkMonthCode(text: string): void;
  export function relativeTo(text: string): object;
  export function negated(value: object): object;
  export function abs(value: object): object;
  export function roundDuration(
    value: object, largest: number, smallest: number, increment: number, mode: number, relativeTo: object | undefined,
  ): object;
  export function total(value: object, unit: number, relativeTo: object | undefined): number;
  export function compareDurations(a: object, b: object, relativeTo: object | undefined): number;
}

declare module 'vela:node/wasm' {
  export function setup(
    coerce: (kinds: number[], values: unknown[]) => unknown[],
    trap: (message: string) => Error,
    exception: () => object,
    list: (values: unknown, count: number) => unknown[],
  ): number;
  export function validate(bytes: Uint8Array): boolean;
  /** `[module, '']` or `[-1, message]`. */
  export function compile(bytes: Uint8Array): [module: number, message: string];
  export function compileAsync(bytes: Uint8Array): Promise<[module: number, message: string]>;
  /** Name and kind of each. */
  export function moduleExports(module: number): string[];
  /** Module, name and kind of each. */
  export function moduleImports(module: number): string[];
  export function customSections(module: number, name: string): ArrayBuffer[];
  /** `['', exports]`, or what is wrong with an import. */
  export function instantiate(
    module: number,
    values: unknown[],
    ids: number[],
  ): [message: string, exports: Array<number | (() => unknown)>];
  export function memoryNew(initial: number, maximum: number, shared: boolean): number;
  export function memoryBuffer(memory: number, resizable: number, target?: ArrayBuffer): ArrayBuffer;
  export function memoryGrow(memory: number, pages: number): number;
  export function memoryLimit(memory: number): [pages: number, shared: boolean];
  export function globalNew(type: string, mutable: boolean, value: unknown): number;
  export function globalGet(global: number): unknown;
  export function globalMutable(global: number): boolean;
  export function globalSet(global: number, value: unknown): void;
  export function tableNew(type: string, initial: number, maximum: number, value: unknown): number;
  export function tableInfo(table: number): [length: number, type: string];
  export function tableGet(table: number, index: number): unknown;
  export function tableSet(table: number, index: number, value: unknown): void;
  export function tableGrow(table: number, delta: number, value: unknown): number;
  export function tagNew(parameters: string[]): number;
  export function tagArity(tag: number): number;
  export function exceptionNew(target: object, tag: number, values: unknown[]): void;
  export function exceptionGet(target: object, tag: number, index: number): [same: boolean, value: unknown];
}

/** The connections of vela/http2.ts, by id (src/http2.rs): for one that is closed nothing happens. */
declare module 'vela:node/nghttp2' {
  export function create(server: boolean, options: Uint32Array, customSettings: Uint32Array): number;
  export function close(id: number): void;
  /**
   * Goes on with `data` until there is an event, which `info` has: how far it was read, the event, three
   * numbers about it, how many headers there are, and what is wanted next. The result has the rest of it.
   */
  export function receive(id: number, info: Uint32Array, data: Uint8Array): ArrayBuffer | string[] | undefined;
  /** As `receive`, on the bytes the event loop read last. */
  export function receiveRead(id: number, info: Uint32Array): ArrayBuffer | string[] | undefined;
  /** Goes on with what is to be sent until there is an event. The last one comes with the bytes. */
  export function send(id: number, info: Uint32Array): ArrayBuffer | undefined;
  /** From now on `pieces` has where the pieces of those bytes end that nghttp2 gives one by one. */
  export function cutPieces(id: number): void;
  export function pieces(id: number): number[];
  /** The streams whose writes are in those bytes, once for each write. */
  export function finished(id: number): number[];
  /** Whether it wants to read (1) and to write (2). */
  export function wants(id: number): number;
  export function setClosing(id: number, closing: boolean): void;
  export function request(id: number, headers: string, isEmpty: boolean, trailers: boolean): number;
  export function respond(id: number, stream: number, headers: string, isEmpty: boolean, trailers: boolean): number;
  export function inform(id: number, stream: number, headers: string): void;
  export function sendTrailers(id: number, stream: number, headers: string): number;
  export function push(id: number, stream: number, headers: string, isEmpty: boolean, trailers: boolean): number;
  export function write(id: number, stream: number, data: Uint8Array, isLast: boolean): void;
  export function endWrites(id: number, stream: number): void;
  export function setReading(id: number, stream: number, reading: boolean): void;
  export function reset(id: number, stream: number, code: number): void;
  export function destroyStream(id: number, stream: number): void;
  export function forgetStream(id: number, stream: number): void;
  export function goaway(id: number, code: number, lastStream: number, data?: Uint8Array): void;
  export function terminate(id: number, code: number): void;
  export function settings(id: number, settings: Uint32Array): number;
  export function packSettings(settings: Uint32Array): ArrayBuffer | undefined;
  export function ping(id: number, payload: Uint8Array): void;
  export function altsvc(id: number, stream: number, origin: string, value: string): void;
  export function origin(id: number, origins: string): void;
  export function setWindow(id: number, size: number): number;
  export function setNextStream(id: number, stream: number): boolean;
  export function state(id: number, state: Float64Array): void;
  export function streamState(id: number, stream: number, state: Float64Array): void;
  export function streamStats(id: number, stream: number, stats: Float64Array): void;
  /** How many frames were received and sent. */
  export function frames(id: number): number[];
  export function readSettings(id: number, local: boolean, buffer: Uint32Array): void;
}

declare module 'vela:node/crypto' {
  export function generatePrivateKey(kind: string): Uint8Array | undefined;
  export function aesOcb(
    encrypt: boolean, key: Uint8Array, nonce: Uint8Array, aad: Uint8Array, data: Uint8Array, tagLength: number,
  ): Uint8Array | undefined;
  export function cshake(strength: number, data: Uint8Array, outLen: number, name: Uint8Array, custom: Uint8Array): Uint8Array;
  export function kmac(strength: number, key: Uint8Array, data: Uint8Array, custom: Uint8Array, outBits: number): Uint8Array;
  export function blake2Mac(
    wide: boolean, key: Uint8Array, data: Uint8Array, salt: Uint8Array, custom: Uint8Array, outLen: number,
  ): Uint8Array;
  export function poly1305(key: Uint8Array, data: Uint8Array): Uint8Array;
  export function sipHash(key: Uint8Array, data: Uint8Array, outLen: number): Uint8Array;
  export function turboShake(strength: number, domain: number, data: Uint8Array, outLen: number): Uint8Array;
  export function kangarooTwelve(strength: number, data: Uint8Array, custom: Uint8Array, outLen: number): Uint8Array;
  export function argon2d(
    password: Uint8Array, nonce: Uint8Array, secret: Uint8Array, data: Uint8Array,
    parallelism: number, length: number, memory: number, passes: number,
  ): Uint8Array | undefined;
  export function argon2i(
    password: Uint8Array, nonce: Uint8Array, secret: Uint8Array, data: Uint8Array,
    parallelism: number, length: number, memory: number, passes: number,
  ): Uint8Array | undefined;
  export function argon2id(
    password: Uint8Array, nonce: Uint8Array, secret: Uint8Array, data: Uint8Array,
    parallelism: number, length: number, memory: number, passes: number,
  ): Uint8Array | undefined;
  export function ecShared(curve: string, scalar: Uint8Array, point: Uint8Array): Uint8Array | undefined;
  export function ecPublic(curve: string, scalar: Uint8Array, form: number): Uint8Array | undefined;
  export function ecPoint(curve: string, point: Uint8Array, form: number): Uint8Array | undefined;
  export function keyAgreement(privateKey: Uint8Array, publicKey: Uint8Array): Uint8Array | undefined;
  export function keySign(algorithm: string, key: Uint8Array, data: Uint8Array, prehashed: boolean): Uint8Array;
  export function keyVerify(algorithm: string, key: Uint8Array, data: Uint8Array, signature: Uint8Array,
    prehashed: boolean): boolean;
  export function getHashes(): string[];
  export function getCiphers(): string[];
  /** Its mode, name, number, and lengths of key, block and IV; by the number if `name` is empty. */
  export function getCipherInfo(name: string, nid: number):
    [mode: string, name: string, nid: number, keyLength: number, blockSize: number, ivLength: number] | undefined;
  export function hash(alg: string, data: Uint8Array, outLen: number): [boolean, string, Uint8Array];
  /** The cipher, or below 0 the number of what is wrong (cipher.ts). */
  export function cipherCreate(name: string, key: Uint8Array, iv: Uint8Array, encrypt: boolean, authTagLength: number,
    options: number): number;
  export function cipherFree(id: number): void;
  export function cipherUpdate(id: number, data: Uint8Array): Uint8Array | undefined;
  /** The number of what is wrong or 0, the last bytes, and the tag of an authenticated cipher that encrypts. */
  export function cipherFinal(id: number): [error: number, out: Uint8Array, tag: Uint8Array];
  export function cipherSetAutoPadding(id: number, autoPadding: boolean): boolean;
  export function cipherSetAAD(id: number, aad: Uint8Array): boolean;
  export function cipherSetAuthTag(id: number, tag: Uint8Array): number;
  export function hmac(alg: string, key: Uint8Array, data: Uint8Array): [boolean, string, Uint8Array];
  export function randomBytes(size: number): [boolean, string, Uint8Array];
  /** A version 4 UUID, of random bytes read ahead for several if `cached`. */
  export function randomUUID(cached: boolean): string;
  export function timingSafeEqual(a: Uint8Array, b: Uint8Array): boolean;
  export function pbkdf2Sync(
    password: Uint8Array,
    salt: Uint8Array,
    iterations: number,
    keylen: number,
    digest: string,
  ): [boolean, string, Uint8Array];
  export function pbkdf2Async(
    password: Uint8Array,
    salt: Uint8Array,
    iterations: number,
    keylen: number,
    digest: string,
  ): Promise<[boolean, string, Uint8Array]>;
  export function hkdfSync(
    digest: string,
    ikm: Uint8Array,
    salt: Uint8Array,
    info: Uint8Array,
    keylen: number,
  ): [boolean, string, Uint8Array];
  export function hkdfAsync(
    digest: string,
    ikm: Uint8Array,
    salt: Uint8Array,
    info: Uint8Array,
    keylen: number,
  ): Promise<[boolean, string, Uint8Array]>;
  export function x509Inspect(data: Uint8Array): [boolean, string, Uint8Array, string];
  export function x509ToLegacy(der: Uint8Array): [boolean, string, string];
  export function x509Verify(certDer: Uint8Array, spkiDer: Uint8Array): boolean;
  export function x509CheckIssued(certDer: Uint8Array, issuerDer: Uint8Array): boolean;
  export function x509CheckPrivateKey(certDer: Uint8Array, privSpkiDer: Uint8Array): boolean;
  export function x509CheckHost(certDer: Uint8Array, host: string, flags: number): [boolean, string, string];
  export function x509CheckEmail(certDer: Uint8Array, email: string, flags: number): [boolean, string, string];
  export function x509CheckIP(certDer: Uint8Array, ip: string): [boolean, string, string];
  export function keyParsePublic(data: Uint8Array): [boolean, string, Uint8Array, string];
  export function keyParsePrivate(data: Uint8Array): [boolean, string, Uint8Array, Uint8Array, string];
  export function keyExportPem(der: Uint8Array, label: string): string;
  export function bnModPow(base: Uint8Array, exponent: Uint8Array, modulus: Uint8Array): Uint8Array | undefined;
  export function isPrime(candidate: Uint8Array, checks: number): boolean;
  export function generatePrime(bits: number, safe: boolean, add: Uint8Array, rem: Uint8Array): Uint8Array;
  export function generateRsaKey(bits: number, exponent: number): Uint8Array | undefined;
  export function rsaDetails(spki: Uint8Array): [boolean, number, string];
  export function rsaEncode(der: Uint8Array, publicKey: boolean, pkcs1: boolean): [boolean, Uint8Array];
  /** With `prehashed`, `data` is the digest of the message and not the message. */
  export function rsaSign(hash: string, key: Uint8Array, data: Uint8Array, saltLen: number, prehashed: boolean): Uint8Array;
  export function rsaVerify(hash: string, key: Uint8Array, data: Uint8Array, signature: Uint8Array, saltLen: number,
    prehashed: boolean): boolean;
  /** A hash under way: its id, 0 for an unknown algorithm, -1 for a length it cannot have. */
  export function hashNew(alg: string, outLen: number): number;
  /** An HMAC under way: its id, 0 for an unknown hash. */
  export function hmacNew(alg: string, key: Uint8Array): number;
  export function hashUpdate(id: number, data: Uint8Array): boolean;
  export function hashUpdateUtf8(id: number, data: string): boolean;
  export function hashUpdateLatin1(id: number, data: string): boolean;
  /** As `hashNew`, the copy having `outLen` of its own. */
  export function hashCopy(id: number, outLen: number): number;
  /** The digest, after which the id is free: empty once it is. */
  export function hashDigest(id: number): Uint8Array;
  export function hashDigestHex(id: number): string;
  export function hashFree(id: number): boolean;
  export function rsaCrypt(
    key: Uint8Array, data: Uint8Array, publicKey: boolean, oaep: boolean, hash: string, label: Uint8Array, mgfHash: string,
  ): [boolean, Uint8Array];
  export function ecCurve(spki: Uint8Array): string;
  export function ecSec1(pkcs8: Uint8Array): [boolean, Uint8Array];
}

declare module 'node:internal/process/task_queues' {
  /** Node's `queueMicrotask`, which runs the callback in the async context it was queued in. */
  export function queueMicrotask(callback: () => void): void;
}

declare module 'vela:eval' {
  /**
   * Keeps compiled code in `directory`: Node's `CompileCacheEnableStatus`, the message and the
   * directory. `disabled`: `NODE_DISABLE_COMPILE_CACHE` is set.
   */
  export function enableCompileCache(directory: string, portable: boolean, readOnly: boolean, disabled: boolean): [number, string, string];
  /** The one in use, `''` for none. */
  export function compileCacheDirectory(): string;
  export function flushCompileCache(): void;
  /** The URL `import(specifier)` in `filename` loads, or the code and message of the error. */
  export function resolveImport(
    specifier: string, filename: string, type?: string, conditions?: readonly string[],
  ): [url: string] | [code: string, message: string, missing: string];
  /** The file, nothing when there is none, or the error's code, message and URL. */
  export function resolveRequire(specifier: string, parentDir: string, conditions?: readonly string[], from?: string): string[];
  /** What the search for modules warns of, since the last call: of each its type, its code or `''`, and its message. */
  export function takeNotices(): string[];
  /**
   * The static imports of a module with this source: specifier and `type` attribute (`''`
   * without one) in turn. Undefined for a CommonJS module. `format`: Node's, `''` to find out.
   * Source that does not parse has none: compiling it says why.
   */
  export function moduleRequests(url: string, format: string, source: string): string[] | undefined;
  /** The names an ES module can import from the CommonJS file, and from those it re-exports. */
  export function commonjsNames(filename: string): string[];
  /** Whether stacks say the places of source maps: the report of an error shows the code there. */
  export function mapSources(on: boolean): void;
  /** The code with its types blanked; else what is wrong with it, the message, the line, and the code there. */
  export function stripTypes(code: string): [code: string] | [kind: 'UnsupportedSyntax' | 'InvalidSyntax', message: string, line: string, snippet: string];
  /** Where the ES module awaits at its top level: line, column and the text of the line in turn. */
  export function topLevelAwaits(url: string, format: string, source: string): string[];
  /** The `package.json` that governs the file, if any, and its `"type"`, if it has one. */
  export function packageScope(filename: string): [filename?: string, type?: string];
  /** Whether the program imports the module with this URL before it runs. */
  export function hasModule(url: string): boolean;
  /**
   * `evalCode` with modules that hooks gave: of each its URL, format, source, how many
   * specifiers it imports, and each of those followed by the URL it resolved to.
   */
  export function evalHooked(code: string, filename: string, modules: string[]): unknown;
  export function evalCode(code: string, filename?: string): unknown;
  /** Indirect `eval`: global code, a classic script whose `let` and `const` are its own. */
  export function evalGlobal(code: string): unknown;
  /** The code of a direct `eval`; `scope` and `objects`: what it sees (vela-front's `eval.rs`). */
  export function evalDirect(code: string, scope: string, objects: string): unknown;
  /** The function `code`, one function expression, makes; undefined if `known` and that text was not given before. */
  export function evalFunction(code: string, known: boolean): unknown;
  /**
   * A classic script, compiled and kept: its id, and what its `sourceURL` and
   * `sourceMappingURL` comments say, and whether it was there: the same text of the
   * same name and offsets is compiled once. `imports` is whom its `import()`s are asked of, `scope` the `vm` context
   * whose errors it throws.
   */
  export function compileScript(
    code: string, filename: string, line: number, column: number, imports: number, scope?: object,
  ): [number, string | undefined, string | undefined, boolean];
  /**
   * Runs one in `scope`, else in the main context. It is stopped after `timeout` ms, or by
   * SIGINT with `sigint`: an error whose `code` says which. With `runMicrotasks` it has a
   * microtask queue of its own, which that function runs before it returns. With `display`
   * what it throws gets its source line (Node's `arrow_message_private_symbol`).
   */
  export function runScript(
    id: number, scope: object | undefined, timeout: number | undefined, sigint: boolean,
    runMicrotasks: (() => void) | undefined, display: boolean,
  ): unknown;
  /** A function, whose free names are first looked up in `extensions`, the last one first. */
  export function compileFunction(
    code: string, params: string[], filename: string, line: number, column: number, imports: number,
    scope: object | undefined, extensions: object[],
  ): [Record<string, unknown>, string | undefined, string | undefined];
  /**
   * Of the code of a `vm.SourceTextModule`: whether it awaits at its top level (`1`), and for each of its
   * imports the specifier, the phase (`source` or nothing), how many attributes it has, and those.
   */
  export function vmModule(code: string, name: string, line: number, column: number, scope: object | undefined): string[];
  /**
   * Links the modules `given` with each other and those that were before, in the context `scope`. Of each its URL, name, whom its `import()`s are asked of, line, column, source, how many modules it
   * imports, and each of those by the name the compiler has for it and by its URL.
   */
  export function linkVmModules(given: string[], scope: object | undefined): void;
  /** Calls `run` in the context `scope`; stopped as `runScript` is. */
  export function runInRealm(
    run: unknown, scope: object | undefined, timeout: number | undefined, sigint: boolean, runMicrotasks: (() => void) | undefined,
  ): unknown;
  /** What `cachedData` for the script, or else for `code`, says, in hexadecimal digits. */
  export function cacheKey(script: number | undefined, code: string | undefined): string;
  /**
   * The function Node runs a CommonJS module in, or undefined when `code` is an ES module and
   * `format`, Node's, does not say `commonjs`.
   */
  export function compileWrapper(code: string, filename: string, format?: string | null): import('node:internal/modules/cjs/loader').Wrapper | undefined;
}

/** Diagnostic reports (src/report.rs). */
declare module 'vela:node/report' {
  /** `process.versions` as name, version, name, version, ...; `napi` is that of Node-API. */
  export function versions(napi: string): string[];
  /** `DiagnosticFilename`: `<prefix>.<date>.<time>.<process>.<thread>.<number>.<extension>`. */
  export function diagnosticName(prefix: string, extension: string): string;
  /** Has a full heap write a snapshot and go on, `count` times. `checked`: only with the permission to. */
  export function snapshotNearHeapLimit(count: number, checked: boolean): void;
  /** The names of V8's heap spaces. */
  export function heapSpaces(): string[];
  /** Has `kept` tell, when `--process-timeout` ends the program, how many ports keep it alive and `watchedFiles()`. */
  export function onProcessTimeout(kept: () => [ports: number, watched: string[]]): void;
  /** A `--report-*` switch or name, by its place in the host's `SWITCHES` or `NAMES`. */
  export function isOn(which: number): boolean;
  export function turn(which: number, on: boolean): void;
  export function name(which: number): string;
  export function rename(which: number, name: string): void;
  /** The text of a report. `places` are where a script is that was stopped for it. `error` is the stack, then names and values of properties; `watched` is `watchedFiles()`. */
  export function make(event: string, trigger: string, error: string[] | undefined, watched: string[], places: string[] | undefined): string;
  /** Writes one: its file's name ('' when that failed), and what Node prints of it on stderr. */
  export function write(
    event: string,
    trigger: string,
    file: string | undefined,
    error: string[] | undefined,
    watched: string[],
  ): [filename: string, words: string];
}

declare module 'vela:node/signal' {
  /** Listens for a signal: `[errno, id]` (libuv's error numbers). */
  export function start(signum: number): [number, number];
  /** Waits for the signal: how often it came since the last call, 0 once stopped. */
  export function next(id: number): Promise<number>;
  /** Whether the loop waits for it, which only a report asks. */
  export function setRefed(id: number, refed: boolean): void;
  export function stop(id: number): void;
}

declare module 'vela:node/fs_watch' {
  /** Starts a kernel watch on a file or directory: `[errno, id]` (libuv's error numbers). */
  export function start(path: string, recursive: boolean): [number, number];
  /**
   * Waits for the watch's events: `'r' + name` for a rename, `'c' + name` for a
   * change, without a name when it is not known. Empty once the watch stopped.
   */
  export function next(id: number): Promise<string[]>;
  /** Whether the loop waits for it, which only a report asks. */
  export function setRefed(id: number, refed: boolean): void;
  export function stop(id: number): void;
}
