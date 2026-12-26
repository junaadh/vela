// Copyright Joyent, Inc. and other Node contributors.
//
// Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software and associated documentation files (the
// "Software"), to deal in the Software without restriction, including
// without limitation the rights to use, copy, modify, merge, publish,
// distribute, sublicense, and/or sell copies of the Software, and to permit
// persons to whom the Software is furnished to do so, subject to the
// following conditions:
//
// The above copyright notice and this permission notice shall be included
// in all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
// OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
// MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
// NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
// DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
// OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
// USE OR OTHER DEALINGS IN THE SOFTWARE.

// Ported from Node.js v26.12.1, lib/child_process.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import { isProgram } from 'vela:node/sea';
import { Buffer } from 'node:buffer';
import { clearTimeout, setTimeout } from 'node:timers';
import type { AbortSignal } from 'node:internal/abort_controller';
import { childExecArgv } from 'node:internal/channel';
import { AbortError, codes, genericNodeError } from 'node:internal/errors';
import { addAbortListener } from 'node:internal/events/abort_listener';
import { getValidatedPath } from 'node:internal/fs/utils';
import {
  assignFunctionName,
  convertToValidSignal,
  getSystemErrorName,
  kEmptyObject,
  promisify,
} from 'node:internal/util';
import { debuglog, type DebugLoggerCallback } from 'node:internal/util/debuglog';
import permission from 'node:internal/process/permission';
import { isArrayBufferView } from 'node:internal/util/types';
import {
  validateAbortSignal,
  validateArray,
  validateBoolean,
  validateFunction,
  validateInteger,
  validateInt32,
  validateNumber,
  validateObject,
  validateString,
} from 'node:internal/validators';
import child_process from 'node:internal/child_process';
import { ChildProcess, kWorker } from 'node:internal/child_process';
import type { ChildStdio, SerializationMode, SpawnSyncResult } from 'node:internal/child_process';
import { Pipe, constants as PipeConstants } from 'vela:node/pipe_wrap';
import { getEnvPairs } from 'vela:node/process_wrap';

const {
  ArrayIsArray,
  ArrayPrototypeFilter,
  ArrayPrototypeIncludes,
  ArrayPrototypeJoin,
  ArrayPrototypePush,
  ArrayPrototypePushApply,
  ArrayPrototypeSlice,
  ArrayPrototypeSort,
  ArrayPrototypeUnshift,
  ObjectAssign,
  ObjectDefineProperty,
  ObjectPrototypeHasOwnProperty,
  PromiseWithResolvers,
  ReflectApply,
  RegExpPrototypeExec,
  SafeSet,
  StringPrototypeIncludes,
  StringPrototypeIndexOf,
  StringPrototypeSlice,
  StringPrototypeSplit,
  StringPrototypeStartsWith,
  StringPrototypeToUpperCase,
} = primordials;
const SymbolDispose: typeof globalThis.Symbol.dispose = primordials.SymbolDispose;

const {
  ERR_CHILD_PROCESS_IPC_REQUIRED,
  ERR_CHILD_PROCESS_STDIO_MAXBUFFER,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
} = codes;

type DebugImpl = Parameters<DebugLoggerCallback>[0];

let debug: DebugImpl = debuglog('child_process', (fn) => {
  debug = fn;
});

const {
  getValidStdio,
  setupChannel,
  stdioStringToArray,
} = child_process;

const MAX_BUFFER = 1024 * 1024;
// See `embedded::BE_VELA` in crates/vela-sys.
const kBeVela = 'VELA_BE_VELA';

interface SpawnOptions {
  [kWorker]?: boolean;
  cwd?: string | URL | null;
  env?: Record<string, string | undefined> | null;
  argv0?: string;
  stdio?: string | unknown[];
  detached?: boolean;
  uid?: number;
  gid?: number;
  serialization?: SerializationMode;
  shell?: boolean | string;
  windowsVerbatimArguments?: boolean;
  windowsHide?: boolean;
  signal?: AbortSignal;
  timeout?: number;
  killSignal?: string | number;
}

interface ForkOptions extends SpawnOptions {
  execPath?: string;
  execArgv?: string[];
  silent?: boolean;
}

