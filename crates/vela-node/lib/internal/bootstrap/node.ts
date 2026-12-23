// What Node's lib/internal/bootstrap/node.js (and realm.js) does before a program runs,
// as far as the ported modules need it: `process` becomes an EventEmitter with what the
// host knows of the process (platform, working directory, environment, argv, stdio),
// exit and its events, warnings, and the global `console`; error stacks are Node's.
// Vela's own code, not a port: Node's file sets up far more, and the rest comes as the
// modules that need it are ported. Where Node's lines are followed, they are quoted.

import { HTTPParser as HttpParserBinding } from 'node:internal/http_parser';
import { getSourceMapsSupport, setSourceMapsEnabled } from 'node:internal/source_map/source_map_cache';
import { getOptionValue } from 'node:internal/options';
import EventEmitter from 'node:events';
import { initializeGlobalConsole } from 'node:internal/console/constructor';
import { ownEnvironment, readFrames, told } from 'node:internal/channel';
import { prepareStackTraceCallback } from 'node:internal/errors';
import { UVException } from 'node:internal/errors';
import { defineLazyProperties, isError } from 'node:internal/util';
import { hideOwnFunctions } from 'node:internal/namespace';
import { cpuUsage, exit, hrtime, hrtimeBigInt, kill, kNoFailure, memoryUsage, reallyExit, resourceUsage, threadCpuUsage } from 'node:internal/process/per_thread';
import { startListeningIfSignal, stopListeningIfSignal } from 'node:internal/process/signal';
import { StdioWriteStream } from 'node:internal/process/stdio';
import { setHost as setLoaderHost } from 'node:internal/modules/cjs/loader';
import { emitWarning, onWarning } from 'node:internal/process/warning';
import { parseFileMode, validateInteger, validateString } from 'node:internal/validators';
import { load as hostLoadAddon, version as napiVersion } from 'vela:addons';
import { compileWrapper, evalCode as hostEvalCode, evalGlobal as hostEvalGlobal, evalScript as hostEvalScript, resolveImport, resolveRequire as hostResolveRequire } from 'vela:eval';
import {
  abort as hostAbort,
  arch,
  argv,
  availableMemory as hostAvailableMemory,
  envFiles,
  evalSource,
  execArgv,
  requestGC,
  chdir as hostChdir,
  cwd,
  getegid,
  geteuid,
  getgid,
  getuid,
  isatty,
  kill as hostKill,
  umask as hostUmask,
  writeString,
  adjustKeepAlive,
  execPath,
  pid,
  platform,
  ppid,
  uptime,
  velaVersion,
  setAsyncContext,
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
ObjectDefineProperty(globalThis, SymbolToStringTag, {
  __proto__: null,
  configurable: true,
  enumerable: false,
  value: 'global',
  writable: false,
});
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
const pairs = ownEnvironment;
const env: Record<string, string | undefined> = process.env;
// Later files override earlier ones. The inherited environment wins over both.
for (const content of envFiles()) {
  const parsed = internalBinding('util').parseEnv(content);
  for (const key of primordials.ObjectKeys(parsed)) env[key] = parsed[key];
}
for (let i = 0; i < pairs.length; i += 2) {
  env[pairs[i]] = pairs[i + 1];
}
// Node's `process.env` stores every assignment as a string (`EnvSetter` in
// `src/node_env_var.cc`). The raw object above is what bootstrap itself writes.
process.env = new Proxy(env, {
  get(target, key) {
    if (typeof key === 'symbol') return Reflect.get(target, key);
    return target[String(key)];
  },
  set(target, key, value) {
    if (typeof key === 'symbol') return Reflect.set(target, key, value);
    const name = String(key);
    // Node drops an empty name and a name that starts with '=' (`MapKVStore::Set`).
    if (name.length === 0 || name.charCodeAt(0) === 61) return true;
    target[name] = String(value);
    return true;
  },
  deleteProperty(target, key) {
    if (typeof key !== 'symbol') delete target[String(key)];
    return true;
  },
  has(target, key) {
    if (typeof key === 'symbol') return Reflect.has(target, key);
    return String(key) in target;
  },
});
internalBinding('util').markIntercepted(process.env);

// What the process is: Node's node.cc sets these before any JavaScript runs.
const args = argv();
defineValue('argv', args);
defineValue('setSourceMapsEnabled', setSourceMapsEnabled);
ObjectDefineProperty(process, 'sourceMapsEnabled', {
  __proto__: null,
  get() { return getSourceMapsSupport().enabled; },
  enumerable: true,
  configurable: true,
});
if (getOptionValue('--enable-source-maps')) setSourceMapsEnabled(true);
defineValue('argv0', args[0]);
defineValue('execArgv', execArgv());
defineValue('_eval', evalSource());
defineValue('execPath', execPath());
defineValue('pid', pid());
defineValue('ppid', ppid());
defineValue('title', 'vela');
defineValue('version', 'v26.12.1');
defineValue('versions', ObjectFreeze({ __proto__: null, node: '26.12.1', modules: '147', napi: napiVersion(), vela: velaVersion(), zlib: '1.3.1', openssl: '3.0.0' }));
defineValue('release', ObjectFreeze({ __proto__: null, name: 'node' }));
defineValue('features', {
  __proto__: null,
  inspector: false,
  debug: false,
  uv: true,
  ipv6: true,
  tls_alpn: true,
  tls_sni: true,
  tls_ocsp: true,
  tls: true,
  openssl_is_boringssl: false,
  cached_builtins: false,
  require_module: false,
  dtls: false,
  quic: false,
  typescript: 'strip',
});
defineValue('config', ObjectFreeze({ __proto__: null, target_defaults: ObjectFreeze({ __proto__: null }), variables: ObjectFreeze({ __proto__: null }) }));
defineValue('uptime', function uptime_(): number {
  return uptime();
});
defineValue('memoryUsage', memoryUsage);
defineValue('cpuUsage', cpuUsage);
defineValue('threadCpuUsage', threadCpuUsage);
// Vela: only the timers so far, not the handles and requests Node also lists.
defineValue('getActiveResourcesInfo', function getActiveResourcesInfo(): string[] {
  const { 0: timeouts, 1: immediates } = internalBinding('vela_loop').activeTimers();
  const active: string[] = [];
  for (let i = 0; i < timeouts; i++) active.push('Timeout');
  for (let i = 0; i < immediates; i++) active.push('Immediate');
  return active;
});
defineValue('availableMemory', function availableMemory(): number {
  return hostAvailableMemory();
});
defineValue('constrainedMemory', function constrainedMemory(): number {
  return 0;
});
defineValue('resourceUsage', resourceUsage);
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
const uncaughtExceptionAuxiliaryCallbacks: Array<(err: unknown) => boolean | void> = [];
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
// Node's process/execution.js `addUncaughtExceptionCaptureCallback`: auxiliary
// callbacks run before 'uncaughtException' and coexist with the primary capture.
defineValue('addUncaughtExceptionCaptureCallback', function addUncaughtExceptionCaptureCallback(fn: (err: unknown) => boolean | void): void {
  if (typeof fn !== 'function') {
    const { codes } = require('node:internal/errors');
    throw new codes.ERR_INVALID_ARG_TYPE('fn', 'Function', fn);
  }
  uncaughtExceptionAuxiliaryCallbacks.push(fn);
});

// IPC channel when spawned via child_process.fork()
if (told.__VELA_IPC_CHANNEL === '1') {
  const IPC_PREFIX = '\x00__VELA_IPC__:';
  const serialization = told.__VELA_IPC_SERIALIZATION || 'json';
  let ipcConnected = true;
  let ipcReading = false;
  // Node starts the child's IPC pipe unref'd and refs it while `message` or
  // `disconnect` has a listener, so a fork child can exit after it drops them.
  let ipcRefs = 0;
  let ipcPending = false;
  let ipcReleased = false;
  const ipcKeepAlive = (): void => {
    const release = ipcPending && ipcRefs === 0;
    if (release === ipcReleased) return;
    ipcReleased = release;
    adjustKeepAlive(release ? -1 : 1);
  };
  const channelClosed = (): void => {
    if (!ipcConnected) return;
    // Node's child calls `process.disconnect()` when the parent closes the channel.
    if (process.disconnect !== undefined) process.disconnect();
  };
  const startIpcRead = (): void => {
    if (ipcReading || !ipcConnected) return;
    ipcReading = true;
    readFrames(IPC_PREFIX, () => ipcConnected, (body) => {
      if (body === 'D') {
        channelClosed();
      } else if (body.startsWith('M:')) {
        const raw = Buffer.from(body.slice(2), 'base64');
        process.emit('message', serialization === 'advanced'
          ? (require('node:v8') as { deserialize: (b: Buffer) => unknown }).deserialize(raw)
          : JSON.parse(raw.toString('utf8')));
      }
    }, channelClosed, (pending) => {
      ipcPending = pending;
      ipcKeepAlive();
    });
  };

  defineValue('connected', true);
  defineValue('send', function send(
    message: unknown,
    sendHandle?: unknown,
    options?: unknown,
    callback?: (err: Error | null) => void,
  ): boolean {
    let cb: ((err: Error | null) => void) | undefined;
    if (typeof sendHandle === 'function') {
      cb = sendHandle as (err: Error | null) => void;
      sendHandle = undefined;
      options = undefined;
    } else if (typeof options === 'function') {
      cb = options as (err: Error | null) => void;
      options = undefined;
    } else if (typeof callback === 'function') {
      cb = callback;
    }
    if (options !== undefined) {
      const { validateObject } = require('node:internal/validators') as {
        validateObject: (value: unknown, name: string) => void;
      };
      validateObject(options, 'options');
    }
    if (typeof sendHandle !== 'function' && sendHandle !== undefined && sendHandle !== null) {
      const net = require('node:net') as {
        Socket: abstract new () => object;
        Server: abstract new () => object;
      };
      const dgram = require('node:dgram') as { Socket: abstract new () => object };
      const handle = sendHandle as object;
      const name = (handle as { constructor?: { name?: string } }).constructor?.name;
      const sendable = typeof sendHandle === 'object' && (
        handle instanceof net.Socket ||
        handle instanceof net.Server ||
        handle instanceof dgram.Socket ||
        name === 'TCP' || name === 'Pipe' || name === 'UDP'
      );
      if (!sendable) {
        const { codes } = require('node:internal/errors') as {
          codes: Record<string, new () => Error>;
        };
        throw new codes.ERR_INVALID_HANDLE_TYPE();
      }
    }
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
    process.connected = false;
    writeString(1, `${IPC_PREFIX}D\n`);
    process.nextTick(() => process.emit('disconnect'));
  });
  process.on('newListener', (ev: unknown) => {
    if (ev === 'message' || ev === 'disconnect') {
      ipcRefs++;
      ipcKeepAlive();
      startIpcRead();
    }
  });
  process.on('removeListener', (ev: unknown) => {
    if ((ev === 'message' || ev === 'disconnect') && ipcRefs > 0) {
      ipcRefs--;
      ipcKeepAlive();
    }
  });
}

// Worker threads don't receive signals.
if (told.__VELA_WORKER_THREAD_ID === undefined) {
  process.on('newListener', startListeningIfSignal);
  process.on('removeListener', stopListeningIfSignal);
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
if (getOptionValue('--no-warnings') || env.NODE_NO_WARNINGS === '1') {
  defineValue('noProcessWarnings', true);
} else {
  process.on('warning', onWarning);
}
if (getOptionValue('--trace-warnings')) defineValue('traceProcessWarnings', true);
if (getOptionValue('--no-deprecation')) defineValue('noDeprecation', true);
if (getOptionValue('--trace-deprecation')) defineValue('traceDeprecation', true);
if (getOptionValue('--throw-deprecation')) defineValue('throwDeprecation', true);
const stackLimit = getOptionValue('--stack-trace-limit');
if (typeof stackLimit === 'number') Error.stackTraceLimit = stackLimit;
if (getOptionValue('--expose-gc')) {
  ObjectDefineProperty(globalThis, 'gc', {
    enumerable: true, writable: true, configurable: false,
    value: function gc(options?: { execution?: string }): void | Promise<void> {
      if (options?.execution === 'async') return Promise.resolve().then(() => requestGC());
      requestGC();
    },
  });
}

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
      if (isatty(0)) {
        const { ReadStream } = require('node:tty') as typeof import('node:tty');
        stdin = new ReadStream(0);
      } else {
        const { DescriptorReadStream } = require('node:internal/process/stdin') as typeof import('node:internal/process/stdin');
        stdin = new DescriptorReadStream(0);
      }
    }
    return stdin;
  },
});

