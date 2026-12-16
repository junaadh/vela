// What Node's lib/internal/bootstrap/node.js (and realm.js) does before a program runs,
// as far as the ported modules need it: `process` becomes an EventEmitter with what the
// host knows of the process (platform, working directory, environment, argv, stdio),
// exit and its events, warnings, and the global `console`; error stacks are Node's.
// Vela's own code, not a port: Node's file sets up far more, and the rest comes as the
// modules that need it are ported. Where Node's lines are followed, they are quoted.

import EventEmitter from 'node:events';
import { initializeGlobalConsole } from 'node:internal/console/constructor';
import { prepareStackTraceCallback } from 'node:internal/errors';
import { UVException } from 'node:internal/errors';
import { defineLazyProperties } from 'node:internal/util';
import { exit, hrtime, hrtimeBigInt, kill, kNoFailure, reallyExit } from 'node:internal/process/per_thread';
import { StdioWriteStream } from 'node:internal/process/stdio';
import { emitWarning, onWarning } from 'node:internal/process/warning';
import { parseFileMode, validateInteger, validateString } from 'node:internal/validators';
import { load as hostLoadAddon } from 'vela:addons';
import { evalCode as hostEvalCode, resolveImport, resolveRequire as hostResolveRequire } from 'vela:eval';
import {
  abort as hostAbort,
  arch,
  argv,
  chdir as hostChdir,
  cwd,
  getegid,
  geteuid,
  getgid,
  getuid,
  kill as hostKill,
  umask as hostUmask,
  writeString,
  environment,
  execPath,
  pid,
  platform,
  ppid,
  uptime,
  velaVersion,
} from 'vela:node/process';

const {
  FunctionPrototypeCall,
  NumberIsNaN,
  ObjectCreate,
  ObjectDefineProperty,
  ObjectFreeze,
  ObjectSetPrototypeOf,
  ReflectApply,
  SymbolToStringTag,
} = primordials;

function defineValue(name: string, value: unknown): void {
  ObjectDefineProperty(process, name, {
    __proto__: null,
    value,
    writable: true,
    enumerable: true,
    configurable: true,
  });
}

// `process` is an EventEmitter. Node's process object has a prototype of its own, which
// it makes inherit from EventEmitter.prototype; the prelude's is a plain object, so it gets
// a prototype here first.
//   const origProcProto = ObjectGetPrototypeOf(process);
//   ObjectSetPrototypeOf(origProcProto, EventEmitter.prototype);
//   FunctionPrototypeCall(EventEmitter, process);
const processPrototype: object = ObjectCreate(EventEmitter.prototype);
ObjectSetPrototypeOf(process, processPrototype);
FunctionPrototypeCall(EventEmitter, process);
ObjectDefineProperty(process, SymbolToStringTag, {
  __proto__: null,
  enumerable: false,
  writable: true,
  configurable: false,
  value: 'process',
});

defineValue('platform', platform());
defineValue('arch', arch());
// Node's does_own_process_state.js: the working directory, cached until `chdir`.
let cachedCwd = '';
defineValue('cwd', function wrappedCwd(): string {
  if (cachedCwd === '')
    cachedCwd = cwd();
  return cachedCwd;
});
defineValue('chdir', function wrappedChdir(directory: string): void {
  validateString(directory, 'directory');
  const err = hostChdir(directory);
  if (err !== 0) {
    // Node's C++ throws UVException(err, "chdir", nullptr, cwd, directory).
    throw new UVException({ errno: err, syscall: 'chdir', path: cwd(), dest: directory });
  }
  // Mark cache that it requires an update.
  cachedCwd = '';
});
defineValue('umask', function wrappedUmask(mask?: number | string): number {
  if (mask !== undefined) {
    mask = parseFileMode(mask, 'mask');
  }
  return hostUmask(mask);
});
defineValue('abort', function abort_(): never {
  return hostAbort();
});
defineValue('getuid', function getuid_(): number {
  return getuid();
});
defineValue('geteuid', function geteuid_(): number {
  return geteuid();
});
defineValue('getgid', function getgid_(): number {
  return getgid();
});
defineValue('getegid', function getegid_(): number {
  return getegid();
});
defineValue('_kill', function _kill(pid: number, signal: number): number {
  return hostKill(pid, signal);
});
defineValue('kill', kill);
// Node's process._rawDebug: straight to stderr, as util.format writes the arguments.
defineValue('_rawDebug', function _rawDebug(...args: unknown[]): void {
  writeString(2, ReflectApply(require('node:internal/util/inspect').format, null, args) + '\n');
});

// `process.env`: the variables as they were when the program started.
const pairs = environment();
const env: Record<string, string | undefined> = process.env;
for (let i = 0; i < pairs.length; i += 2) {
  env[pairs[i]] = pairs[i + 1];
}

