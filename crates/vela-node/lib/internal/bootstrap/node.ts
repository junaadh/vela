// What Node's lib/internal/bootstrap/node.js (and realm.js) does before a program runs,
// as far as the ported modules need it: `process` becomes an EventEmitter with what the
// host knows of the process (platform, working directory, environment, argv, stdio),
// exit and its events, warnings, and the global `console`; error stacks are Node's.
// Vela's own code, not a port: Node's file sets up far more, and the rest comes as the
// modules that need it are ported. Where Node's lines are followed, they are quoted.

import { getSourceMapsSupport, noteCode, setSourceMapsEnabled } from 'node:internal/source_map/source_map_cache';
import { getOptionValue } from 'node:internal/options';
import { contextGC } from 'node:internal/gc';
import EventEmitter from 'node:events';
import { initializeGlobalConsole } from 'node:internal/console/constructor';
import { ownEnvironment, told, workerHooks } from 'node:internal/channel';
import { ErrorPrepareStackTrace, kEnhanceStackBeforeInspector, prepareStackTraceCallback, systemError, UVException } from 'node:internal/errors';
import { BuiltinModule } from 'node:internal/bootstrap/realm';
import { credentialSetters } from 'node:internal/bootstrap/switches/does_own_process_state';
import { defineLazyProperties, isError, loadFor } from 'node:internal/util';
import { cpuUsage, exit, hrtime, hrtimeBigInt, kill, kNoFailure, memoryUsage, reallyExit, resourceUsage, threadCpuUsage } from 'node:internal/process/per_thread';
import { startListeningIfSignal, stopListeningIfSignal } from 'node:internal/process/signal';
import { getStderr, getStdout, type StdioStream } from 'node:internal/process/stdio';
import { setHost as setLoaderHost } from 'node:internal/modules/cjs/loader';
import { emitWarning, onWarning } from 'node:internal/process/warning';
import { parseFileMode, validateInteger, validateString } from 'node:internal/validators';
import { markBootstrapComplete } from 'vela:node/performance';
import { enabled as permissionEnabled } from 'vela:node/permission';
import { isExperimentalSeaWarningNeeded, isSea } from 'vela:node/sea';
import { load as hostLoadAddon, setLibrary, version as napiVersion } from 'vela:addons';
import {
  cacheKey,
  compileFunction,
  compileScript,
  compileWrapper,
  evalCode as hostEvalCode,
  evalDirect as hostEvalDirect,
  evalFunction as hostEvalFunction,
  evalGlobal as hostEvalGlobal,
  linkVmModules,
  packageScope,
  resolveRequire as hostResolveRequire,
  runInRealm,
  runScript,
  takeNotices,
  vmModule,
} from 'vela:eval';
import {
  abort as hostAbort,
  arch,
  argv,
  availableMemory as hostAvailableMemory,
  envFiles,
  parseEnv,
  evalSource,
  execArgv,
  execve as hostExecve,
  takeDependencies,
  chdir as hostChdir,
  cwd,
  argv0,
  getegid,
  getgroups,
  geteuid,
  getgid,
  getuid,
  isatty,
  kill as hostKill,
  umask as hostUmask,
  writeString,
  execPath,
  pid,
  platform,
  ppid,
  uptime,
  setAsyncContext,
  setThreads,
  setVariable,
} from 'vela:node/process';
import { isOn as reportsOn, onProcessTimeout, snapshotNearHeapLimit, versions as hostVersions } from 'vela:node/report';

const {
  ArrayIsArray,
  BigIntPrototypeValueOf,
  FunctionPrototypeCall,
  NumberIsNaN,
  NumberParseInt,
  NumberPrototypeValueOf,
  ObjectCreate,
  ObjectDefineProperty,
  ObjectFreeze,
  ObjectGetOwnPropertyDescriptor,
  ObjectPrototype,
  ObjectSetPrototypeOf,
  ReflectApply,
  StringPrototypeIncludes,
  StringPrototypeTrim,
  SymbolFor,
  SymbolToStringTag,
  TypeError,
  Error,
  JSONStringify,
  Number,
  ReferenceError,
  ReflectDeleteProperty,
  ReflectGet,
  ReflectGetOwnPropertyDescriptor,
  ReflectHas,
  ReflectOwnKeys,
  ReflectSet,
  RegExpPrototype,
  String,
} = primordials;
// Not among Vela's primordials: kept as it was when the library loaded.
const Proxy = globalThis.Proxy;
// Not among Vela's primordials: kept as it was when the library loaded.
const Atomics = globalThis.Atomics;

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
// `process.constructor`, whose name also shows in errors about `#<process>`.
const Process = function process(): void {};
Process.prototype = processPrototype;
ObjectDefineProperty(processPrototype, 'constructor', {
  __proto__: null,
  value: Process,
  writable: true,
  enumerable: false,
  configurable: true,
});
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