interface ExecOptions extends SpawnOptions {
  encoding?: string | null;
  maxBuffer?: number;
}

interface SpawnSyncOptions extends ExecOptions {
  input?: string | ArrayBufferView;
}

/** What `normalizeSpawnArguments` makes of the arguments, with the options. */
interface NormalizedSpawn {
  file: string;
  args: string[];
  cwd?: string | null;
  detached: boolean;
  envPairs: string[];
  windowsHide: boolean;
  windowsVerbatimArguments: boolean;
}

type ExecError = Error & {
  code?: string | number | null;
  killed?: boolean;
  signal?: string | null;
  cmd?: string;
  stdout?: string | Buffer;
  stderr?: string | Buffer;
};
type ExecCallback = (error: ExecError | null, stdout: string | Buffer, stderr: string | Buffer) => void;

/** Spawns a new Node.js process + fork. */
function fork(
  modulePath: string | URL,
  args: readonly string[] | ForkOptions | null = [],
  options?: ForkOptions | null,
): ChildProcess {
  modulePath = getValidatedPath(modulePath, 'modulePath') as string;

  if (args == null) {
    args = [];
  } else if (typeof args === 'object' && !ArrayIsArray(args)) {
    options = args as ForkOptions;
    args = [];
  } else {
    validateArray(args, 'args');
  }

  if (options != null) {
    validateObject(options, 'options');
  }
  const settings: ForkOptions = { __proto__: null, ...options, shell: false } as ForkOptions;
  settings.execPath ||= process.execPath;
  validateArgumentNullCheck(settings.execPath, 'options.execPath');

  // Prepare arguments for fork:
  // Vela: `childExecArgv` removes the -e switch to avoid fork bombing ourselves.
  const execArgv = childExecArgv(settings.execArgv);
  validateArgumentsNullCheck(execArgv, 'options.execArgv');

  const fullArgs = [...execArgv, modulePath, ...args as readonly string[]];

  // Vela: the executable of a compiled program runs that, unless it is told to be `vela`.
  if (settings.execPath === process.execPath && isProgram()) {
    settings.env = { ...(settings.env ?? process.env), [kBeVela]: '1' };
  }

  if (typeof settings.stdio === 'string') {
    settings.stdio = stdioStringToArray(settings.stdio, 'ipc');
  } else if (!ArrayIsArray(settings.stdio)) {
    // Use a separate fd=3 for the IPC channel. Inherit stdin, stdout,
    // and stderr from the parent if silent isn't set.
    settings.stdio = stdioStringToArray(
      settings.silent ? 'pipe' : 'inherit',
      'ipc');
  } else if (!ArrayPrototypeIncludes(settings.stdio, 'ipc')) {
    throw new ERR_CHILD_PROCESS_IPC_REQUIRED('options.stdio');
  }

  return spawn(settings.execPath, fullArgs, settings);
}

function _forkChild(fd: number, serializationMode: SerializationMode): void {
  // set process.send()
  const p = new Pipe(PipeConstants.IPC);
  p.open(fd);
  p.unref();
  const control = setupChannel(process, p, serializationMode);
  process.on('newListener', function onNewListener(name: unknown) {
    if (name === 'message' || name === 'disconnect') control.refCounted();
  });
  process.on('removeListener', function onRemoveListener(name: unknown) {
    if (name === 'message' || name === 'disconnect') control.unrefCounted();
  });
}

function normalizeExecArgs(
  command: string, options?: ExecOptions | ExecCallback | null, callback?: ExecCallback | null,
): { file: string; options: ExecOptions; callback: ExecCallback | null | undefined } {
  validateString(command, 'command');
  validateArgumentNullCheck(command, 'command');

  if (typeof options === 'function') {
    callback = options;
    options = undefined;
  }

  // Make a shallow copy so we don't clobber the user's options object.
  const settings = { __proto__: null, ...options } as ExecOptions;
  settings.shell = typeof settings.shell === 'string' ? settings.shell : true;

  return {
    file: command,
    options: settings,
    callback: callback,
  };
}

/** Spawns a shell executing the given command. */
function exec(
  command: string, options?: ExecOptions | ExecCallback | null, callback?: ExecCallback | null,
): ChildProcess {
  const opts = normalizeExecArgs(command, options, callback);
  return childProcess.execFile(opts.file,
                               opts.options,
                               opts.callback);
}