// What the process is: Node's node.cc sets these before any JavaScript runs.
const args = argv();
defineValue('argv', args);
defineValue('argv0', args[0]);
defineValue('execArgv', []);
defineValue('execPath', execPath());
defineValue('pid', pid());
defineValue('ppid', ppid());
defineValue('title', 'vela');
defineValue('version', 'v26.12.1');
defineValue('versions', ObjectFreeze({ __proto__: null, node: '26.12.1', vela: velaVersion(), zlib: '1.3.1', openssl: '3.0.0' }));
defineValue('release', ObjectFreeze({ __proto__: null, name: 'node' }));
defineValue('features', ObjectFreeze({ __proto__: null, inspector: false, ipv6: true, tls: false, typescript: 'strip' }));
defineValue('config', ObjectFreeze({ __proto__: null, target_defaults: ObjectFreeze({ __proto__: null }), variables: ObjectFreeze({ __proto__: null }) }));
defineValue('uptime', function uptime_(): number {
  return uptime();
});
defineValue('memoryUsage', Object.assign(
  function memoryUsage(): { rss: number; heapTotal: number; heapUsed: number; external: number; arrayBuffers: number } {
    return { rss: 32 * 1024 * 1024, heapTotal: 16 * 1024 * 1024, heapUsed: 4 * 1024 * 1024, external: 0, arrayBuffers: 0 };
  },
  {
    rss(): number {
      return 32 * 1024 * 1024;
    },
  },
));
defineValue('cpuUsage', function cpuUsage(prev?: { user: number; system: number }): { user: number; system: number } {
  const now = Math.floor(uptime() * 1e6);
  if (prev !== undefined) {
    return { user: Math.max(0, now - (prev.user || 0)), system: Math.max(0, -(prev.system || 0)) };
  }
  return { user: now, system: 0 };
});
defineValue('getActiveResourcesInfo', function getActiveResourcesInfo(): string[] {
  return [];
});
defineValue('availableMemory', function availableMemory(): number {
  return 1024 * 1024 * 1024;
});
defineValue('constrainedMemory', function constrainedMemory(): number {
  return 0;
});
defineValue('resourceUsage', function resourceUsage(): Record<string, number> {
  return {
    userCPUTime: Math.floor(uptime() * 1e6),
    systemCPUTime: 0,
    maxRSS: 32768,
    sharedMemorySize: 0,
    unsharedDataSize: 0,
    unsharedStackSize: 0,
    minorPageFault: 0,
    majorPageFault: 0,
    swappedOut: 0,
    fsRead: 0,
    fsWrite: 0,
    ipcSent: 0,
    ipcReceived: 0,
    signalsCount: 0,
    voluntaryContextSwitches: 0,
    involuntaryContextSwitches: 0,
  };
});
// Node's deprecated `process.binding` (realm.js). Vela has no C++ bindings: only
// `constants`, which packages still read, made of the public modules' constants. Any other
// name throws what Node throws for a binding it does not have.
let constantsBinding: object | undefined;
defineValue('binding', function binding(module: unknown): object {
  module = String(module);
  if (module === 'constants') {
    return constantsBinding ??= {
      __proto__: null,
      os: require('node:os').constants,
      fs: require('node:fs').constants,
      crypto: (require('node:crypto') as { constants: object }).constants,
      zlib: (require('node:zlib') as { constants: object }).constants,
    };
  }
  throw new Error(`No such module: ${module}`);
});
defineValue('_getActiveHandles', function _getActiveHandles(): unknown[] {
  return [];
});
defineValue('_getActiveRequests', function _getActiveRequests(): unknown[] {
  return [];
});
defineValue('ref', function ref(maybeRefable: unknown): void {
  if (maybeRefable && typeof (maybeRefable as { ref?: () => void }).ref === 'function') {
    (maybeRefable as { ref: () => void }).ref();
  }
});
defineValue('unref', function unref(maybeRefable: unknown): void {
  if (maybeRefable && typeof (maybeRefable as { unref?: () => void }).unref === 'function') {
    (maybeRefable as { unref: () => void }).unref();
  }
});
let uncaughtExceptionCaptureCallback: ((err: unknown) => void) | null = null;
defineValue('setUncaughtExceptionCaptureCallback', function setUncaughtExceptionCaptureCallback(fn: ((err: unknown) => void) | null): void {
  if (fn === null) {
    uncaughtExceptionCaptureCallback = null;
    return;
  }
  if (typeof fn !== 'function') {
    const { codes } = require('node:internal/errors');
    throw new codes.ERR_INVALID_ARG_TYPE('fn', ['Function', 'null'], fn);
  }
  if (uncaughtExceptionCaptureCallback !== null) {
    const { codes } = require('node:internal/errors');
    throw new codes.ERR_UNCAUGHT_EXCEPTION_CAPTURE_ALREADY_SET();
  }
  uncaughtExceptionCaptureCallback = fn;
});
defineValue('hasUncaughtExceptionCaptureCallback', function hasUncaughtExceptionCaptureCallback(): boolean {
  return uncaughtExceptionCaptureCallback !== null;
});