// What Node's C++ does when the event loop runs out of work (node.cc's
// EmitProcessBeforeExit and EmitProcessExitInternal): 'beforeExit' may queue more work;
// once it has not, 'exit', and the process exits with `process.exitCode`.
function exitCodeNumber(): number {
  return +(runtimeProcess.exitCode || kNoFailure) | 0;
}
// Node's `ExitCode::kGenericUserError` (src/node_exit_code.h).
const kGenericUserError = 1;
let uncaughtOrigin = 'uncaughtException';
// Bound here so a vm script, which hides the global `process`, cannot break the
// uncaught-exception path that runs while that script is still on the stack.
const runtimeProcess = process;
function onGlobalUncaughtException(er: unknown): number {
  // The callback that threw left its async context current for the handlers below
  // (async_hooks.ts); the loop goes on from the empty one.
  try {
    return handleGlobalUncaughtException(er);
  } finally {
    setAsyncContext(undefined);
  }
}
function handleGlobalUncaughtException(er: unknown): number {
  // Node's process/execution.js `createOnGlobalUncaughtException`: -1 when a listener
  // handled it, else the code to exit with (C++ prints the error after 'exit').
  const type = uncaughtOrigin;
  uncaughtOrigin = 'uncaughtException';
  runtimeProcess.emit('uncaughtExceptionMonitor', er, type);
  if (uncaughtExceptionCaptureCallback !== null) {
    uncaughtExceptionCaptureCallback(er);
    return -1;
  }
  for (let i = uncaughtExceptionAuxiliaryCallbacks.length - 1; i >= 0; i--) {
    if (uncaughtExceptionAuxiliaryCallbacks[i](er) === true) {
      return -1;
    }
  }
  if (!runtimeProcess.emit('uncaughtException', er, type)) {
    try {
      if (!runtimeProcess._exiting) {
        runtimeProcess._exiting = true;
        runtimeProcess.exitCode = kGenericUserError;
        runtimeProcess.emit('exit', kGenericUserError);
      }
    } catch {
      // Nothing to be done about it at this point.
    }
    // node::errors::TriggerUncaughtException: process.exitCode if set, else 1.
    return runtimeProcess.exitCode === undefined ? kGenericUserError : exitCodeNumber();
  }
  return -1;
}
internalBinding('vela_loop').setExitHooks(function emitBeforeExit(): void {
  if (runtimeProcess._exiting) return;
  runtimeProcess.emit('beforeExit', exitCodeNumber());
}, function emitExit(): number {
  if (!runtimeProcess._exiting) {
    runtimeProcess._exiting = true;
    runtimeProcess.emit('exit', exitCodeNumber());
  }
  return exitCodeNumber();
}, onGlobalUncaughtException);
internalBinding('vela_loop').setReportHooks(function reportField(value: unknown): string {
  return require('node:internal/util/inspect').inspect(value, { depth: 1, customInspect: false, maxArrayLength: 10, maxStringLength: 200 });
}, function reportWhole(thrown: unknown): string | undefined {
  if (getOptionValue('--errors') !== 'node') return undefined;
  // As node::errors::PrintUncaughtException (src/node_errors.cc).
  const { inspect } = require('node:internal/util/inspect');
  const footer = `\nNode.js ${runtimeProcess.version}`;
  if (typeof thrown === 'function') return `${inspect(thrown)}\n${footer}`;
  if (typeof thrown === 'object' && thrown !== null) {
    return `${isError(thrown) ? '\n' : ''}${inspect(thrown)}\n${footer}`;
  }
  return `${typeof thrown === 'symbol' ? '' : String(thrown)}\n(Use \`node --trace-uncaught ...\` to show where the exception was thrown)\n${footer}`;
});