type ExecPromise = Promise<{ stdout: string | Buffer; stderr: string | Buffer }> & { child?: ChildProcess };

const customPromiseExecFunction = (orig: typeof exec | typeof execFile) => {
  return assignFunctionName(orig.name, function(...args: unknown[]): ExecPromise {
    const { promise, resolve, reject } =
      PromiseWithResolvers<{ stdout: string | Buffer; stderr: string | Buffer }>();

    (promise as ExecPromise).child = ReflectApply(orig, undefined, [...args, (err: ExecError | null, stdout: string | Buffer, stderr: string | Buffer) => {
      if (err !== null) {
        err.stdout = stdout;
        err.stderr = stderr;
        reject(err);
      } else {
        resolve({ stdout, stderr });
      }
    }]);

    return promise;
  });
};

ObjectDefineProperty(exec, promisify.custom, {
  __proto__: null,
  enumerable: false,
  value: customPromiseExecFunction(exec),
});

interface ExecFileArgs {
  file: string;
  args: string[];
  options: ExecOptions;
  callback: ExecCallback | null | undefined;
}

function normalizeExecFileArgs(
  file: string,
  args?: readonly string[] | ExecOptions | ExecCallback | null,
  options?: ExecOptions | ExecCallback | null,
  callback?: ExecCallback | null,
): ExecFileArgs {
  if (ArrayIsArray(args)) {
    args = ArrayPrototypeSlice(args);
  } else if (args != null && typeof args === 'object') {
    callback = options as ExecCallback | null | undefined;
    options = args as ExecOptions;
    args = null;
  } else if (typeof args === 'function') {
    callback = args;
    options = null;
    args = null;
  }

  args ??= [];

  if (typeof options === 'function') {
    callback = options;
  } else if (options != null) {
    validateObject(options, 'options');
  }

  const settings = (typeof options === 'function' ? kEmptyObject : options ?? kEmptyObject) as ExecOptions;

  if (callback != null) {
    validateFunction(callback, 'callback');
  }

  // Validate argv0, if present.
  if (settings.argv0 != null) {
    validateString(settings.argv0, 'options.argv0');
    validateArgumentNullCheck(settings.argv0, 'options.argv0');
  }

  return { file, args: args as string[], options: settings, callback };
}