// IPC channel when spawned via child_process.fork()
if (process.env.__VELA_IPC_CHANNEL === '1') {
  const IPC_PREFIX = '\x00__VELA_IPC__:';
  const serialization = process.env.__VELA_IPC_SERIALIZATION || 'json';
  let ipcConnected = true;
  let ipcReading = false;
  let ipcBuf = '';

  const startIpcRead = (): void => {
    if (ipcReading || !ipcConnected) return;
    ipcReading = true;
    const { read: fsRead } = require('node:fs') as { read: (fd: number, buf: Buffer, off: number, len: number, pos: null, cb: (err: Error | null, n: number) => void) => void };
    const buf = Buffer.allocUnsafe(4096);
    const pump = (): void => {
      if (!ipcConnected) return;
      fsRead(0, buf, 0, buf.length, null, (err, bytesRead) => {
        if (err || !bytesRead || bytesRead <= 0) {
          if (ipcConnected) {
            ipcConnected = false;
            (process as Record<string, unknown>).connected = false;
            process.emit('disconnect');
          }
          return;
        }
        ipcBuf += buf.toString('utf8', 0, bytesRead);
        let nl: number;
        while ((nl = ipcBuf.indexOf('\n')) !== -1) {
          const line = ipcBuf.slice(0, nl);
          ipcBuf = ipcBuf.slice(nl + 1);
          if (line.startsWith(IPC_PREFIX)) {
            const body = line.slice(IPC_PREFIX.length);
            if (body === 'D') {
              if (ipcConnected) {
                ipcConnected = false;
                (process as Record<string, unknown>).connected = false;
                process.emit('disconnect');
              }
              return;
            }
            if (body.startsWith('M:')) {
              try {
                const raw = Buffer.from(body.slice(2), 'base64');
                const msg = serialization === 'advanced'
                  ? (require('node:v8') as { deserialize: (b: Buffer) => unknown }).deserialize(raw)
                  : JSON.parse(raw.toString('utf8'));
                process.emit('message', msg);
              } catch {
                // ignore
              }
            }
          }
        }
        pump();
      });
    };
    pump();
  };

  defineValue('connected', true);
  defineValue('send', function send(
    message: unknown,
    sendHandle?: unknown,
    options?: unknown,
    callback?: (err: Error | null) => void,
  ): boolean {
    let cb: ((err: Error | null) => void) | undefined;
    if (typeof sendHandle === 'function') cb = sendHandle as (err: Error | null) => void;
    else if (typeof options === 'function') cb = options as (err: Error | null) => void;
    else if (typeof callback === 'function') cb = callback;
    if (!ipcConnected) {
      const err = new Error('Channel closed') as Error & { code?: string };
      err.code = 'ERR_IPC_CHANNEL_CLOSED';
      if (cb) process.nextTick(cb, err);
      return false;
    }
    try {
      const payload = serialization === 'advanced'
        ? (require('node:v8') as { serialize: (v: unknown) => Buffer }).serialize(message).toString('base64')
        : Buffer.from(JSON.stringify(message), 'utf8').toString('base64');
      writeString(1, `${IPC_PREFIX}M:${payload}\n`);
      if (cb) process.nextTick(cb, null);
      return true;
    } catch (err) {
      if (cb) process.nextTick(cb, err as Error);
      return false;
    }
  });
  defineValue('disconnect', function disconnect(): void {
    if (!ipcConnected) return;
    ipcConnected = false;
    (process as Record<string, unknown>).connected = false;
    writeString(1, `${IPC_PREFIX}D\n`);
    process.nextTick(() => process.emit('disconnect'));
  });
  process.on('newListener', (ev: unknown) => {
    if (ev === 'message' || ev === 'disconnect') {
      startIpcRead();
    }
  });
}

// `process.exitCode`, validated as Node's bootstrap does.
let exitCode: number | string | undefined;
ObjectDefineProperty(process, 'exitCode', {
  __proto__: null,
  get(): number | string | undefined {
    return exitCode;
  },
  set(code: unknown): void {
    if (code !== null && code !== undefined) {
      let value = code;
      if (typeof code === 'string' && code !== '' &&
        NumberIsNaN((value = Number(code)))) {
        value = code;
      }
      validateInteger(value, 'code');
      exitCode = value;
    } else {
      exitCode = undefined;
    }
  },
  enumerable: true,
  configurable: false,
});
process._exiting = false;

defineValue('exit', exit);
defineValue('reallyExit', reallyExit);
const hrtimeWithBigInt = hrtime as typeof hrtime & { bigint: typeof hrtimeBigInt };
hrtimeWithBigInt.bigint = hrtimeBigInt;
defineValue('hrtime', hrtimeWithBigInt);
defineValue('emitWarning', emitWarning);
process.on('warning', onWarning);