// Node's process/promises.js. A rejection reported as unhandled, kept until a handler
// is added so `rejectionHandled` can fire.
const reportedUnhandled: unknown[] = [];

function isErrorLike(reason: unknown): reason is Error {
  return typeof reason === 'object' && reason !== null && Object.prototype.hasOwnProperty.call(reason, 'stack');
}

function emitUnhandledRejectionWarning(reason: unknown): void {
  if (isErrorLike(reason)) {
    process.emitWarning(reason.stack ?? String(reason), 'UnhandledPromiseRejectionWarning');
  } else {
    process.emitWarning(String(reason), 'UnhandledPromiseRejectionWarning');
  }
  const warning = new Error(
    'Unhandled promise rejection. This error originated either by throwing inside of an ' +
    'async function without a catch block, or by rejecting a promise which was not handled with .catch().',
  );
  warning.name = 'UnhandledPromiseRejectionWarning';
  process.emitWarning(warning);
}

function drainHandledRejections(): void {
  const loop = internalBinding('vela_loop');
  for (let i = 0; i < reportedUnhandled.length; ) {
    const promise = reportedUnhandled[i];
    if (loop.promiseHandled(promise)) {
      reportedUnhandled.splice(i, 1);
      process.emit('rejectionHandled', promise);
    } else {
      i++;
    }
  }
}