/** Spawns the specified file as a shell. */
function execFile(
  file: string,
  givenArgs?: readonly string[] | ExecOptions | ExecCallback | null,
  givenOptions?: ExecOptions | ExecCallback | null,
  givenCallback?: ExecCallback | null,
): ChildProcess {
  const { args, options: given, callback } =
    normalizeExecFileArgs(file, givenArgs, givenOptions, givenCallback);

  const options = {
    __proto__: null,
    encoding: 'utf8',
    timeout: 0,
    maxBuffer: MAX_BUFFER,
    killSignal: 'SIGTERM',
    cwd: null,
    env: null,
    shell: false,
    ...given,
  } as ExecOptions & { timeout: number; maxBuffer: number };

  // Validate the timeout, if present.
  validateTimeout(options.timeout);

  // Validate maxBuffer, if present.
  validateMaxBuffer(options.maxBuffer);

  options.killSignal = sanitizeKillSignal(options.killSignal);

  const child = spawn(file, args, {
    cwd: options.cwd,
    env: options.env,
    gid: options.gid,
    shell: options.shell,
    signal: options.signal,
    uid: options.uid,
    windowsHide: !!options.windowsHide,
    windowsVerbatimArguments: !!options.windowsVerbatimArguments,
  });

  let encoding: string | null;
  const _stdout: (string | Buffer)[] = [];
  const _stderr: (string | Buffer)[] = [];
  if (options.encoding !== 'buffer' && Buffer.isEncoding(options.encoding)) {
    encoding = options.encoding as string;
  } else {
    encoding = null;
  }
  let stdoutLen = 0;
  let stderrLen = 0;
  let killed = false;
  let exited = false;
  let timeoutId: ReturnType<typeof setTimeout> | null | undefined;

  let ex: ExecError | null = null;

  let cmd = file;

  function exithandler(code?: number | null, signal?: string | null): void {
    if (exited) return;
    exited = true;

    if (timeoutId) {
      clearTimeout(timeoutId);
      timeoutId = null;
    }

    if (!callback) return;

    // merge chunks
    let stdout: string | Buffer;
    let stderr: string | Buffer;
    if (encoding ||
      (
        child.stdout?.readableEncoding
      )) {
      stdout = ArrayPrototypeJoin(_stdout, '');
    } else {
      stdout = Buffer.concat(_stdout as Buffer[]);
    }
    if (encoding ||
      (
        child.stderr?.readableEncoding
      )) {
      stderr = ArrayPrototypeJoin(_stderr, '');
    } else {
      stderr = Buffer.concat(_stderr as Buffer[]);
    }

    if (!ex && code === 0 && signal === null) {
      callback(null, stdout, stderr);
      return;
    }

    if (args?.length)
      cmd += ` ${ArrayPrototypeJoin(args, ' ')}`;

    ex ||= genericNodeError(`Command failed: ${cmd}\n${stderr}`, {
      code: code! < 0 ? getSystemErrorName(code!) : code,
      killed: child.killed || killed,
      signal: signal,
    });

    ex.cmd = cmd;
    callback(ex, stdout, stderr);
  }

  function errorhandler(e: ExecError): void {
    ex = e;

    if (child.stdout)
      child.stdout.destroy();

    if (child.stderr)
      child.stderr.destroy();

    exithandler();
  }

  function kill(): void {
    if (child.stdout)
      child.stdout.destroy();

    if (child.stderr)
      child.stderr.destroy();

    killed = true;
    try {
      child.kill(options.killSignal);
    } catch (e) {
      ex = e as ExecError;
      exithandler();
    }
  }

  if (options.timeout > 0) {
    timeoutId = setTimeout(function delayedKill() {
      kill();
      timeoutId = null;
    }, options.timeout);
  }

  if (child.stdout) {
    if (encoding)
      child.stdout.setEncoding(encoding);

    child.stdout.on('data', function onChildStdout(chunk: string | Buffer) {
      // Do not need to count the length
      if (options.maxBuffer === Infinity) {
        ArrayPrototypePush(_stdout, chunk);
        return;
      }
      const encoding = child.stdout!.readableEncoding;
      const length = encoding ?
        Buffer.byteLength(chunk as string, encoding) :
        chunk.length;
      stdoutLen += length;

      if (stdoutLen > options.maxBuffer) {
        const truncatedLen = options.maxBuffer - (stdoutLen - length);
        ArrayPrototypePush(_stdout, encoding ?
          StringPrototypeSlice(chunk as string, 0, truncatedLen) :
          chunk.slice(0, truncatedLen));

        ex = new ERR_CHILD_PROCESS_STDIO_MAXBUFFER('stdout');
        kill();
      } else {
        ArrayPrototypePush(_stdout, chunk);
      }
    });
  }

  if (child.stderr) {
    if (encoding)
      child.stderr.setEncoding(encoding);

    child.stderr.on('data', function onChildStderr(chunk: string | Buffer) {
      // Do not need to count the length
      if (options.maxBuffer === Infinity) {
        ArrayPrototypePush(_stderr, chunk);
        return;
      }
      const encoding = child.stderr!.readableEncoding;
      const length = encoding ?
        Buffer.byteLength(chunk as string, encoding) :
        chunk.length;
      stderrLen += length;

      if (stderrLen > options.maxBuffer) {
        const truncatedLen = options.maxBuffer - (stderrLen - length);
        ArrayPrototypePush(_stderr,
                           chunk.slice(0, truncatedLen));

        ex = new ERR_CHILD_PROCESS_STDIO_MAXBUFFER('stderr');
        kill();
      } else {
        ArrayPrototypePush(_stderr, chunk);
      }
    });
  }

  child.addListener('close', exithandler);
  child.addListener('error', errorhandler);

  return child;
}

ObjectDefineProperty(execFile, promisify.custom, {
  __proto__: null,
  enumerable: false,
  value: customPromiseExecFunction(execFile),
});