// Node's is_main_thread.js: the streams are made the first time they are asked for.
let stdout: StdioWriteStream | undefined;
let stderr: StdioWriteStream | undefined;
function defineStream(name: string, getter: () => StdioWriteStream): void {
  ObjectDefineProperty(process, name, {
    __proto__: null,
    configurable: true,
    enumerable: true,
    get: getter,
  });
}
defineStream('stdout', function getStdout(): StdioWriteStream {
  return stdout ??= new StdioWriteStream(1);
});
defineStream('stderr', function getStderr(): StdioWriteStream {
  return stderr ??= new StdioWriteStream(2);
});
let stdin: unknown;
ObjectDefineProperty(process, 'stdin', {
  __proto__: null,
  configurable: true,
  enumerable: true,
  get(): unknown {
    if (!stdin) {
      const { Readable } = require('node:stream') as { Readable: new (opts?: unknown) => EventEmitter & Record<string, unknown> };
      const s = new Readable({ read() {} });
      s.fd = 0;
      s.isTTY = false;
      s.setRawMode = () => s;
      s.ref = () => s;
      s.unref = () => s;
      stdin = s;
    }
    return stdin;
  },
});

// What Node's C++ does when the event loop runs out of work (node.cc's
// EmitProcessBeforeExit and EmitProcessExitInternal): 'beforeExit' may queue more work;
// once it has not, 'exit', and the process exits with `process.exitCode`.
function exitCodeNumber(): number {
  return +(process.exitCode || kNoFailure) | 0;
}
// Node's `ExitCode::kGenericUserError` (src/node_exit_code.h).
const kGenericUserError = 1;
internalBinding('vela_loop').setExitHooks(function emitBeforeExit(): void {
  if (process._exiting) return;
  process.emit('beforeExit', exitCodeNumber());
}, function emitExit(): number {
  if (!process._exiting) {
    process._exiting = true;
    process.emit('exit', exitCodeNumber());
  }
  return exitCodeNumber();
}, function onGlobalUncaughtException(er: unknown): number {
  // Node's process/execution.js `createOnGlobalUncaughtException`: -1 when a listener
  // handled it, else the code to exit with (C++ prints the error after 'exit').
  const type = 'uncaughtException';
  process.emit('uncaughtExceptionMonitor', er, type);
  if (uncaughtExceptionCaptureCallback !== null) {
    uncaughtExceptionCaptureCallback(er);
    return -1;
  }
  if (!process.emit('uncaughtException', er, type)) {
    try {
      if (!process._exiting) {
        process._exiting = true;
        process.exitCode = kGenericUserError;
        process.emit('exit', kGenericUserError);
      }
    } catch {
      // Nothing to be done about it at this point.
    }
    // node::errors::TriggerUncaughtException: process.exitCode if set, else 1.
    return process.exitCode === undefined ? kGenericUserError : exitCodeNumber();
  }
  return -1;
});

// Node's process/promises.js `processPromiseRejections` in throw mode: 'unhandledRejection'
// first; without a listener the prelude throws the reason.
internalBinding('vela_loop').setRejectionHook(function emitUnhandledRejection(reason: unknown, promise: unknown): boolean {
  return process.emit('unhandledRejection', reason, promise);
});

// Node's Timeout constructor warns through `process.emitWarning`.
internalBinding('vela_loop').setTimerWarning(function emitTimerWarning(message: string, type: string): void {
  process.emitWarning(message, type);
});

// `console` and `global`, as Node's bootstrap/node.js sets them up.
globalThis.global = globalThis;
// Node's exposed-wildcard.js (`exposeNamespace`), then pre_execution.js's
// `initializeGlobalConsole`, which binds it to `process.stdout` and `process.stderr`.
const globalConsole = require('node:internal/console/global').default;
ObjectDefineProperty(globalThis, 'console', {
  __proto__: null,
  value: globalConsole,
  writable: true,
  enumerable: false,
  configurable: true,
});
initializeGlobalConsole(globalConsole);

// Node's exposed-wildcard.js (`exposeInterface`): `URL` and `URLSearchParams`, and
// exposed-window-or-worker.js's `installObjectURLMethods`. (`URLPattern`, which it also
// exposes, is not ported yet.)
{
  const { URL, URLSearchParams, installObjectURLMethods } = require('node:internal/url');
  installObjectURLMethods();
  ObjectDefineProperty(globalThis, 'URL', {
    __proto__: null,
    writable: true,
    enumerable: false,
    configurable: true,
    value: URL,
  });
  ObjectDefineProperty(globalThis, 'URLSearchParams', {
    __proto__: null,
    writable: true,
    enumerable: false,
    configurable: true,
    value: URLSearchParams,
  });
}