internalBinding('errors').setTriggerUncaughtException(function reportUncaught(error: unknown, fromPromise: boolean): boolean {
  uncaughtOrigin = fromPromise ? 'unhandledRejection' : 'uncaughtException';
  return onGlobalUncaughtException(error) < 0;
});

// Node's process/promises.js `processPromiseRejections`. The default is throw:
// 'unhandledRejection' first; without a listener the prelude throws the reason.
internalBinding('vela_loop').setRejectionHook(function emitUnhandledRejection(reason: unknown, promise: unknown): boolean {
  reportedUnhandled.push(promise);
  const mode = getOptionValue('--unhandled-rejections');
  if (mode === 'none') {
    process.emit('unhandledRejection', reason, promise);
    return true;
  }
  if (mode === 'warn') {
    process.emit('unhandledRejection', reason, promise);
    emitUnhandledRejectionWarning(reason);
    return true;
  }
  if (mode === 'warn-with-error-code') {
    const handled = process.emit('unhandledRejection', reason, promise);
    if (!handled) {
      emitUnhandledRejectionWarning(reason);
      process.exitCode = 1;
    }
    return true;
  }
  if (mode === 'strict') {
    uncaughtOrigin = 'unhandledRejection';
    onGlobalUncaughtException(reason);
    process.emit('unhandledRejection', reason, promise);
    return true;
  }
  const handled = process.emit('unhandledRejection', reason, promise);
  if (!handled) uncaughtOrigin = 'unhandledRejection';
  return handled;
}, drainHandledRejections);