function copyProcessEnvToEnv(
  env: Record<string, string | undefined>, name: string, optionEnv: Record<string, string | undefined> | null | undefined,
): void {
  if (process.env[name] &&
      (!optionEnv ||
       !ObjectPrototypeHasOwnProperty(optionEnv, name))) {
    env[name] = process.env[name];
  }
}

// Vela: without Node's permission model, and what z/OS needs.

let emittedDEP0190Already = false;
let permissionModelFlagsToCopy: string[] | undefined;

function getPermissionModelFlagsToCopy(): string[] {
  if (permissionModelFlagsToCopy === undefined) {
    permissionModelFlagsToCopy = [...permission.availableFlags(), '--permission'];
  }
  return permissionModelFlagsToCopy;
}

function hasPermissionFlagInEnv(nodeOptions: string | undefined): boolean {
  // Parse NODE_OPTIONS into individual tokens and check if any token
  // is an actual --permission or --permission-audit flag. We use exact
  // token matching rather than substring matching to avoid false positives
  // when unrelated option values contain '--permission' (e.g.,
  // --title=--permission).
  if (!nodeOptions) return false;
  const tokens = StringPrototypeSplit(nodeOptions, /\s+/);
  for (let i = 0; i < tokens.length; i++) {
    const token = tokens[i];
    if (token === '--permission' ||
        StringPrototypeStartsWith(token, '--permission=') ||
        token === '--permission-audit' ||
        StringPrototypeStartsWith(token, '--permission-audit=')) {
      return true;
    }
  }
  return false;
}

function copyPermissionModelFlagsToEnv(env: Record<string, string | undefined>, key: string, args: string[]): void {
  // Do not override if permission was already passed to file
  if (ArrayPrototypeIncludes(args, '--permission') || ArrayPrototypeIncludes(args, '--permission-audit') ||
      hasPermissionFlagInEnv(env[key])) {
    return;
  }

  const flagsToCopy = getPermissionModelFlagsToCopy();
  const { execArgv } = process;
  for (let i = 0; i < execArgv.length; i++) {
    const arg = execArgv[i];
    for (let j = 0; j < flagsToCopy.length; j++) {
      if (StringPrototypeStartsWith(arg, flagsToCopy[j])) {
        env[key] = `${env[key] ? env[key] + ' ' + arg : arg}`;
      }
    }
  }
}