// Node's exposed-wildcard.js: `DOMException` (`exposeLazyDOMExceptionProperty`),
// `AbortController` and `AbortSignal` (`exposeLazyInterfaces`), `Event` and
// `EventTarget` (`exposeInterface`), and `CustomEvent` (`exposeLazyInterfaces`): writable,
// configurable, not enumerable. Vela: all read from their modules the first time they are
// asked for (Node loads event_target for `Event` and `EventTarget` at startup), as
// accessors that become data properties then.
defineLazyProperties(globalThis, () => require('node:internal/per_context/domexception'), ['DOMException'], false);
defineLazyProperties(globalThis, () => require('node:internal/abort_controller'), ['AbortController', 'AbortSignal'], false);
defineLazyProperties(globalThis, () => require('node:internal/event_target'), ['Event', 'EventTarget', 'CustomEvent'], false);
defineLazyProperties(globalThis, () => require('node:internal/encoding') as object, ['TextEncoder', 'TextDecoder'], false);
defineLazyProperties(globalThis, () => require('node:internal/blob') as object, ['Blob', 'File'], false);
defineLazyProperties(
  globalThis,
  () => require('node:stream/web') as object,
  [
    'ReadableStream',
    'ReadableStreamDefaultReader',
    'ReadableStreamBYOBReader',
    'ReadableStreamDefaultController',
    'ReadableByteStreamController',
    'ReadableStreamBYOBRequest',
    'WritableStream',
    'WritableStreamDefaultWriter',
    'WritableStreamDefaultController',
    'TransformStream',
    'TransformStreamDefaultController',
    'ByteLengthQueuingStrategy',
    'CountQueuingStrategy',
    'TextEncoderStream',
    'TextDecoderStream',
    'CompressionStream',
    'DecompressionStream',
  ],
  false,
);
defineLazyProperties(globalThis, () => require('node:internal/structured_clone') as object, ['structuredClone'], false);
defineLazyProperties(
  globalThis,
  () => require('node:internal/worker/io') as object,
  ['MessageChannel', 'MessagePort', 'MessageEvent', 'BroadcastChannel'],
  false,
);
defineLazyProperties(globalThis, () => require('node:crypto') as object, ['crypto', 'CryptoKey', 'SubtleCrypto'], false);
defineLazyProperties(globalThis, () => require('node:internal/wasm') as object, ['WebAssembly'], false);
defineLazyProperties(
  globalThis,
  () => require('node:internal/fetch') as object,
  ['fetch', 'Headers', 'Request', 'Response', 'FormData'],
  false,
);