// Node's Timeout constructor warns through `process.emitWarning`.
internalBinding('vela_loop').setTimerWarning(function emitTimerWarning(message: string, type: string): void {
  process.emitWarning(message, type);
});

// `console` and `global`, as Node's bootstrap/node.js sets them up.
globalThis.global = globalThis;
// Install on the globals too, even when node:timers has never been loaded.
{
  const custom = primordials.SymbolFor('nodejs.util.promisify.custom');
  ObjectDefineProperty(globalThis.setTimeout, custom, {
    __proto__: null,
    enumerable: true,
    get() { return require('node:timers/promises').setTimeout; },
  });
  ObjectDefineProperty(globalThis.setImmediate, custom, {
    __proto__: null,
    enumerable: true,
    get() { return require('node:timers/promises').setImmediate; },
  });
}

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
// lazy data properties that load then.
defineLazyProperties(globalThis, () => require('node:internal/per_context/domexception'), ['DOMException', 'QuotaExceededError'], false);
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
defineLazyProperties(globalThis, () => require('node:internal/structured_clone') as object, ['structuredClone']);
defineLazyProperties(
  globalThis,
  () => require('node:internal/worker/io') as object,
  ['MessageChannel', 'MessagePort', 'BroadcastChannel'],
  false,
);
defineLazyProperties(
  globalThis,
  () => require('node:internal/events/websocket') as object,
  ['CloseEvent', 'ErrorEvent', 'MessageEvent'],
  false,
);
defineLazyProperties(globalThis, () => require('node:crypto') as object, ['Crypto', 'CryptoKey', 'SubtleCrypto'], false);
defineLazyProperties(globalThis, () => require('node:internal/wasm') as object, ['WebAssembly'], false);
defineLazyProperties(
  globalThis,
  () => require('node:internal/fetch') as object,
  ['Headers', 'Request', 'Response', 'FormData'],
  false,
);