ObjectDefineProperty(process, 'moduleLoadList', {
  __proto__: null,
  value: internalBinding('builtins').moduleLoadList,
  configurable: true,
  enumerable: true,
  writable: false,
});
defineValue('platform', platform());
defineValue('arch', arch());
// Node's does_own_process_state.js: the working directory, cached until `chdir`.
let cachedCwd = '';
defineValue('cwd', function wrappedCwd(): string {
  if (cachedCwd === '') {
    const ctx: { errno?: number; code?: string; message?: string; syscall?: string } = {};
    const directory = cwd(ctx);
    if (directory === undefined) {
      // As Node's C++ words it (src/node_process_methods.cc).
      const removed = ctx.code === 'ENOENT' ? ', the current working directory was likely removed without changing the working directory' : '';
      throw new UVException({ errno: ctx.errno!, code: ctx.code, message: `process.cwd failed with error ${ctx.message}${removed}`, syscall: 'uv_cwd' });
    }
    cachedCwd = directory;
  }
  return cachedCwd;
});
defineValue('chdir', function wrappedChdir(directory: string): void {
  validateString(directory, 'directory');
  const err = hostChdir(directory);
  if (err !== 0) {
    // Node's C++ throws UVException(err, "chdir", nullptr, cwd, directory).
    throw new UVException({ errno: err, syscall: 'chdir', path: cwd({}), dest: directory });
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
// A method, as no built-in function of Node's can be constructed.
defineValue('abort', { abort(): never {
  return hostAbort();
} }.abort);
defineValue('initgroups', credentialSetters.initgroups);
defineValue('setgroups', credentialSetters.setgroups);
defineValue('setegid', credentialSetters.setegid);
defineValue('seteuid', credentialSetters.seteuid);
defineValue('setgid', credentialSetters.setgid);
defineValue('setuid', credentialSetters.setuid);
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
defineValue('getgroups', function getgroups_(): number[] {
  return getgroups();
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
// The inherited environment wins over the files of `--env-file`.
const filed = envFiles();
for (let i = 0; i < filed.length; i += 2) env[filed[i]] = filed[i + 1];
declare function __vela_native(name: 'setZone', zone: string | undefined): void;

const filedZone = env.TZ;
delete env.TZ;
for (let i = 0; i < pairs.length; i += 2) {
  env[pairs[i]] = pairs[i + 1];
}
if (filedZone !== undefined && env.TZ === undefined) {
  env.TZ = filedZone;
  __vela_native('setZone', filedZone);
}
// What the main thread's `process.env` is told is in the process's environment too, as in Node,
// where an addon reads it. A worker's is a copy.
const realEnv = env.__VELA_WORKER_THREAD_ID === undefined;
if (realEnv) for (let i = 0; i < filed.length; i += 2) setVariable(filed[i], env[filed[i]]);
// As node.cc's errors are: the code is a property like any other.
function badVariable(message: string): Error {
  const error: Error & { code?: string } = new TypeError(message);
  error.code = 'ERR_INVALID_OBJECT_DEFINE_PROPERTY';
  return error;
}

/** DEP0104 is told once, with `--pending-deprecation`. */
let toldEnvType = false;
/** `--trace-env`: asked once the options are there, then for every access. */
let tracesEnv: boolean | undefined;
function traceEnv(access: string, key?: string | symbol): void {
  if (typeof key === 'symbol') return;
  if (tracesEnv === undefined) {
    // Reading the options reads `process.env` in turn.
    tracesEnv = false;
    tracesEnv = getOptionValue('--trace-env') === true;
  }
  if (tracesEnv) writeString(2, `[--trace-env] ${access}${key === undefined ? '' : ` "${key}"`}\n`);
}
// Node's `process.env` stores every assignment as a string (`EnvSetter` in
// `src/node_env_var.cc`). The raw object above is what bootstrap itself writes.
process.env = new Proxy(env, {
  get(target, key) {
    if (typeof key === 'symbol') return ReflectGet(target, key);
    if (tracesEnv !== false) traceEnv('get', key);
    return target[String(key)];
  },
  set(target, key, value) {
    if (typeof key === 'symbol') throw new TypeError('Cannot convert a Symbol value to a string');
    const name = String(key);
    // Node drops an empty name and a name that starts with '=' (`MapKVStore::Set`).
    if (name.length === 0 || name.charCodeAt(0) === 61) return true;
    const kind = typeof value;
    if (kind !== 'string' && kind !== 'number' && kind !== 'boolean' &&
        !toldEnvType && getOptionValue('--pending-deprecation')) {
      toldEnvType = true;
      emitWarning(
        'Assigning any value other than a string, number, or boolean to a ' +
        'process.env property is deprecated. Please make sure to convert the value ' +
        'to a string before setting process.env with it.',
        'DeprecationWarning', 'DEP0104');
    }
    // A template, so that a symbol throws.
    const text = `${value}`;
    target[name] = text;
    if (realEnv) setVariable(name, text);
    if (tracesEnv !== false) traceEnv('set', name);
    // Dates follow it at once.
    if (name === 'TZ') __vela_native('setZone', text);
    // libuv reads it when it makes its threads, for the first work they get.
    if (name === 'UV_THREADPOOL_SIZE') setThreads(text);
    return true;
  },
  defineProperty(target, key, descriptor) {
    if ('get' in descriptor || 'set' in descriptor) {
      throw badVariable("'process.env' does not accept an accessor(getter/setter) descriptor");
    }
    if (!('value' in descriptor) || !descriptor.configurable || !descriptor.writable || !descriptor.enumerable) {
      throw badVariable("'process.env' only accepts a configurable, writable, and enumerable data descriptor");
    }
    return ReflectSet(process.env, key, descriptor.value);
  },
  deleteProperty(target, key) {
    if (typeof key !== 'symbol') {
      delete target[String(key)];
      if (realEnv) setVariable(key, undefined);
    }
    if (tracesEnv !== false) traceEnv('delete', key);
    if (key === 'TZ') __vela_native('setZone', undefined);
    if (key === 'UV_THREADPOOL_SIZE') setThreads(undefined);
    return true;
  },
  preventExtensions() {
    return false;
  },
  has(target, key) {
    if (typeof key === 'symbol') return ReflectHas(target, key);
    if (tracesEnv !== false) traceEnv('query', key);
    return String(key) in target;
  },
  getOwnPropertyDescriptor(target, key) {
    if (tracesEnv !== false) traceEnv('query', key);
    return ReflectGetOwnPropertyDescriptor(target, key);
  },
  ownKeys(target) {
    if (tracesEnv !== false) traceEnv('enumerate environment variables');
    return ReflectOwnKeys(target);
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
const snapshots = getOptionValue('--heapsnapshot-near-heap-limit') as number;
if (snapshots > 0) snapshotNearHeapLimit(snapshots, false);
defineValue('argv0', argv0());
defineValue('execArgv', execArgv());
defineValue('_eval', evalSource());
defineValue('execPath', execPath());
// A worker is a thread of the program.
defineValue('pid', Number(told.__VELA_PID ?? pid()));
defineValue('ppid', Number(told.__VELA_PPID ?? ppid()));
defineValue('title', (getOptionValue('--title') as string) || 'vela');
/** As C++'s `READONLY_PROPERTY`. */
function defineReadonly(target: object, name: string, value: unknown): void {
  ObjectDefineProperty(target, name, { __proto__: null, value, writable: false, enumerable: true, configurable: true });
}
defineReadonly(process, 'version', 'v26.12.1');
const versions = {};
{
  const pairs = hostVersions(napiVersion());
  for (let i = 0; i < pairs.length; i += 2) defineReadonly(versions, pairs[i], pairs[i + 1]);
}
defineReadonly(process, 'versions', versions);
const release = {};
defineReadonly(release, 'name', 'node');
defineReadonly(process, 'release', release);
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
  require_module: getOptionValue('--require-module') as boolean,
  dtls: false,
  quic: false,
  typescript: getOptionValue('--no-strip-types') === true || getOptionValue('--no-experimental-strip-types') === true ? false : 'strip',
});
defineValue('config', ObjectFreeze({ __proto__: null, target_defaults: ObjectFreeze({ __proto__: null }), variables: ObjectFreeze({ __proto__: null }) }));
defineValue('uptime', function uptime_(): number {
  return uptime();
});
defineValue('memoryUsage', memoryUsage);
defineValue('cpuUsage', cpuUsage);
defineValue('threadCpuUsage', threadCpuUsage);
/** The requests under way: of files so far. */
function requestsUnderWay(): object[] {
  const { activeRequests } = require('vela:node/fs_binding') as typeof import('vela:node/fs_binding');
  const requests: object[] = [];
  for (const request of activeRequests) requests.push(request);
  return requests;
}
// Vela: the requests of files and the timers, not the handles Node also lists.
defineValue('getActiveResourcesInfo', function getActiveResourcesInfo(): string[] {
  const { 0: timeouts, 1: immediates } = internalBinding('vela_loop').activeTimers();
  const active: string[] = [];
  const requests = requestsUnderWay();
  const { FSReqPromise } = require('vela:node/fs_binding') as typeof import('vela:node/fs_binding');
  for (let i = 0; i < requests.length; i++) {
    // Vela reads and writes a whole file in one request of its own class: Node's are callbacks.
    active.push(requests[i] instanceof FSReqPromise ? 'FSReqPromise' : 'FSReqCallback');
  }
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
// What a global that is an accessor loads, under its name, so that a program that never reads it
// is without all that (crates/vela-ir/src/reach.rs).
const globalLoads = { __proto__: null } as unknown as Record<string, () => unknown>;
function defineGlobalLoad(name: string, load: () => unknown): void {
  globalLoads[name] = load;
}

// What a program runs besides its main file, by how it starts: each under the name that what finds
// the functions a program can run knows it by (crates/vela-ir/src/reach.rs). One that cannot
// happen is left out with all it loads, so what only one start needs is loaded there.
const starts: Record<string, () => void> = { __proto__: null } as unknown as Record<string, () => void>;
function defineStart(name: string, run: () => void): void {
  starts[name] = run;
}

// Node's deprecated `process.binding` (realm.js). Vela has no C++ bindings: only
// `constants`, which packages still read, made of the public modules' constants. Any other
// name throws what Node throws for a binding it does not have.
let constantsBinding: object | undefined;
defineGlobalLoad('binding', () => ({
  __proto__: null,
  os: require('node:os').constants,
  fs: require('node:fs').constants,
  crypto: (require('node:crypto') as { constants: object }).constants,
  zlib: (require('node:zlib') as { constants: object }).constants,
}));
defineValue('binding', function binding(module: unknown): object {
  module = String(module);
  if (module === 'constants') {
    return constantsBinding ??= globalLoads.binding() as object;
  }
  throw new Error(`No such module: ${module}`);
});
defineValue('_getActiveHandles', function _getActiveHandles(): unknown[] {
  return [];
});
defineValue('_getActiveRequests', function _getActiveRequests(): unknown[] {
  return requestsUnderWay();
});
type Refable = Partial<Record<string | symbol, unknown>> | null | undefined;
defineValue('ref', function ref(maybeRefable: Refable): void {
  const fn = maybeRefable?.[SymbolFor('nodejs.ref')] || maybeRefable?.ref;
  if (typeof fn === 'function') FunctionPrototypeCall(fn, maybeRefable);
});
defineValue('unref', function unref(maybeRefable: Refable): void {
  const fn = maybeRefable?.[SymbolFor('nodejs.unref')] || maybeRefable?.unref;
  if (typeof fn === 'function') FunctionPrototypeCall(fn, maybeRefable);
});

// Node's process.loadEnvFile (node_dotenv.cc): a variable already set stays.
defineValue('loadEnvFile', function loadEnvFile(path: unknown = undefined): void {
  const { getValidatedPath } = require('node:internal/fs/utils') as typeof import('node:internal/fs/utils');
  const file = path != null ? getValidatedPath(path as string) : '.env';
  const fs = require('node:fs') as typeof import('node:fs');
  const parsed = parseEnv(fs.readFileSync(file, 'utf8') as string);
  for (let i = 0; i < parsed.length; i += 2) {
    if (!(parsed[i] in env)) env[parsed[i]] = parsed[i + 1];
  }
});

// Node's process.execve (per_thread.js): the program is replaced, or this throws.
let toldExecve = false;
defineValue('execve', function execve(execPath: unknown, args: unknown = [], environment: unknown = process.env): void {
  if (!toldExecve) {
    toldExecve = true;
    emitWarning('process.execve is an experimental feature and might change at any time', 'ExperimentalWarning');
  }
  const { codes } = require('node:internal/errors');
  const validators: typeof import('node:internal/validators') = require('node:internal/validators');
  if (told.__VELA_WORKER_THREAD_ID !== undefined) throw new codes.ERR_WORKER_UNSUPPORTED_OPERATION('Calling process.execve');

  validateString(execPath, 'execPath');
  validators.validateArray(args, 'args');
  const given = args as unknown[];
  for (let i = 0; i < given.length; i++) {
    const arg = given[i];
    if (typeof arg !== 'string' || arg.includes('\0')) {
      throw new codes.ERR_INVALID_ARG_VALUE(`args[${i}]`, arg, 'must be a string without null bytes');
    }
  }

  const pairs: string[] = [];
  validators.validateObject(environment, 'env');
  const entries = primordials.ObjectEntries(environment as Record<string, unknown>);
  for (let i = 0; i < entries.length; i++) {
    const { 0: key, 1: value } = entries[i];
    if (typeof value !== 'string' || key.includes('\0') || value.includes('\0')) {
      throw new codes.ERR_INVALID_ARG_VALUE('env', environment, 'must be an object with string keys and values without null bytes');
    }
    pairs.push(key, value);
  }

  // Only the failure comes back.
  const { 0: errno, 1: text } = hostExecve(execPath as string, given as string[], pairs);
  throw systemError(errno, text, 'execve', execPath as string);
});

// Node's process/pre_execution.js `initializeReport`: loaded at the first read.
ObjectDefineProperty(process, 'report', {
  __proto__: null,
  enumerable: true,
  configurable: true,
  get(): unknown {
    return (require('node:internal/process/report') as typeof import('node:internal/process/report')).report;
  },
});

// Made at the first read, as most programs read neither.
let finalization: unknown;
ObjectDefineProperty(process, 'finalization', {
  __proto__: null,
  configurable: true,
  enumerable: true,
  get(): unknown {
    return finalization ??= (require('node:internal/process/finalization') as typeof import('node:internal/process/finalization')).createFinalization();
  },
  set(value: unknown) {
    finalization = value;
  },
});
let allowedFlags: unknown;
ObjectDefineProperty(process, 'allowedNodeEnvironmentFlags', {
  __proto__: null,
  configurable: true,
  enumerable: true,
  get(): unknown {
    return allowedFlags ??= (require('node:internal/process/env_flags') as typeof import('node:internal/process/env_flags')).buildAllowedFlags();
  },
  set(value: unknown) {
    allowedFlags = value;
  },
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

// The programs this one starts are not to be `vela` because it is.
if (env.VELA_BE_VELA && told.__VELA_WORKER_THREAD_ID === undefined) delete process.env.VELA_BE_VELA;

// Node's process/pre_execution.js `setupChildProcessIpcChannel`.
defineStart('channel', () => {
  const fd = NumberParseInt(env.NODE_CHANNEL_FD!, 10);
  // Make sure it's not accidentally inherited by child processes.
  delete process.env.NODE_CHANNEL_FD;

  const serializationMode = process.env.NODE_CHANNEL_SERIALIZATION_MODE === 'advanced' ? 'advanced' : 'json';
  delete process.env.NODE_CHANNEL_SERIALIZATION_MODE;

  (require('node:child_process') as typeof import('node:child_process'))._forkChild(fd, serializationMode);
});
// The variables are read behind the proxy, which every start would pay for.
if (env.NODE_CHANNEL_FD && told.__VELA_WORKER_THREAD_ID === undefined) starts.channel();

// Node's process/pre_execution.js `initializeClusterIPC`.
defineStart('clusterWorker', () => {
  (require('node:cluster') as typeof import('node:cluster'))._setupWorker!();
  // Make sure it's not accidentally inherited by child processes.
  delete process.env.NODE_UNIQUE_ID;
});
if (env.NODE_UNIQUE_ID && process.argv[1] && told.__VELA_WORKER_THREAD_ID === undefined) starts.clusterWorker();

/** `--report-on-signal`, and below `--report-uncaught-exception`, as the host numbers them (`SWITCHES` in src/report.rs). */
const kReportsOnSignal = 4;
// Worker threads don't receive signals.
if (told.__VELA_WORKER_THREAD_ID === undefined) {
  if (getOptionValue('--process-timeout') !== '') {
    onProcessTimeout(() => [
      (require('node:internal/worker/io') as typeof import('node:internal/worker/io')).holdingPorts(),
      (require('vela:node/fs_event_wrap') as typeof import('vela:node/fs_event_wrap')).watchedFiles(),
    ]);
  }
  process.on('newListener', startListeningIfSignal);
  process.on('removeListener', stopListeningIfSignal);
  // `initializeReportSignalHandlers`.
  if (reportsOn(kReportsOnSignal)) {
    (require('node:internal/process/report') as typeof import('node:internal/process/report')).addSignalHandler();
  }
  // `initializeHeapSnapshotSignalHandlers`.
  const snapshotSignal = getOptionValue('--heapsnapshot-signal') as string;
  if (snapshotSignal) {
    const { writeOnSignal } = require('node:internal/heap_utils') as typeof import('node:internal/heap_utils');
    writeOnSignal(snapshotSignal, getOptionValue('--diagnostic-dir') as string);
  }
} else {
  // Node's does_not_own_process_state.js and worker_thread_only.js.
  const unsupported = (name: string): Error => {
    const { codes } = require('node:internal/errors');
    return new codes.ERR_WORKER_UNSUPPORTED_OPERATION(name);
  };
  const names = ['abort', 'chdir', 'setuid', 'seteuid', 'setgid', 'setegid', 'setgroups', 'initgroups'];
  // As a program with an IPC channel has these, and a worker of one cannot use it.
  const inherited = !!env.NODE_CHANNEL_FD;
  if (inherited) names.push('send', 'disconnect');
  for (let i = 0; i < names.length; i++) {
    const name = names[i];
    const unavailableInWorker = (): never => {
      throw unsupported(`process.${name}()`);
    };
    ObjectDefineProperty(unavailableInWorker, 'disabled', { __proto__: null, value: true } as PropertyDescriptor);
    defineValue(name, unavailableInWorker);
  }
  const getters = ['channel', 'connected'];
  for (let i = 0; inherited && i < getters.length; i++) {
    const name = getters[i];
    ObjectDefineProperty(process, name, {
      __proto__: null,
      configurable: true,
      get(): never {
        throw unsupported(`process.${name}`);
      },
    } as PropertyDescriptor);
  }
  const readUmask = process.umask;
  defineValue('umask', function umask(mask?: unknown): number {
    if (mask !== undefined) throw unsupported('Setting process.umask()');
    return readUmask();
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
// Node's `--disable-proto` (src/api/environment.cc): the accessor goes, or throws.
const disabledProto = getOptionValue('--disable-proto') as string;
if (disabledProto === 'delete') {
  delete (ObjectPrototype as { __proto__?: unknown }).__proto__;
} else if (disabledProto === 'throw') {
  const refuse = function (): never {
    const error = new Error('Accessing Object.prototype.__proto__ has been disallowed with --disable-proto=throw') as Error & { code?: string };
    error.code = 'ERR_PROTO_ACCESS';
    throw error;
  };
  ObjectDefineProperty(ObjectPrototype, '__proto__', {
    __proto__: null,
    get: refuse,
    set: refuse,
    enumerable: false,
    configurable: true,
  });
} else if (disabledProto !== '') {
  process._rawDebug(`${process.execPath}: invalid mode passed to --disable-proto`);
  process.exit(12);
}
if (getOptionValue('--expose-gc')) {
  ObjectDefineProperty(globalThis, 'gc', { enumerable: true, writable: true, configurable: false, value: contextGC() });
}

// Node's is_main_thread.js (`internal/process/stdio` makes the streams).
function defineStream(name: string, getter: () => StdioStream): void {
  ObjectDefineProperty(process, name, {
    __proto__: null,
    configurable: true,
    enumerable: true,
    get: getter,
  });
}
defineStream('stdout', getStdout);
defineStream('stderr', getStderr);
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
      (stdin as { fd?: number }).fd = 0;
    }
    return stdin;
  },
});

defineValue('openStdin', function() {
  process.stdin.resume();
  return process.stdin;
});

// What Node's C++ does when the event loop runs out of work (node.cc's
// EmitProcessBeforeExit and EmitProcessExitInternal): 'beforeExit' may queue more work;
// once it has not, 'exit', and the process exits with `process.exitCode`.
function exitCodeNumber(): number {
  return +(runtimeProcess.exitCode || kNoFailure) | 0;
}
// Node's `ExitCode::kGenericUserError` (src/node_exit_code.h).
const kGenericUserError = 1;
const kInvalidFatalExceptionMonkeyPatching = 6;
let uncaughtOrigin = 'uncaughtException';
// Bound here so a vm script, which hides the global `process`, cannot break the
// uncaught-exception path that runs while that script is still on the stack.
const runtimeProcess = process;
function onGlobalUncaughtException(er: unknown): number {
  // The callback that threw left its async context and ids current for the handlers below
  // (async_hooks.ts); the loop goes on from the empty ones.
  try {
    const code = handleGlobalUncaughtException(er);
    if (code < 0) {
      // Make sure any ticks get processed by ensuring that the next Immediate cycle isn't empty.
      (require('node:timers') as { setImmediate(callback: () => void): unknown }).setImmediate(function noop() {});
      internalBinding('vela_loop').uncaughtHandled();
    } else if (workerHooks.reportError !== undefined) {
      // A worker sends the error to its parent, which reports it, and prints nothing.
      workerHooks.reportError(er);
      reallyExit(code);
    }
    return code;
  } catch (error) {
    if (abortsOnUncaught()) abortOnUncaught(error);
    if (workerHooks.reportError !== undefined) {
      workerHooks.reportError(error);
      reallyExit(kGenericUserError);
    }
    throw error;
  } finally {
    setAsyncContext(undefined);
  }
}
/** Never a worker, whose parent hears of the error. */
function abortsOnUncaught(): boolean {
  return workerHooks.reportError === undefined && getOptionValue('--abort-on-uncaught-exception') === true;
}
function abortOnUncaught(er: unknown): never {
  runtimeProcess._rawDebug(`Uncaught ${isError(er) ? er.stack : String(er)}`);
  return hostAbort();
}
function handleGlobalUncaughtException(er: unknown): number {
  // Node's process/execution.js `createOnGlobalUncaughtException`: -1 when a listener
  // handled it, else the code to exit with (C++ prints the error after 'exit').
  const type = uncaughtOrigin;
  uncaughtOrigin = 'uncaughtException';
  // V8 aborts at the throw when nothing would capture it.
  if (uncaughtExceptionCaptureCallback === null && abortsOnUncaught()) abortOnUncaught(er);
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
function explainFailure(error: unknown, url: string, awaits: boolean): void {
  if (!(error instanceof ReferenceError)) return;
  (require('node:internal/modules/esm/module_job') as typeof import('node:internal/modules/esm/module_job')).explainCommonJSGlobalLikeNotDefinedError(error, url, awaits);
}
internalBinding('vela_loop').setExplainFailure(explainFailure);
let exitEmitted = false;
internalBinding('vela_loop').setExitHooks(function emitBeforeExit(): void {
  runtimeProcess.emit('beforeExit', exitCodeNumber());
}, function emitExit(unsettled: boolean): number {
  // Once, though `process.exit()` was called and a handler took what its listeners threw. The
  // loop asks again when that happened here.
  if (!exitEmitted) {
    exitEmitted = true;
    runtimeProcess._exiting = true;
    // Node's handleProcessExit (lib/internal/modules/run_main.js).
    if (unsettled) runtimeProcess.exitCode ??= 13;
    runtimeProcess.emit('exit', exitCodeNumber());
  }
  return exitCodeNumber();
}, function triggerUncaughtException(er: unknown, entry: string | undefined): number {
  if (entry !== undefined && (entry !== '' || mainImported)) {
    // Node's main ES module fails as the promise of its import.
    explainFailure(er, entry, false);
    uncaughtOrigin = 'unhandledRejection';
  }
  // As node::errors::TriggerUncaughtException: the program may have put its own on process.
  const fatal: unknown = ReflectGet(runtimeProcess, '_fatalException');
  if (fatal === _fatalException) return onGlobalUncaughtException(er);
  if (typeof fatal !== 'function') {
    // A worker's parent hears of the code only.
    if (workerHooks.reportError !== undefined) reallyExit(kInvalidFatalExceptionMonkeyPatching);
    return kInvalidFatalExceptionMonkeyPatching;
  }
  const fromPromise = uncaughtOrigin === 'unhandledRejection';
  uncaughtOrigin = 'uncaughtException';
  if (FunctionPrototypeCall(fatal, runtimeProcess, er, fromPromise) !== false) return -1;
  return runtimeProcess.exitCode === undefined ? kGenericUserError : exitCodeNumber();
});
function _fatalException(error: unknown, fromPromise?: boolean): boolean {
  uncaughtOrigin = fromPromise ? 'unhandledRejection' : 'uncaughtException';
  return onGlobalUncaughtException(error) < 0;
}
defineValue('_fatalException', _fatalException);
const kReportsUncaught = 5;
internalBinding('vela_loop').setReportHooks(function reportField(value: unknown): string {
  return require('node:internal/util/inspect').inspect(value, { depth: 1, customInspect: false, maxArrayLength: 10, maxStringLength: 200 });
}, function reportWhole(thrown: unknown): string | undefined {
  // Node writes the diagnostic report once it has printed the error.
  let written = '';
  if (reportsOn(kReportsUncaught)) {
    written = (require('node:internal/process/report') as typeof import('node:internal/process/report')).reportUncaught(thrown);
  }
  if (getOptionValue('--errors') !== 'node') {
    if (written !== '') writeString(2, written);
    return undefined;
  }
  // As node::errors::PrintUncaughtException (src/node_errors.cc).
  const { inspect } = require('node:internal/util/inspect');
  const footer = `${written}\nNode.js ${runtimeProcess.version}`;
  if (typeof thrown === 'function') return `${inspect(thrown)}\n${footer}`;
  if (typeof thrown === 'object' && thrown !== null) {
    // Node's fatalExceptionStackEnhancers.beforeInspector (lib/internal/errors.js).
    const error: { stack?: unknown; [kEnhanceStackBeforeInspector]?: () => string } = thrown;
    if (typeof error[kEnhanceStackBeforeInspector] === 'function') {
      try {
        error.stack = error[kEnhanceStackBeforeInspector]();
      } catch {
        // The report goes without where the event was emitted.
      }
    }
    const awaits: unknown = ReflectGet(thrown, 'topLevelAwaitLocations');
    // A stack that already begins with its source line has no other put above it: the NUL says
    // so to what prints it (`as_node` in crates/vela/src/diagnostic.rs).
    const { decorated_private_symbol } = internalBinding('util').privateSymbols;
    if ((thrown as { [key: symbol]: unknown })[decorated_private_symbol] === true) {
      return `\0${inspect(thrown)}\n${footer}`;
    }
    const before = ArrayIsArray(awaits) && getOptionValue('--experimental-print-required-tla') === true ?
      (require('node:internal/modules/esm/module_job') as typeof import('node:internal/modules/esm/module_job')).showTopLevelAwaits(awaits) :
      isError(thrown) ? '\n' : '';
    return `${before}${inspect(thrown)}\n${footer}`;
  }
  return `${typeof thrown === 'symbol' ? '' : String(thrown)}\n(Use \`node --trace-uncaught ...\` to show where the exception was thrown)\n${footer}`;
});

// Node's process/promises.js. A rejection reported as unhandled, kept until a handler
// is added so `rejectionHandled` can fire.
const reportedUnhandled: unknown[] = [];

function isErrorLike(reason: unknown): reason is Error {
  return typeof reason === 'object' && reason !== null && ObjectPrototype.hasOwnProperty.call(reason, 'stack');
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
// exposed-window-or-worker.js's `installObjectURLMethods`.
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
if (getOptionValue('--experimental-web-worker')) {
  defineLazyProperties(globalThis, () => require('node:internal/webworker') as object, ['Worker'], false);
}
// As Node's exposed-window-or-worker.js: each web stream global from the module that has it.
defineLazyProperties(
  globalThis,
  () => require('node:internal/webstreams/readablestream') as object,
  ['ReadableStream', 'ReadableStreamDefaultReader', 'ReadableStreamBYOBReader', 'ReadableStreamBYOBRequest', 'ReadableByteStreamController', 'ReadableStreamDefaultController'],
  false,
);
defineLazyProperties(
  globalThis,
  () => require('node:internal/webstreams/transformstream') as object,
  ['TransformStream', 'TransformStreamDefaultController'],
  false,
);
defineLazyProperties(
  globalThis,
  () => require('node:internal/webstreams/writablestream') as object,
  ['WritableStream', 'WritableStreamDefaultWriter', 'WritableStreamDefaultController'],
  false,
);
defineLazyProperties(
  globalThis,
  () => require('node:internal/webstreams/queuingstrategies') as object,
  ['ByteLengthQueuingStrategy', 'CountQueuingStrategy'],
  false,
);
defineLazyProperties(
  globalThis,
  () => require('node:internal/webstreams/encoding') as object,
  ['TextEncoderStream', 'TextDecoderStream'],
  false,
);
defineLazyProperties(
  globalThis,
  () => require('node:internal/webstreams/compression') as object,
  ['CompressionStream', 'DecompressionStream'],
  false,
);
defineLazyProperties(globalThis, () => require('node:internal/structured_clone') as object, ['structuredClone']);
defineLazyProperties(globalThis, () => require('node:internal/url_pattern') as object, ['URLPattern'], false);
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
if (getOptionValue('--experimental-websocket') !== false && getOptionValue('--no-experimental-websocket') !== true) {
  defineLazyProperties(globalThis, () => require('node:internal/websocket/websocket') as object, ['WebSocket'], false);
}
defineLazyProperties(globalThis, () => require('node:crypto') as object, ['Crypto', 'CryptoKey', 'SubtleCrypto'], false);
if (!getOptionValue('--jitless')) {
  defineLazyProperties(globalThis, () => require('node:internal/wasm') as object, ['WebAssembly'], false);
}

// The prelude's checks what it is given and whether there is anything to wait for.
const { waitAsync: startWait } = Atomics;
const { waitAsync } = {
  waitAsync(array: Int32Array, index: number, value: number, timeout: number) {
    const result = startWait(array, index, value, timeout);
    if (!result.async) return result;
    return (require('node:internal/atomics') as typeof import('node:internal/atomics')).waitAsync(array, result);
  },
};
ObjectDefineProperty(Atomics, 'waitAsync', { __proto__: null, value: waitAsync, writable: true, enumerable: false, configurable: true });
defineLazyProperties(
  globalThis,
  () => require('node:internal/fetch') as object,
  ['Headers', 'Request', 'Response', 'FormData'],
  false,
);

// Intl loads on first read. Start-up does not touch the module.
defineLazyProperties(globalThis, () => require('node:internal/intl') as object, ['Intl'], false);

// As it does for Temporal.
defineLazyProperties(globalThis, () => require('node:internal/temporal') as object, ['Temporal'], false);
require('node:internal/intl/locale_string');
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
  setLibrary(() => primordials, Buffer.prototype, () => require('node:internal/node_api').nodeApi);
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
  defineGlobalLoad('performance', () => (require('node:perf_hooks') as { performance: unknown }).performance);
  const accessors = {
    get(): unknown {
      if (!loaded) {
        current = globalLoads.performance();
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
  defineGlobalLoad('crypto', () => (require('node:crypto') as { crypto: unknown }).crypto);
  const getter = {
    get(): unknown {
      if (!loaded) {
        current = globalLoads.crypto();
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
  defineGlobalLoad('navigator', () => (require('node:internal/navigator') as { navigator: unknown }).navigator);
  const getter = {
    get(): unknown {
      if (!loaded) {
        current = globalLoads.navigator();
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

// Web Storage. There is no file for `localStorage` (`--localstorage-file`), so it is
// Node's without one: `undefined`, after a warning.
if (getOptionValue('--experimental-webstorage') !== false && getOptionValue('--no-experimental-webstorage') !== true) {
  defineLazyProperties(globalThis, () => require('node:internal/webstorage') as object, ['Storage'], false);
  let replaced = false;
  let session: unknown;
  defineGlobalLoad('sessionStorage', () => (require('node:internal/webstorage') as { sessionStorage: () => object }).sessionStorage());
  const accessors = {
    get(): unknown {
      if (replaced) return session;
      return globalLoads.sessionStorage();
    },
    set(value: unknown): void {
      session = value;
      replaced = true;
    },
  };
  ObjectDefineProperty(accessors.get, 'name', { __proto__: null, value: 'get sessionStorage' });
  ObjectDefineProperty(accessors.set, 'name', { __proto__: null, value: 'set sessionStorage' });
  ObjectDefineProperty(globalThis, 'sessionStorage', {
    __proto__: null,
    get: accessors.get,
    set: accessors.set,
    enumerable: true,
    configurable: true,
  });
  let warned = false;
  let local: unknown;
  const localAccessors = {
    get(): unknown {
      if (!warned) {
        warned = true;
        process.emitWarning('localStorage is not available because --localstorage-file was not provided.', 'ExperimentalWarning');
      }
      return local;
    },
    set(value: unknown): void {
      local = value;
      warned = true;
    },
  };
  ObjectDefineProperty(globalThis, 'localStorage', {
    __proto__: null,
    get: localAccessors.get,
    set: localAccessors.set,
    enumerable: false,
    configurable: true,
  });
}

// Node's internal/bootstrap/realm.js: error stacks as Node writes them
// (`TypeError [ERR_X]: ...` for its own errors, `Error.prepareStackTrace` honoured).
const { setPrepareStackTraceCallback } = internalBinding('errors');
setPrepareStackTraceCallback(prepareStackTraceCallback);
ObjectDefineProperty(Error, 'prepareStackTrace', {
  __proto__: null,
  writable: true,
  enumerable: false,
  configurable: true,
  value: ErrorPrepareStackTrace,
});

const { checkStrings, disallowStrings } = internalBinding('contextify');
if (getOptionValue('--disallow-code-generation-from-strings') === true) disallowStrings();

// Runtime `eval` and `Function` support backed by `vela:eval`.
ObjectDefineProperty(globalThis, '__velaResolveImport', {
  __proto__: null,
  value: (specifier: string, parent: string, type?: string, attributes?: Record<string, string>): string => {
    const loader = require('node:internal/modules/esm/resolve') as typeof import('node:internal/modules/esm/resolve');
    return type === undefined ? loader.resolve(specifier, parent) : loader.resolveImported(specifier, parent, type, attributes);
  },
  configurable: true,
});
ObjectDefineProperty(globalThis, '__velaResolveFromMeta', {
  __proto__: null,
  value: (specifier: unknown, parentURL: unknown, moduleURL: string): string =>
    (require('node:internal/modules/esm/resolve') as typeof import('node:internal/modules/esm/resolve')).resolveFromMeta(specifier, parentURL, moduleURL),
  configurable: true,
});
ObjectDefineProperty(globalThis, '__velaEvalCode', {
  __proto__: null,
  value: (code: string, filename?: string): unknown => {
    try {
      return hostEvalCode(code, filename);
    } finally {
      emitNotices();
      reportDependencies?.();
    }
  },
  writable: true,
  enumerable: false,
  configurable: true,
});
ObjectDefineProperty(globalThis, '__velaEvalDirect', {
  __proto__: null,
  value: hostEvalDirect,
  writable: true,
  enumerable: false,
  configurable: true,
});
ObjectDefineProperty(globalThis, '__velaEvalFunction', {
  __proto__: null,
  value: hostEvalFunction,
  writable: true,
  enumerable: false,
  configurable: true,
});
ObjectDefineProperty(globalThis, 'eval', {
  __proto__: null,
  value: { eval(code: unknown): unknown {
    // V8 refuses where it makes no code from strings, also what is no string.
    checkStrings();
    if (typeof code !== 'string') return code;
    // `eval` runs in the global scope here, not the caller's. Bundlers write
    // `eval("require")` to get the module's own `require` past their static analysis
    // (webpack's `__non_webpack_require__`, ncc's `__nccwpck_require__`); what they load
    // is an absolute path or a package, so a `require` rooted at the working directory
    // serves.
    if (StringPrototypeTrim(code) === 'require') {
      const { createRequire } = require('node:module') as {
        createRequire: (from: string) => unknown;
      };
      return createRequire(process.cwd() + '/');
    }
    // Global code, as a classic script: sloppy unless it says "use strict", its `var`s
    // and functions are the global object's, and the result is its completion value.
    return hostEvalGlobal(code);
  } }.eval,
  writable: true,
  enumerable: false,
  configurable: true,
});

evalIntrinsic.value = globalThis.eval;

// What `vm` compiles and runs scripts with.
internalBinding('contextify').setHost({
  compileScript,
  runScript,
  compileFunction,
  vmModule,
  linkVmModules,
  runInRealm,
  cacheKey: (script, code) => Buffer.from(cacheKey(script, code), 'hex'),
});

defineValue('dlopen', function dlopen(mod: { exports: unknown }, filename: string): void {
  mod.exports = hostLoadAddon(filename, globalThis, 261201);
});

/** Tells a parent that watches the program's files which were loaded since the last call. */
const reportDependencies = env.WATCH_REPORT_DEPENDENCIES && process.send ? (): void => {
  const files = takeDependencies();
  if (files.length > 0) process.send!({ 'watch:require': files });
} : undefined;

// What the CommonJS loader asks for when `require` finds a module only at runtime.
let warnedOfRequired = false;
/** As `loadESMFromCJS` in Node's lib/internal/modules/cjs/loader.js: once. */
function warnOfRequiredModule(filename: string, from: string | undefined, by: Function): void {
  if (warnedOfRequired) return;
  if (getOptionValue('--trace-require-module') === 'no-node-modules' && from !== undefined && StringPrototypeIncludes(from, '/node_modules/')) return;
  warnedOfRequired = true;
  process.emitWarning(
    `${from === undefined ? '' : `CommonJS module ${from} is loading `}ES Module ${filename}${from === undefined ? ' is loaded' : ''} using require().\n` +
    'Support for loading ES Module in require() is an experimental feature and might change at any time',
    'ExperimentalWarning',
    undefined,
    by,
  );
}
/** Warns of what the search for modules found. */
function emitNotices(): void {
  const notices = takeNotices();
  if (notices.length > 0) {
    (require('node:internal/modules/esm/resolve') as typeof import('node:internal/modules/esm/resolve')).emitNotices(notices);
  }
}
/** The main file was loaded as `import()` does. */
let mainImported = false;
const contextify = internalBinding('contextify');
const loadVm = loadFor(['wrap', 'wrapper'], () => require('node:internal/vm') as typeof import('node:internal/vm'));
setLoaderHost({
  builtin: (id) => process.getBuiltinModule(id),
  resolve: (request, directory, conditions, from) => {
    const found = hostResolveRequire(request, directory, conditions, from);
    emitNotices();
    if (found.length <= 1) return found[0];
    return (require('node:internal/modules/esm/resolve') as typeof import('node:internal/modules/esm/resolve')).refuse(found, request);
  },
  cwd: () => process.cwd(),
  read: (filename) => require('node:fs').readFileSync(filename, 'utf8'),
  script: (source, filename) => {
    const { makeContextifyScript, runScriptInThisContext } = loadVm();
    const script = makeContextifyScript(
      source, filename, 0, 0, undefined, false, undefined, Symbol(filename),
      (specifier, _, importAttributes) => contextify.importFrom(specifier, importAttributes, filename),
    );
    return runScriptInThisContext(script, true, false);
  },
  packageOf: (filename) => packageScope(filename)[0],
  error: (code, ...args) => {
    const { codes } = require('node:internal/errors') as typeof import('node:internal/errors');
    return new codes[code](...args);
  },
  required: getOptionValue('--trace-require-module') === '' ? undefined : warnOfRequiredModule,
  awaits: getOptionValue('--experimental-print-required-tla') === true ?
    (filename) => (require('node:internal/modules/esm/module_job') as typeof import('node:internal/modules/esm/module_job')).findTopLevelAwaits(filename) :
    undefined,
  compile: (source, filename, format) => {
    noteCode(filename, source);
    if (reportDependencies === undefined) return compileWrapper(source, filename, format);
    try {
      return compileWrapper(source, filename, format);
    } finally {
      reportDependencies();
    }
  },
  // `<require-esm>.mjs` is the linker's name for this eval: it compiles the module and
  // links the same facade a static `require` does (`module.exports`, or `__esModule`
  // beside a default). The value is already what `require` returns.
  evaluate: (filename) => {
    try {
      return hostEvalCode(`import * as ns from ${JSONStringify('file://' + filename)}; ns;`, '<require-esm>.mjs');
    } finally {
      reportDependencies?.();
    }
  },
  requiresModules: getOptionValue('--require-module') as boolean,
  format: (filename) => (require('node:internal/modules/esm/get_format') as typeof import('node:internal/modules/esm/get_format')).formatOfFile(filename),
  importMain: (filename) => {
    mainImported = true;
    return (require('node:internal/modules/esm/hooked_loader') as typeof import('node:internal/modules/esm/hooked_loader')).importMain(filename);
  },
  evaluateMain: (url, source, typescript) => {
    mainImported = true;
    return (require('node:internal/modules/esm/hooked_loader') as typeof import('node:internal/modules/esm/hooked_loader')).evaluateMain(url, source, typescript);
  },
  useLoaders: () => (require('node:internal/modules/esm/hooked_loader') as typeof import('node:internal/modules/esm/hooked_loader')).useLoaders(),
  addon: (module, filename) => process.dlopen(module, filename),
  isProxy: (value) => (require('node:internal/util/types') as typeof import('node:internal/util/types')).isProxy(value),
  warn: (message) => process.emitWarning(message),
  inspect: (value) => require('node:internal/util/inspect').inspect(value),
  requireTracer: contextify.requireTracer,
  env: (name) => process.env[name],
  execPath: () => process.execPath,
  resolvePath: (...segments) => require('node:path').resolve(...segments),
});

// Node's `Module.prototype.parent` with --pending-deprecation: DEP0144, once.
if (getOptionValue('--pending-deprecation')) {
  const { Module } = require('node:module') as { Module: { prototype: object } };
  const { pendingDeprecate } = require('node:internal/util') as typeof import('node:internal/util');
  const parent = ObjectGetOwnPropertyDescriptor(Module.prototype, 'parent')!;
  const message = 'module.parent is deprecated due to accuracy issues. Please use require.main to find program entry point instead.';
  ObjectDefineProperty(Module.prototype, 'parent', {
    __proto__: null,
    get: pendingDeprecate(parent.get!, message, 'DEP0144'),
    set: pendingDeprecate(parent.set!, message, 'DEP0144'),
    enumerable: parent.enumerable,
    configurable: parent.configurable,
  });
}

defineStart('repl', () => {
  require('node:internal/main/repl');
});
// What the files an executable holds are to `node:fs`.
defineStart('files', () => {
  (require('node:internal/vfs/sea') as typeof import('node:internal/vfs/sea')).initSeaVfs();
});
defineStart('embedding', () => {
  require('node:internal/main/embedding');
});
defineStart('check', () => {
  require('node:internal/main/check_syntax');
});
defineStart('test', () => {
  require('node:internal/main/test_runner');
});
defineStart('bench', () => {
  require('node:internal/main/bench_runner');
});
// The worker of `module.register`'s hooks.
defineStart('hooks', () => {
  const { workerData, parentPort } = require('node:internal/worker') as typeof import('node:internal/worker');
  const { setupModuleWorker } = require('node:internal/modules/esm/worker') as typeof import('node:internal/modules/esm/worker');
  setupModuleWorker(workerData as { lock: SharedArrayBuffer }, parentPort as NonNullable<typeof parentPort>);
});
defineStart('webWorker', () => {
  (require('node:internal/webworker') as typeof import('node:internal/webworker')).startWebWorker();
});
// `-e`, `-p` and stdin.
defineStart('evaluated', () => {
  require('node:internal/main/eval_string');
});
defineStart('frozenIntrinsics', () => {
  (require('node:internal/util') as typeof import('node:internal/util')).emitExperimentalWarning('Frozen intristics');
  (require('node:internal/freeze_intrinsics') as typeof import('node:internal/freeze_intrinsics')).default();
});
// Node's `internal/main/eval_string.js`: `-e` and `-p` see built-in modules as globals.
defineStart('evalGlobals', () => {
  const { Module, builtinModules } = require('node:module') as {
    Module: new (id: string) => { require(id: string): unknown };
    builtinModules: readonly string[];
  };
  const dummy = new Module('<eval>');
  for (let i = 0; i < builtinModules.length; i++) {
    const name = builtinModules[i];
    if (name[0] === '_' || name.includes('/') || ObjectPrototype.hasOwnProperty.call(globalThis, name)) {
      continue;
    }
    const setReal = (val: unknown): void => {
      delete (globalThis as Record<string, unknown>)[name];
      (globalThis as Record<string, unknown>)[name] = val;
    };
    ObjectDefineProperty(globalThis, name, {
      configurable: true,
      enumerable: false,
      get(): unknown {
        const lib = dummy.require(name);
        try {
          ObjectDefineProperty(globalThis, name, {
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
    ObjectDefineProperty(globalThis, 'crypto', {
      configurable: true,
      enumerable: true,
      writable: true,
      value: require('node:crypto'),
    });
  }
});
if (typeof process._eval === 'string') starts.evalGlobals();

// Node's process/pre_execution.js `initializePermission`.
function initializePermission(): void {
  if (permissionEnabled()) {
    defineValue('binding', function binding(_module: unknown): never {
      const { codes } = require('node:internal/errors') as typeof import('node:internal/errors');
      throw new codes.ERR_ACCESS_DENIED('process.binding');
    });
    // Guarantee path module isn't monkey-patched to bypass permission model
    ObjectFreeze((require('node:path') as typeof import('node:path')).default);
    const { has, drop } = (require('node:internal/process/permission') as typeof import('node:internal/process/permission')).default;
    // Vela: no --allow-ffi (PERM0003), as in a Node built without it.
    const warnFlags = [
      ['--allow-addons', 'PERM0001'],
      ['--allow-child-process', 'PERM0002'],
      ['--allow-inspector', 'PERM0004'],
      ['--allow-wasi', 'PERM0005'],
      ['--allow-worker', 'PERM0006'],
      ['--allow-openssl-store', 'PERM0007'],
    ];
    for (let i = 0; i < warnFlags.length; i++) {
      const { 0: flag, 1: code } = warnFlags[i];
      if (getOptionValue(flag)) {
        process.emitWarning(
          `The flag ${flag} must be used with extreme caution. ` +
          'It could invalidate the permission model.', 'SecurityWarning', code);
      }
    }
    const warnCommaFlags = ['--allow-fs-read', '--allow-fs-write'];
    for (let i = 0; i < warnCommaFlags.length; i++) {
      const flag = warnCommaFlags[i];
      const value = getOptionValue(flag) as string[];
      if (value.length === 1 && StringPrototypeIncludes(value[0], ',')) {
        process.emitWarning(
          `The ${flag} CLI flag has changed. ` +
          'Passing a comma-separated list of paths is no longer valid. ' +
          'Documentation can be found at ' +
          'https://nodejs.org/api/permissions.html#file-system-permissions',
          'Warning',
        );
      }
    }
    if (getOptionValue('--allow-net')) {
      process.emitWarning('The flag --allow-net is under experimental phase.', 'ExperimentalWarning');
    }

    ObjectDefineProperty(process, 'permission', {
      __proto__: null,
      enumerable: true,
      configurable: false,
      value: { has, drop },
    } as PropertyDescriptor);
    return;
  }
  // Those of `availableFlags`.
  const flags = [
    '--allow-fs-read', '--allow-fs-write', '--allow-fs-vfs', '--allow-addons', '--allow-child-process', '--allow-net',
    '--allow-inspector', '--allow-wasi', '--allow-worker', '--allow-openssl-store',
  ];
  for (let i = 0; i < flags.length; i++) {
    const value = getOptionValue(flags[i]);
    if (value === true || (typeof value === 'object' && value !== null && value.length > 0)) {
      const { codes } = require('node:internal/errors') as typeof import('node:internal/errors');
      throw new codes.ERR_MISSING_OPTION('--permission');
    }
  }
}

// Node's SelectLoadMode picks `internal/main/repl` for `-i` without a script; the CLI
// says so with `--interactive`. It runs before the entry (the `-e` source, if any).
// build.rs calls this last, after the built-in table `getBuiltinModule` reads.
function startMain(): void {
  markBootstrapComplete();
  if (isSea()) {
    if (told.__VELA_WORKER_THREAD_ID === undefined && isExperimentalSeaWarningNeeded()) {
      (require('node:internal/util') as typeof import('node:internal/util')).emitExperimentalWarning('Single executable application');
    }
    starts.files();
  }
  initializePermission();
  emitNotices();
  reportDependencies?.();
  // Node freezes after what `--require` names: the preload after those calls this.
  if (getOptionValue('--frozen-intrinsics') === true) {
    ObjectDefineProperty(globalThis, '__velaFreezeIntrinsics', {
      __proto__: null,
      configurable: true,
      enumerable: false,
      writable: true,
      value: function velaFreezeIntrinsics(): void {
        ReflectDeleteProperty(globalThis, '__velaFreezeIntrinsics');
        starts.frozenIntrinsics();
      },
    });
  }
  // The library's own matches do not show in `RegExp.$1`, `RegExp.lastMatch` and the rest.
  RegExpPrototype.exec.call(/(?:)/, '');
  if (getOptionValue('--entry-url') === true && process._eval === undefined && told.__VELA_WORKER_THREAD_ID === undefined) {
    (require('node:internal/util') as typeof import('node:internal/util')).emitExperimentalWarning('--entry-url');
  }
  // `-e`, `-p`, stdin and the REPL of `-i`: the stub entry runs this after `--require`
  // preloads, as Node runs its main scripts after those.
  // So do `--test` and `--bench`, whose files are their runner's.
  const testing = getOptionValue('--test') === true;
  const benching = getOptionValue('--bench') === true;
  // So does `--check`.
  // So does the main script of an application.
  if (testing || benching || getOptionValue('--vela-eval-script') === true) {
    ObjectDefineProperty(globalThis, '__velaRunMain', {
      __proto__: null,
      configurable: true,
      enumerable: false,
      writable: true,
      value: function velaRunMain(): void {
        ReflectDeleteProperty(globalThis, '__velaRunMain');
        // Node's workers start no REPL, whatever their options say.
        if (getOptionValue('--interactive') === true && told.__VELA_WORKER_THREAD_ID === undefined) starts.repl();
        if (getOptionValue('--vela-embedded') === true) {
          starts.embedding();
        } else if (getOptionValue('--check') === true) {
          starts.check();
        } else if (testing) {
          starts.test();
        } else if (benching) {
          starts.bench();
        } else if (told.__VELA_HOOKS_WORKER !== undefined) {
          starts.hooks();
        } else if (told.__VELA_WEB_WORKER !== undefined) {
          starts.webWorker();
        } else {
          starts.evaluated();
        }
      },
    });
  }
}

// Its load tells the parent that the worker runs, before the worker's own code does.
defineStart('worker', () => {
  require('node:worker_threads');
});
if (told.__VELA_WORKER_THREAD_ID !== undefined) starts.worker();