if (typeof (globalThis as Record<string, unknown>).Intl === 'undefined') {
  class NumberFormat {
    #minFrac: number;
    #maxFrac: number;
    constructor(_locales?: unknown, options?: { minimumFractionDigits?: number; maximumFractionDigits?: number }) {
      this.#minFrac = options?.minimumFractionDigits ?? 0;
      this.#maxFrac = options?.maximumFractionDigits ?? 3;
    }
    format(value: number): string {
      const n = Number(value);
      if (!Number.isFinite(n)) return String(n);
      const s = n.toFixed(this.#maxFrac);
      if (this.#maxFrac === 0 || this.#minFrac === this.#maxFrac) return s;
      const parts = s.split('.');
      let frac = parts[1] ?? '';
      while (frac.length > this.#minFrac && frac.endsWith('0')) {
        frac = frac.slice(0, -1);
      }
      return frac.length > 0 ? `${parts[0]}.${frac}` : parts[0];
    }
    resolvedOptions(): Record<string, unknown> {
      return { locale: 'en-US', minimumFractionDigits: this.#minFrac, maximumFractionDigits: this.#maxFrac };
    }
  }
  class DateTimeFormat {
    format(date?: Date | number): string {
      const d = date instanceof Date ? date : new Date(date ?? Date.now());
      return d.toISOString();
    }
    resolvedOptions(): Record<string, unknown> {
      return { locale: 'en-US', timeZone: 'UTC' };
    }
  }
  class Collator {
    compare(a: string, b: string): number {
      return a < b ? -1 : a > b ? 1 : 0;
    }
    resolvedOptions(): Record<string, unknown> {
      return { locale: 'en-US' };
    }
  }
  interface SegmentData {
    segment: string;
    index: number;
    input: string;
    isWordLike?: boolean;
  }
  function splitSegments(input: string, granularity: string): SegmentData[] {
    const out: SegmentData[] = [];
    const len = input.length;
    if (len === 0) return out;
    if (granularity === 'word') {
      let i = 0;
      while (i < len) {
        const start = i;
        const cp = input.codePointAt(i) ?? 0;
        const step = cp > 0xffff ? 2 : 1;
        const ch = input.slice(i, i + step);
        if (/[A-Za-z0-9_]/.test(ch) || cp >= 0x00c0) {
          i += step;
          while (i < len) {
            const c2 = input.codePointAt(i) ?? 0;
            const s2 = c2 > 0xffff ? 2 : 1;
            const ch2 = input.slice(i, i + s2);
            if (!(/[A-Za-z0-9_]/.test(ch2) || c2 >= 0x00c0)) break;
            i += s2;
          }
          out.push({ segment: input.slice(start, i), index: start, input, isWordLike: true });
        } else if (/\s/.test(ch)) {
          i += step;
          while (i < len && /\s/.test(input[i])) i++;
          out.push({ segment: input.slice(start, i), index: start, input, isWordLike: false });
        } else {
          i += step;
          out.push({ segment: input.slice(start, i), index: start, input, isWordLike: false });
        }
      }
      return out;
    }
    if (granularity === 'sentence') {
      let start = 0;
      for (let i = 0; i < len; i++) {
        const ch = input[i];
        if ((ch === '.' || ch === '!' || ch === '?') && (i + 1 === len || /\s/.test(input[i + 1]))) {
          let end = i + 1;
          while (end < len && /\s/.test(input[end])) end++;
          out.push({ segment: input.slice(start, end), index: start, input });
          start = end;
          i = end - 1;
        }
      }
      if (start < len) {
        out.push({ segment: input.slice(start), index: start, input });
      }
      return out;
    }
    // grapheme
    let i = 0;
    while (i < len) {
      const start = i;
      const cp = input.codePointAt(i) ?? 0;
      i += cp > 0xffff ? 2 : 1;
      while (i < len) {
        const next = input.codePointAt(i) ?? 0;
        const step = next > 0xffff ? 2 : 1;
        // Combining marks, variation selectors, skin-tone modifiers, ZWJ sequences.
        if (
          (next >= 0x0300 && next <= 0x036f) ||
          next === 0xfe0e ||
          next === 0xfe0f ||
          (next >= 0x1f3fb && next <= 0x1f3ff)
        ) {
          i += step;
        } else if (next === 0x200d && i + step < len) {
          i += step;
          const after = input.codePointAt(i) ?? 0;
          i += after > 0xffff ? 2 : 1;
        } else {
          break;
        }
      }
      out.push({ segment: input.slice(start, i), index: start, input });
    }
    return out;
  }
  class Segmenter {
    #locale: string;
    #granularity: string;
    constructor(locales?: string | string[], options?: { granularity?: string }) {
      const loc = Array.isArray(locales) ? locales[0] : locales;
      this.#locale = typeof loc === 'string' && loc.length > 0 ? loc : 'en-US';
      const g = options?.granularity ?? 'grapheme';
      if (g !== 'grapheme' && g !== 'word' && g !== 'sentence') {
        throw new RangeError(`Value ${g} out of range for Intl.Segmenter options property granularity`);
      }
      this.#granularity = g;
    }
    segment(input: string): {
      containing(index?: number): SegmentData | undefined;
      [Symbol.iterator](): IterableIterator<SegmentData>;
    } {
      const str = String(input);
      const list = splitSegments(str, this.#granularity);
      return {
        containing(index = 0): SegmentData | undefined {
          const idx = Math.trunc(Number(index));
          if (idx < 0 || idx >= str.length) return undefined;
          for (let i = 0; i < list.length; i++) {
            const item = list[i];
            if (idx >= item.index && idx < item.index + item.segment.length) {
              return item;
            }
          }
          return undefined;
        },
        [Symbol.iterator](): IterableIterator<SegmentData> {
          let pos = 0;
          const iter: IterableIterator<SegmentData> = {
            next(): IteratorResult<SegmentData> {
              if (pos < list.length) {
                return { value: list[pos++], done: false };
              }
              return { value: undefined, done: true };
            },
            [Symbol.iterator]() {
              return iter;
            },
          };
          return iter;
        },
      };
    }
    resolvedOptions(): { locale: string; granularity: string } {
      return { locale: this.#locale, granularity: this.#granularity };
    }
    static supportedLocalesOf(locales?: string | string[]): string[] {
      if (locales === undefined) return [];
      return Array.isArray(locales) ? locales.map(String) : [String(locales)];
    }
  }
  ObjectDefineProperty(globalThis, 'Intl', {
    __proto__: null,
    value: { NumberFormat, DateTimeFormat, Collator, Segmenter },
    writable: true,
    enumerable: false,
    configurable: true,
  });
}
defineLazyProperties(
  globalThis,
  () => require('node:perf_hooks') as object,
  [
    'performance',
    'Performance',
    'PerformanceEntry',
    'PerformanceMark',
    'PerformanceMeasure',
    'PerformanceObserver',
    'PerformanceObserverEntryList',
    'PerformanceResourceTiming',
  ],
  false,
);

// Node's bootstrap/node.js `setupBuffer`: `Buffer` as an accessor, "so that we have a
// deprecation path for these in ES Modules"; then exposed-window-or-worker.js's `atob`
// and `btoa`, read from node:buffer when first asked for.
{
  const { Buffer } = require('node:buffer');
  let _Buffer = Buffer;
  ObjectDefineProperty(globalThis, 'Buffer', {
    __proto__: null,
    get(): typeof Buffer {
      return _Buffer;
    },
    set(value: typeof Buffer) {
      _Buffer = value;
    },
    enumerable: false,
    configurable: true,
  });
  defineLazyProperties(globalThis, () => require('node:buffer'), ['atob', 'btoa']);
}

// Node's internal/bootstrap/realm.js: error stacks as Node writes them
// (`TypeError [ERR_X]: ...` for its own errors, `Error.prepareStackTrace` honoured).
const { setPrepareStackTraceCallback } = internalBinding('errors');
setPrepareStackTraceCallback(prepareStackTraceCallback);

// Annex B String.prototype aliases used by Node's console.table and tests.
if (typeof (String.prototype as unknown as Record<string, unknown>).trimLeft !== 'function') {
  ObjectDefineProperty(String.prototype, 'trimLeft', {
    __proto__: null,
    value: String.prototype.trimStart,
    writable: true,
    enumerable: false,
    configurable: true,
  });
}
if (typeof (String.prototype as unknown as Record<string, unknown>).trimRight !== 'function') {
  ObjectDefineProperty(String.prototype, 'trimRight', {
    __proto__: null,
    value: String.prototype.trimEnd,
    writable: true,
    enumerable: false,
    configurable: true,
  });
}

// `WeakRef` and `FinalizationRegistry`: holding targets strongly is allowed by the spec
// (when, or whether, a target is collected is not observable).
if (typeof (globalThis as Record<string, unknown>).WeakRef === 'undefined') {
  class WeakRef<T extends object> {
    #target: T;
    constructor(target: T) {
      if ((typeof target !== 'object' && typeof target !== 'function') || target === null) {
        throw new TypeError('WeakRef: invalid target');
      }
      this.#target = target;
    }
    deref(): T | undefined {
      return this.#target;
    }
    get [Symbol.toStringTag](): string {
      return 'WeakRef';
    }
  }
  class FinalizationRegistry<T> {
    constructor(cleanup: (held: T) => void) {
      if (typeof cleanup !== 'function') throw new TypeError('FinalizationRegistry: cleanup must be callable');
    }
    register(_target: object, _held: T, _token?: object): void {}
    unregister(_token: object): boolean {
      return false;
    }
    get [Symbol.toStringTag](): string {
      return 'FinalizationRegistry';
    }
  }
  for (const [name, value] of [['WeakRef', WeakRef], ['FinalizationRegistry', FinalizationRegistry]] as const) {
    ObjectDefineProperty(globalThis, name, {
      __proto__: null,
      value,
      writable: true,
      enumerable: false,
      configurable: true,
    });
  }
}

// Runtime `eval` and `Function` support backed by `vela:eval`.
ObjectDefineProperty(globalThis, '__velaResolveImport', {
  __proto__: null,
  value: resolveImport,
  configurable: true,
});
ObjectDefineProperty(globalThis, '__velaEvalCode', {
  __proto__: null,
  value: hostEvalCode,
  writable: true,
  enumerable: false,
  configurable: true,
});
ObjectDefineProperty(globalThis, 'eval', {
  __proto__: null,
  value: function globalEval(code: unknown): unknown {
    if (typeof code !== 'string') return code;
    // `eval` runs in the global scope here, not the caller's. Bundlers write
    // `eval("require")` to get the module's own `require` past their static analysis
    // (webpack's `__non_webpack_require__`, ncc's `__nccwpck_require__`); what they load
    // is an absolute path or a package, so a `require` rooted at the working directory
    // serves.
    if (code.trim() === 'require') {
      const { createRequire } = require('node:module') as {
        createRequire: (from: string) => unknown;
      };
      return createRequire(process.cwd() + '/');
    }
    return hostEvalCode(code);
  },
  writable: true,
  enumerable: false,
  configurable: true,
});

// `process.dlopen` and runtime fallback for dynamic `require()` of `.node`, `.json`, and `.js`/`.cjs` files.
defineValue('dlopen', function dlopen(mod: { exports: unknown }, filename: string): void {
  mod.exports = hostLoadAddon(filename, globalThis, 261201);
});

ObjectDefineProperty(globalThis, '__velaDynamicRequire', {
  __proto__: null,
  enumerable: false,
  configurable: true,
  writable: true,
  value: function __velaDynamicRequire(
    request: string,
    parent: { filename?: string | null; path?: string; paths?: string[] } | undefined,
    cache: Record<string, { id: string; filename: string; exports: unknown; loaded: boolean }>,
    resolveOnly = false,
  ): { value: unknown } | undefined {
    const builtin = process.getBuiltinModule(request);
    if (builtin !== undefined) return { value: resolveOnly ? request : builtin };
    const fs = require('node:fs') as {
      readFileSync: (p: string, enc: string) => string;
    };
    const pathMod = require('node:path') as {
      join: (...p: string[]) => string;
      dirname: (p: string) => string;
      extname: (p: string) => string;
    };

    const baseDir = parent?.path || (parent?.filename ? pathMod.dirname(parent.filename) : process.cwd());
    const resolved = hostResolveRequire(request, baseDir) || null;

    if (!resolved) return undefined;
    if (resolveOnly) {
      return { value: resolved };
    }
    if (cache && cache[resolved]) {
      return { value: cache[resolved].exports };
    }
    if (resolved.endsWith('.node')) {
      const exportsVal = hostLoadAddon(resolved, globalThis, 261201);
      if (cache) {
        cache[resolved] = { id: resolved, filename: resolved, exports: exportsVal, loaded: true, children: [], paths: [] };
      }
      return { value: exportsVal };
    }
    if (resolved.endsWith('.json')) {
      const exportsVal = JSON.parse(fs.readFileSync(resolved, 'utf8'));
      if (cache) {
        cache[resolved] = { id: resolved, filename: resolved, exports: exportsVal, loaded: true, children: [], paths: [] };
      }
      return { value: exportsVal };
    }
    if (
      resolved.endsWith('.js') ||
      resolved.endsWith('.cjs') ||
      resolved.endsWith('.mjs') ||
      !pathMod.extname(resolved)
    ) {
      const dirname = pathMod.dirname(resolved);
      const modPaths: string[] = [];
      let cur = dirname;
      while (true) {
        modPaths.push(pathMod.join(cur, 'node_modules'));
        const up = pathMod.dirname(cur);
        if (up === cur) break;
        cur = up;
      }
      const mod: Record<string, unknown> = {
        id: resolved,
        filename: resolved,
        path: dirname,
        exports: {},
        parent,
        loaded: false,
        children: [],
        paths: modPaths,
      };
      if (cache) {
        cache[resolved] = mod as { id: string; filename: string; exports: unknown; loaded: boolean };
      }
      const dynReq = (globalThis as Record<string, unknown>).__velaDynamicRequire as (
        req: string,
        p: unknown,
        c: Record<string, { id: string; filename: string; exports: unknown; loaded: boolean }> | undefined,
        ro: boolean,
      ) => { value: unknown } | undefined;
      const childRequire = function require(req: string): unknown {
        const builtin = process.getBuiltinModule(req);
        if (builtin !== undefined) return builtin;
        const hit = dynReq(req, mod, cache, false);
        if (hit !== undefined) return hit.value;
        const err = new Error(`Cannot find module '${req}'`) as Error & { code?: string };
        err.code = 'MODULE_NOT_FOUND';
        throw err;
      } as ((req: string) => unknown) & {
        resolve: (req: string) => string;
        cache: unknown;
        extensions: Record<string, unknown>;
      };
      childRequire.resolve = function resolve(req: string): string {
        if (process.getBuiltinModule(req) !== undefined) return req;
        const hit = dynReq(req, mod, cache, true);
        if (hit !== undefined) return hit.value as string;
        const err = new Error(`Cannot find module '${req}'`) as Error & { code?: string };
        err.code = 'MODULE_NOT_FOUND';
        throw err;
      };
      childRequire.cache = cache;
      childRequire.extensions = {};
      const loadAsEsm = (): { value: unknown } => {
        const url = 'file://' + resolved;
        // `<require-esm>.mjs` is the linker's name for this eval: it compiles the module
        // and links the same facade a static `require` does (`module.exports`, or
        // `__esModule` beside a default). The value is already what `require` returns.
        const exp = hostEvalCode(`import * as ns from ${JSON.stringify(url)}; ns;`, '<require-esm>.mjs');
        mod.exports = exp;
        mod.loaded = true;
        return { value: exp };
      };
      if (resolved.endsWith('.mjs')) {
        return loadAsEsm();
      }
      let src = fs.readFileSync(resolved, 'utf8');
      if (src.startsWith('#!')) {
        const nl = src.indexOf('\n');
        src = nl >= 0 ? src.slice(nl) : '';
      }
      const wrapped = `(function(exports, require, module, __filename, __dirname) {\n${src}\n})`;
      let fn: (
        exports: unknown,
        require: unknown,
        module: unknown,
        filename: string,
        dirname: string,
      ) => void;
      try {
        fn = hostEvalCode(wrapped, resolved) as typeof fn;
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        if (msg.includes("'import', and 'export' cannot be used outside of module code")) {
          return loadAsEsm();
        }
        throw err;
      }
      fn(mod.exports, childRequire, mod, resolved, dirname);
      mod.loaded = true;
      return { value: mod.exports };
    }
    return undefined;
  },
});
