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
defineLazyProperties(globalThis, () => require('node:crypto') as object, ['crypto'], false);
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