function normalizeSpawnArguments<Options extends SpawnOptions>(
  file: string, args?: readonly string[] | Options | null, options?: Options,
): NormalizedSpawn & Options {
  validateString(file, 'file');
  validateArgumentNullCheck(file, 'file');

  if (file.length === 0)
    throw new ERR_INVALID_ARG_VALUE('file', file, 'cannot be empty');

  if (ArrayIsArray(args)) {
    args = ArrayPrototypeSlice(args);
  } else if (args == null) {
    args = [];
  } else if (typeof args !== 'object') {
    throw new ERR_INVALID_ARG_TYPE('args', 'object', args);
  } else {
    options = args as Options;
    args = [];
  }
  let list = args as string[];

  validateArgumentsNullCheck(list, 'args');

  if (options === undefined)
    options = kEmptyObject as Options;
  else
    validateObject(options, 'options');

  options = { __proto__: null, ...options } as Options;
  let cwd = options.cwd as string | null | undefined;

  // Validate the cwd, if present.
  if (cwd != null) {
    cwd = getValidatedPath(cwd, 'options.cwd') as string;
  }

  // Validate detached, if present.
  if (options.detached != null) {
    validateBoolean(options.detached, 'options.detached');
  }

  // Validate the uid, if present.
  if (options.uid != null) {
    validateInt32(options.uid, 'options.uid');
  }

  // Validate the gid, if present.
  if (options.gid != null) {
    validateInt32(options.gid, 'options.gid');
  }

  // Validate the shell, if present.
  if (options.shell != null &&
      typeof options.shell !== 'boolean' &&
      typeof options.shell !== 'string') {
    throw new ERR_INVALID_ARG_TYPE('options.shell',
                                   ['boolean', 'string'], options.shell);
  }

  // Validate argv0, if present.
  if (options.argv0 != null) {
    validateString(options.argv0, 'options.argv0');
    validateArgumentNullCheck(options.argv0, 'options.argv0');
  }

  // Validate windowsHide, if present.
  if (options.windowsHide != null) {
    validateBoolean(options.windowsHide, 'options.windowsHide');
  }

  // Validate windowsVerbatimArguments, if present.
  let { windowsVerbatimArguments } = options;
  if (windowsVerbatimArguments != null) {
    validateBoolean(windowsVerbatimArguments,
                    'options.windowsVerbatimArguments');
  }

  if (options.shell) {
    validateArgumentNullCheck(options.shell, 'options.shell');
    if (list.length > 0 && !emittedDEP0190Already) {
      process.emitWarning(
        'Passing args to a child process with shell option true can lead to security ' +
        'vulnerabilities, as the arguments are not escaped, only concatenated.',
        'DeprecationWarning',
        'DEP0190');
      emittedDEP0190Already = true;
    }

    const command = list.length > 0 ? `${file} ${ArrayPrototypeJoin(list, ' ')}` : file;
    // Set the shell, switches, and commands.
    if (process.platform === 'win32') {
      if (typeof options.shell === 'string')
        file = options.shell;
      else
        file = process.env.comspec || 'cmd.exe';
      // '/d /s /c' is used only for cmd.exe.
      if (RegExpPrototypeExec(/^(?:.*\\)?cmd(?:\.exe)?$/i, file) !== null) {
        list = ['/d', '/s', '/c', `"${command}"`];
        windowsVerbatimArguments = true;
      } else {
        list = ['-c', command];
      }
    } else {
      if (typeof options.shell === 'string')
        file = options.shell;
      else if (process.platform === 'android')
        file = '/system/bin/sh';
      else
        file = '/bin/sh';
      list = ['-c', command];
    }
  }

  if (typeof options.argv0 === 'string') {
    ArrayPrototypeUnshift(list, options.argv0);
  } else {
    ArrayPrototypeUnshift(list, file);
  }

  let envPairs: string[];
  if (!options.env && !permission.isEnabled()) {
    // Default: the child inherits this process's environment. Take it as
    // 'KEY=value' strings in one native pass over the environment block
    // instead of copying process.env (one interceptor round trip and one
    // getenv() scan per variable). Everything copyProcessEnvToEnv() would
    // propagate below is part of it by definition, and entries of the real
    // environment block cannot contain null bytes.
    envPairs = getEnvPairs();
    if (process.platform === 'win32') {
      envPairs = dedupeWindowsEnvPairs(envPairs);
    }
  } else {
    // Shallow copy to guarantee changes won't impact process.env
    const env: Record<string, string | undefined> = options.env || { ...process.env };
    envPairs = [];

    // process.env.NODE_V8_COVERAGE always propagates, making it possible to
    // collect coverage for programs that spawn with white-listed environment.
    copyProcessEnvToEnv(env, 'NODE_V8_COVERAGE', options.env);

    if (permission.isEnabled()) {
      copyPermissionModelFlagsToEnv(env, 'NODE_OPTIONS', list);
    }

    let envKeys: string[] = [];
    // Prototype values are intentionally included.
    for (const key in env) {
      ArrayPrototypePush(envKeys, key);
    }

    if (process.platform === 'win32') {
      // On Windows env keys are case insensitive. Filter out duplicates,
      // keeping only the first one (in lexicographic order)
      const sawKey = new SafeSet<string>();
      envKeys = ArrayPrototypeFilter(
        ArrayPrototypeSort(envKeys),
        (key) => {
          const uppercaseKey = StringPrototypeToUpperCase(key);
          if (sawKey.has(uppercaseKey)) {
            return false;
          }
          sawKey.add(uppercaseKey);
          return true;
        },
      );
    }

    for (const key of envKeys) {
      const value = env[key];
      if (value !== undefined) {
        validateArgumentNullCheck(key, `options.env['${key}']`);
        validateArgumentNullCheck(value, `options.env['${key}']`);
        ArrayPrototypePush(envPairs, `${key}=${value}`);
      }
    }
  }

  return {
    // Make a shallow copy so we don't clobber the user's options object.
    __proto__: null,
    ...options,
    args: list,
    cwd,
    detached: !!options.detached,
    envPairs,
    file,
    windowsHide: !!options.windowsHide,
    windowsVerbatimArguments: !!windowsVerbatimArguments,
  } as NormalizedSpawn & Options;
}