if (typeof (globalThis as Record<string, unknown>).Intl === 'undefined') {
  // English list patterns for the bootstrap's English-only Intl fallback.
  interface ListPart { type: 'literal' | 'element'; value: string }
  class ListFormat {
    #locale: string;
    #style: string;
    #type: string;
    constructor(locales?: string | string[], options: { type?: string; style?: string } = {}) {
      const locale = primordials.ArrayIsArray(locales) ? locales[0] : locales;
      this.#locale = locale === 'en' || locale === 'en-GB' ? locale : 'en-US';
      const { type = 'conjunction', style = 'long' } = options;
      if (type !== 'conjunction' && type !== 'disjunction' && type !== 'unit') {
        throw new primordials.RangeError('Invalid list type');
      }
      if (style !== 'long' && style !== 'short' && style !== 'narrow') {
        throw new primordials.RangeError('Invalid list style');
      }
      this.#type = type;
      this.#style = style;
    }
    resolvedOptions() {
      return { locale: this.#locale, type: this.#type, style: this.#style };
    }
    formatToParts(list: Iterable<string> = []): ListPart[] {
      const values: string[] = [];
      for (const item of list) {
        if (typeof item !== 'string') throw new primordials.TypeError('List items must be strings');
        primordials.ArrayPrototypePush(values, item);
      }
      const parts: ListPart[] = [];
      const separator = this.#type === 'unit' && this.#style === 'narrow' ? ' ' : ', ';
      let last = separator;
      if (this.#type === 'disjunction' || (this.#type === 'conjunction' && this.#style !== 'narrow')) {
        const word = this.#type === 'disjunction' ? 'or' : this.#style === 'short' ? '&' : 'and';
        last = (values.length > 2 && this.#locale !== 'en-GB' ? ', ' : ' ') + word + ' ';
      }
      for (let i = 0; i < values.length; i++) {
        if (i > 0) {
          primordials.ArrayPrototypePush(parts, { type: 'literal', value: i === values.length - 1 ? last : separator });
        }
        primordials.ArrayPrototypePush(parts, { type: 'element', value: values[i] });
      }
      return parts;
    }
    format(list?: Iterable<string>): string {
      const parts = this.formatToParts(list);
      let text = '';
      for (let i = 0; i < parts.length; i++) text += parts[i].value;
      return text;
    }
    get [SymbolToStringTag]() { return 'Intl.ListFormat'; }
  }
  interface NumberOptions {
    minimumFractionDigits?: number;
    maximumFractionDigits?: number;
    useGrouping?: boolean;
    style?: string;
    currency?: string;
  }
  class NumberFormatter {
    #minFrac: number;
    #maxFrac: number;
    #group: boolean;
    #currency?: string;
    constructor(options: NumberOptions = {}) {
      if (options.style === 'currency') {
        if (options.currency === undefined) throw new primordials.TypeError('Currency code is required');
        if (!primordials.RegExpPrototypeExec(/^[a-z]{3}$/i, options.currency)) {
          throw new primordials.RangeError('Invalid currency code');
        }
        this.#currency = primordials.StringPrototypeToUpperCase(options.currency);
      }
      const digits = this.#currency === 'JPY' ? 0 : 2;
      const min = this.#currency ? digits : 0;
      this.#minFrac = options.minimumFractionDigits ?? primordials.MathMin(min, options.maximumFractionDigits ?? min);
      this.#maxFrac = options.maximumFractionDigits ?? primordials.MathMax(this.#minFrac, this.#currency ? digits : 3);
      if (this.#minFrac < 0 || this.#maxFrac > 100 || this.#minFrac > this.#maxFrac) {
        throw new primordials.RangeError('Invalid fraction digits');
      }
      this.#group = options.useGrouping !== false;
    }
    format = (value: number): string => {
      const n = primordials.Number(value);
      const sign = n < 0 || primordials.ObjectIs(n, -0) ? '-' : '';
      const code = this.#currency;
      const prefix = code === 'USD' ? '$' : code === 'EUR' ? '€' : code === 'GBP' ? '£' :
        code === 'JPY' ? '¥' : code ? code + '\u00a0' : '';
      if (!primordials.NumberIsFinite(n)) return sign + prefix + (NumberIsNaN(n) ? 'NaN' : '∞');
      const s = primordials.NumberPrototypeToFixed(primordials.MathAbs(n), this.#maxFrac);
      const parts = primordials.StringPrototypeSplit(s, '.');
      let whole = parts[0];
      if (this.#group) {
        for (let i = whole.length - 3; i > 0; i -= 3) {
          whole = primordials.StringPrototypeSlice(whole, 0, i) + ',' + primordials.StringPrototypeSlice(whole, i);
        }
      }
      let frac = parts[1] ?? '';
      while (frac.length > this.#minFrac && primordials.StringPrototypeEndsWith(frac, '0')) {
        frac = primordials.StringPrototypeSlice(frac, 0, -1);
      }
      return sign + prefix + whole + (frac.length > 0 ? '.' + frac : '');
    };
    resolvedOptions(): Record<string, unknown> {
      return { locale: 'en-US', style: this.#currency ? 'currency' : 'decimal', currency: this.#currency,
        minimumFractionDigits: this.#minFrac, maximumFractionDigits: this.#maxFrac };
    }
    get [SymbolToStringTag]() { return 'Intl.NumberFormat'; }
  }
  // ECMA-402 NumberFormat supports calls both with and without new.
  function NumberFormat(_locales?: unknown, options?: NumberOptions): NumberFormatter {
    return new NumberFormatter(options);
  }
  NumberFormat.prototype = NumberFormatter.prototype;
  ObjectDefineProperty(NumberFormatter.prototype, 'constructor', { value: NumberFormat, configurable: true, writable: true });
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
  const intl = { NumberFormat, DateTimeFormat, Collator, Segmenter, ListFormat };
  hideOwnFunctions(intl);
  ObjectDefineProperty(globalThis, 'Intl', {
    __proto__: null,
    value: intl,
    writable: true,
    enumerable: false,
    configurable: true,
  });
}
defineLazyProperties(
  globalThis,
  () => require('node:perf_hooks') as object,
  [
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

// The enumerable ones, in the order Node has them.
{
  // Node's `performance` is an accessor: enumerable, configurable, getter `get performance`
  // and setter `set performance`.
  let loaded = false;
  let current: unknown;
  const accessors = {
    get(): unknown {
      if (!loaded) {
        current = (require('node:perf_hooks') as { performance: unknown }).performance;
        loaded = true;
      }
      return current;
    },
    set(value: unknown): void {
      current = value;
      loaded = true;
    },
  };
  ObjectDefineProperty(accessors.get, 'name', { __proto__: null, value: 'get performance' });
  ObjectDefineProperty(accessors.set, 'name', { __proto__: null, value: 'set performance' });
  ObjectDefineProperty(globalThis, 'performance', {
    __proto__: null,
    get: accessors.get,
    set: accessors.set,
    enumerable: true,
    configurable: true,
  });
}
defineLazyProperties(globalThis, () => require('node:internal/fetch') as object, ['fetch']);
{
  // Node's `crypto` is an accessor: enumerable, configurable, getter `get crypto`, no setter.
  let loaded = false;
  let current: unknown;
  const getter = {
    get(): unknown {
      if (!loaded) {
        current = (require('node:crypto') as { crypto: unknown }).crypto;
        loaded = true;
      }
      return current;
    },
  }.get;
  ObjectDefineProperty(getter, 'name', { __proto__: null, value: 'get crypto' });
  ObjectDefineProperty(globalThis, 'crypto', {
    __proto__: null,
    get: getter,
    enumerable: true,
    configurable: true,
  });
}
if (getOptionValue('--experimental-global-navigator') !== false && getOptionValue('--no-experimental-global-navigator') !== true) {
  defineLazyProperties(globalThis, () => require('node:internal/navigator') as object, ['Navigator'], false);
  // Node's `navigator` is an accessor: enumerable, configurable, getter `get navigator`, no setter.
  let loaded = false;
  let current: unknown;
  const getter = {
    get(): unknown {
      if (!loaded) {
        current = (require('node:internal/navigator') as { navigator: unknown }).navigator;
        loaded = true;
      }
      return current;
    },
  }.get;
  ObjectDefineProperty(getter, 'name', { __proto__: null, value: 'get navigator' });
  ObjectDefineProperty(globalThis, 'navigator', {
    __proto__: null,
    get: getter,
    enumerable: true,
    configurable: true,
  });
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

// Captured at load. A `vm` sandbox hides this hook from `globalThis`.
const checkStringsCodeGen = (globalThis as Record<string, unknown>).__velaCheckStringsCodeGen as
  | (() => void)
  | undefined;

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
ObjectDefineProperty(globalThis, '__velaEvalScript', {
  __proto__: null,
  value: hostEvalScript,
  writable: true,
  enumerable: false,
  configurable: true,
});
ObjectDefineProperty(globalThis, '__velaEvalGlobal', {
  __proto__: null,
  value: hostEvalGlobal,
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
    if (typeof checkStringsCodeGen === 'function') checkStringsCodeGen();
    // Global code, as a classic script: sloppy unless it says "use strict", its `var`s
    // and functions are the global object's, and the result is its completion value.
    return hostEvalGlobal(code);
  },
  writable: true,
  enumerable: false,
  configurable: true,
});

evalIntrinsic.value = globalThis.eval;

// `_http_common` reads this constructor when it loads. Tests replace it on the
// binding object before that require.
(internalBinding('http_parser') as { HTTPParser: unknown }).HTTPParser = HttpParserBinding;

defineValue('dlopen', function dlopen(mod: { exports: unknown }, filename: string): void {
  mod.exports = hostLoadAddon(filename, globalThis, 261201);
});

// What the CommonJS loader asks for when `require` finds a module only at runtime.
setLoaderHost({
  builtin: (id) => process.getBuiltinModule(id),
  resolve: (request, directory) => hostResolveRequire(request, directory) || undefined,
  cwd: () => process.cwd(),
  read: (filename) => require('node:fs').readFileSync(filename, 'utf8'),
  compile: compileWrapper,
  // `<require-esm>.mjs` is the linker's name for this eval: it compiles the module and
  // links the same facade a static `require` does (`module.exports`, or `__esModule`
  // beside a default). The value is already what `require` returns.
  evaluate: (filename) => hostEvalCode(`import * as ns from ${JSON.stringify('file://' + filename)}; ns;`, '<require-esm>.mjs'),
  addon: (module, filename) => process.dlopen(module, filename),
  inspect: (value) => require('node:internal/util/inspect').inspect(value),
  env: (name) => process.env[name],
  execPath: () => process.execPath,
  resolvePath: (...segments) => require('node:path').resolve(...segments),
});

// Node's `internal/main/eval_string.js`: `-e` and `-p` see built-in modules as globals.
if (typeof process._eval === 'string') {
  const { Module, builtinModules } = require('node:module') as {
    Module: new (id: string) => { require(id: string): unknown };
    builtinModules: readonly string[];
  };
  const dummy = new Module('<eval>');
  for (let i = 0; i < builtinModules.length; i++) {
    const name = builtinModules[i];
    if (name[0] === '_' || name.includes('/') || Object.prototype.hasOwnProperty.call(globalThis, name)) {
      continue;
    }
    const setReal = (val: unknown): void => {
      delete (globalThis as Record<string, unknown>)[name];
      (globalThis as Record<string, unknown>)[name] = val;
    };
    Object.defineProperty(globalThis, name, {
      configurable: true,
      enumerable: false,
      get(): unknown {
        const lib = dummy.require(name);
        try {
          Object.defineProperty(globalThis, name, {
            configurable: true,
            enumerable: false,
            get: () => lib,
            set: setReal,
          });
        } catch {
          // The property is no longer configurable.
        }
        return lib;
      },
      set: setReal,
    });
  }
  // WebCrypto already owns `crypto`. Eval that names `crypto` means `node:crypto`.
  if (/\bcrypto\b/.test(process._eval)) {
    Object.defineProperty(globalThis, 'crypto', {
      configurable: true,
      enumerable: true,
      writable: true,
      value: require('node:crypto'),
    });
  }
}

// Node's SelectLoadMode picks `internal/main/repl` for `-i` without a script; the CLI
// says so with `--interactive`. It runs before the entry (the `-e` source, if any).
// build.rs calls this last, after the built-in table `getBuiltinModule` reads.
function startMain(): void {
  if (getOptionValue('--interactive') === true) {
    require('node:internal/main/repl');
  }
}