/** Windows environment variable names are case-insensitive: keep only the */
function dedupeWindowsEnvPairs(envPairs: string[]): string[] {
  const keyed: { key: string; pair: string }[] = [];
  for (let i = 0; i < envPairs.length; i++) {
    const pair = envPairs[i];
    // Names never start with '=' here (hidden variables are not enumerated),
    // so the first '=' ends the name.
    const eq = StringPrototypeIndexOf(pair, '=');
    ArrayPrototypePush(keyed, { key: eq === -1 ? pair : StringPrototypeSlice(pair, 0, eq), pair });
  }
  ArrayPrototypeSort(keyed, (a, b) => (a.key < b.key ? -1 : a.key > b.key ? 1 : 0));
  const sawKey = new SafeSet<string>();
  const result: string[] = [];
  for (let i = 0; i < keyed.length; i++) {
    const uppercaseKey = StringPrototypeToUpperCase(keyed[i].key);
    if (sawKey.has(uppercaseKey)) continue;
    sawKey.add(uppercaseKey);
    ArrayPrototypePush(result, keyed[i].pair);
  }
  return result;
}

function abortChildProcess(
  child: ChildProcess | undefined, killSignal: number | undefined, reason: unknown,
): void {
  if (!child)
    return;
  try {
    if (child.kill(killSignal)) {
      child.emit('error', new AbortError(undefined, { cause: reason }));
    }
  } catch (err) {
    child.emit('error', err);
  }
}

/** Spawns a new process using the given `file`. */
function spawn(
  file: string, args?: readonly string[] | SpawnOptions | null, givenOptions?: SpawnOptions,
): ChildProcess {
  const options = normalizeSpawnArguments(file, args, givenOptions);
  validateTimeout(options.timeout);
  validateAbortSignal(options.signal, 'options.signal');
  const killSignal = sanitizeKillSignal(options.killSignal);
  const child = new ChildProcess();

  debug('spawn', options);
  child.spawn(options);

  if (options.timeout! > 0) {
    let timeoutId: ReturnType<typeof setTimeout> | null = setTimeout(() => {
      if (timeoutId) {
        try {
          child.kill(killSignal);
        } catch (err) {
          child.emit('error', err);
        }
        timeoutId = null;
      }
    }, options.timeout!);

    // 'close' always fires after 'exit', or after 'error' on a spawn failure.
    child.once('close', () => {
      if (timeoutId) {
        clearTimeout(timeoutId);
        timeoutId = null;
      }
    });
  }

  if (options.signal) {
    const signal = options.signal;
    if (signal.aborted) {
      process.nextTick(onAbortListener);
    } else {
      const disposable = addAbortListener(signal, onAbortListener);
      child.once('exit', disposable[SymbolDispose]);
    }

    function onAbortListener(): void {
      abortChildProcess(child, killSignal, signal.reason);
    }
  }

  return child;
}

/** Spawns a new process synchronously using the given `file`. */
function spawnSync(
  file: string, args?: readonly string[] | SpawnSyncOptions | null, givenOptions?: SpawnSyncOptions,
): SpawnSyncResult {
  const options = {
    __proto__: null,
    maxBuffer: MAX_BUFFER,
    ...normalizeSpawnArguments(file, args, givenOptions),
  } as NormalizedSpawn & SpawnSyncOptions;

  debug('spawnSync', options);

  // Validate the timeout, if present.
  validateTimeout(options.timeout);

  // Validate maxBuffer, if present.
  validateMaxBuffer(options.maxBuffer);

  // Validate and translate the kill signal, if present.
  const killSignal = sanitizeKillSignal(options.killSignal);
  options.killSignal = killSignal;

  const stdio: (Omit<ChildStdio, 'input'> & { input?: unknown })[] =
    getValidStdio(options.stdio || 'pipe', true).stdio;
  options.stdio = stdio;

  if (options.input) {
    const stdin = stdio[0] = { ...stdio[0] };
    stdin.input = options.input;
  }

  // We may want to pass data in on any given fd, ensure it is a valid buffer
  for (let i = 0; i < stdio.length; i++) {
    const input = stdio[i]?.input;
    if (input != null) {
      const pipe = stdio[i] = { ...stdio[i] };
      if (isArrayBufferView(input)) {
        pipe.input = input;
      } else if (typeof input === 'string') {
        pipe.input = Buffer.from(input, options.encoding as string);
      } else {
        throw new ERR_INVALID_ARG_TYPE(`options.stdio[${i}]`,
                                       ['Buffer',
                                        'TypedArray',
                                        'DataView',
                                        'string'],
                                       input);
      }
    }
  }

  return child_process.spawnSync({ ...options, stdio: stdio as ChildStdio[], killSignal });
}


function checkExecSyncError(ret: SpawnSyncResult, args: string[] | undefined, cmd?: string): Error | undefined {
  let err: Error | undefined;
  if (ret.error) {
    err = ret.error as Error;
    ObjectAssign(err, ret);
  } else if (ret.status !== 0) {
    let msg = 'Command failed: ';
    msg += cmd || ArrayPrototypeJoin(args!, ' ');
    if (ret.stderr && ret.stderr.length > 0)
      msg += `\n${ret.stderr.toString()}`;
    err = genericNodeError(msg, ret);
  }
  return err;
}

/** Spawns a file as a shell synchronously. */
function execFileSync(
  file: string, givenArgs?: readonly string[] | SpawnSyncOptions | null, givenOptions?: SpawnSyncOptions,
): string | Buffer | null | undefined {
  const { args, options } = normalizeExecFileArgs(file, givenArgs, givenOptions);

  const inheritStderr = !options.stdio;
  const ret = spawnSync(file, args, options);

  if (inheritStderr && ret.stderr)
    process.stderr.write(ret.stderr);

  const errArgs = [options.argv0 || file];
  ArrayPrototypePushApply(errArgs, args);
  const err = checkExecSyncError(ret, errArgs);

  if (err)
    throw err;

  return ret.stdout;
}

/** Spawns a shell executing the given `command` synchronously. */
function execSync(command: string, options?: SpawnSyncOptions): string | Buffer | null | undefined {
  const opts = normalizeExecArgs(command, options, null);
  const inheritStderr = !opts.options.stdio;

  const ret = spawnSync(opts.file, opts.options);

  if (inheritStderr && ret.stderr)
    process.stderr.write(ret.stderr);

  const err = checkExecSyncError(ret, undefined, command);

  if (err)
    throw err;

  return ret.stdout;
}


function validateArgumentNullCheck(arg: unknown, propName: string): void {
  if (typeof arg === 'string' && StringPrototypeIncludes(arg, '\u0000')) {
    throw new ERR_INVALID_ARG_VALUE(propName, arg, 'must be a string without null bytes');
  }
}


function validateArgumentsNullCheck(args: readonly unknown[], propName: string): void {
  for (let i = 0; i < args.length; ++i) {
    validateArgumentNullCheck(args[i], `${propName}[${i}]`);
  }
}


function validateTimeout(timeout: number | null | undefined): void {
  if (timeout != null) {
    validateInteger(timeout, 'timeout', 0);
  }
}


function validateMaxBuffer(maxBuffer: number | null | undefined): void {
  if (maxBuffer != null) {
    validateNumber(maxBuffer, 'options.maxBuffer', 0);
  }
}


function sanitizeKillSignal(killSignal: string | number | null | undefined): number | undefined {
  if (typeof killSignal === 'string' || typeof killSignal === 'number') {
    return convertToValidSignal(killSignal);
  } else if (killSignal != null) {
    throw new ERR_INVALID_ARG_TYPE('options.killSignal',
                                   ['string', 'number'],
                                   killSignal);
  }
}

const childProcess = {
  _forkChild,
  ChildProcess,
  exec,
  execFile,
  execFileSync,
  execSync,
  fork,
  spawn,
  spawnSync,
};

export default childProcess;
export { childProcess as 'module.exports' };
export {
  _forkChild,
  ChildProcess,
  exec,
  execFile,
  execFileSync,
  execSync,
  fork,
  spawn,
  spawnSync,
};
export type { ExecOptions, ForkOptions, SpawnOptions, SpawnSyncOptions };
