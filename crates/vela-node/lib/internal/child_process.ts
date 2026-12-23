// Ported from Node.js v26.12.1, lib/child_process.js and lib/internal/child_process.js
// (MIT: see crates/vela-node/LICENSE). `node:child_process` re-exports the public surface.
// The spawn binding is called from here.

import { Buffer } from 'node:buffer';
import { closeSync, writeSync } from 'node:fs';
import dgram from 'node:dgram';
import EventEmitter from 'node:events';
import net from 'node:net';
import { constants as osConstants } from 'node:os';
import { PassThrough, Readable, Writable } from 'node:stream';
import { clearTimeout, setTimeout } from 'node:timers';
import { getSystemErrorName, inspect, promisify } from 'node:util';
import type { AbortSignal } from 'node:internal/abort_controller';
import { FrameSplitter } from 'node:internal/channel';
import { AbortError, codes, ErrnoException } from 'node:internal/errors';
import { addAbortListener } from 'node:internal/events/abort_listener';
import { fileURLToPath, isURL } from 'node:internal/url';
import { kEmptyObject } from 'node:internal/util';
import { KeepAlive } from 'vela:node/keepalive';
import { isArrayBufferView } from 'node:internal/util/types';
import {
  validateAbortSignal,
  validateArray,
  validateBoolean,
  validateFunction,
  validateNumber,
  validateObject,
  validateOneOf,
  validateString,
  validateUint32,
} from 'node:internal/validators';
import {
  duplicate,
  endInput,
  killChild,
  readStderr,
  readStdout,
  spawn as hostSpawn,
  spawnSync as hostSpawnSync,
  waitChild,
  writeInput,
} from 'vela:node/child_process';

const {
  ArrayFrom,
  ArrayIsArray,
  ArrayPrototypeConcat,
  ArrayPrototypeLastIndexOf,
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  Error,
  NumberIsFinite,
  ObjectAssign,
  ObjectDefineProperty,
  ObjectKeys,
  SafeMap,
  String,
  StringPrototypeIncludes,
  SymbolDispose,
} = primordials;

const {
  ERR_CHILD_PROCESS_IPC_REQUIRED,
  ERR_CHILD_PROCESS_STDIO_MAXBUFFER,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_HANDLE_TYPE,
  ERR_INVALID_SYNC_FORK_INPUT,
  ERR_IPC_DISCONNECTED,
  ERR_IPC_ONE_PIPE,
  ERR_IPC_SYNC_FORK,
  ERR_OUT_OF_RANGE,
  ERR_UNKNOWN_SIGNAL,
} = codes;

const kChannelHandle: unique symbol = Symbol('kChannelHandle') as typeof kChannelHandle;

function isSendableHandle(handle: object): boolean {
  if (handle instanceof net.Socket || handle instanceof net.Server) return true;
  if (handle instanceof dgram.Socket) return true;
  const name = (handle as { constructor?: { name?: string } }).constructor?.name;
  return name === 'TCP' || name === 'Pipe' || name === 'UDP';
}

const MAX_BUFFER = 1024 * 1024;
const signals: Record<string, number> = osConstants.signals;
const signalNumberToName: Map<number, string> = new SafeMap();
for (const name of ObjectKeys(signals)) {
  const num = signals[name];
  if (!signalNumberToName.has(num)) {
    signalNumberToName.set(num, name);
  }
}

function convertSignal(signal: string | number | undefined): number {
  if (signal === undefined) return signals.SIGTERM ?? 15;
  if (typeof signal === 'number') {
    validateUint32(signal, 'signal');
    return signal;
  }
  validateString(signal, 'signal');
  const num = signals[signal];
  if (num === undefined) {
    throw new ERR_UNKNOWN_SIGNAL(signal);
  }
  return num;
}

function signalNameFromNumber(sig: number): string | null {
  if (sig <= 0) return null;
  return signalNumberToName.get(sig) ?? `SIG${sig}`;
}

/** What `error` says of the program that did not start: Node's own properties, in its order. */
function spawnError(errno: number, syscall: string, path: string, spawnargs: string[]): Error {
  const error: ErrnoException & { path?: string; spawnargs?: string[] } = new ErrnoException(errno, `${syscall} ${path}`);
  error.path = path;
  error.spawnargs = spawnargs;
  return error;
}

// Failures of the system that are told by 'error'. Others are thrown.
const { EACCES, EAGAIN, EMFILE, ENFILE, ENOENT } = osConstants.errno;
function isRuntimeError(errno: number): boolean {
  return errno === -EACCES || errno === -EAGAIN || errno === -EMFILE || errno === -ENFILE || errno === -ENOENT;
}

function encodeEnv(env: Record<string, string | undefined> | undefined): { pairs: string[]; hasEnv: boolean } {
  if (env === undefined || env === null) {
    const pairs: string[] = [];
    const currentEnv = process.env;
    for (const key in currentEnv) {
      const val = currentEnv[key];
      if (val !== undefined) {
        ArrayPrototypePush(pairs, `${key}=${val}`);
      }
    }
    return { pairs, hasEnv: true };
  }
  validateObject(env, 'options.env');
  const pairs: string[] = [];
  for (const key in env) {
    const val = env[key];
    if (val !== undefined) {
      ArrayPrototypePush(pairs, `${key}=${val}`);
    }
  }
  return { pairs, hasEnv: true };
}

// What a standard stream of a child is, for the host: a descriptor to share, or one of these.
const kStdioPipe = -1;
const kStdioIgnore = -2;
const kStdioIpc = -3;

/** The three standard streams of a child. The channel is not one of them. */
function stdioModes(stdio: unknown, sync: boolean): [number, number, number] {
  const entries = getValidStdio(stdio || 'pipe', sync).stdio;
  const mode = (entry: StdioEntry | undefined): number => {
    if (entry === undefined || entry.ipc) return kStdioIgnore;
    if (entry.fd !== undefined) return entry.fd;
    return entry.type === 'ignore' ? kStdioIgnore : kStdioPipe;
  };
  return [mode(entries[0]), mode(entries[1]), mode(entries[2])];
}

function resolveShell(
  file: string,
  args: string[],
  shell: boolean | string | undefined,
): { file: string; args: string[] } {
  if (!shell) {
    return { file, args };
  }
  let command = file;
  if (args.length > 0) {
    command = `${file} ${args.join(' ')}`;
  }
  const shellPath = typeof shell === 'string'
    ? shell
    : process.platform === 'win32'
      ? (process.env.comspec || 'cmd.exe')
      : '/bin/sh';
  if (process.platform === 'win32') {
    return { file: shellPath, args: ['/d', '/s', '/c', `"${command}"`] };
  }
  return { file: shellPath, args: ['-c', command] };
}

function validateTimeout(timeout: unknown): number {
  if (timeout === undefined) return 0;
  validateNumber(timeout, 'options.timeout');
  const num = timeout as number;
  if (num < 0 || !NumberIsFinite(num)) {
    throw new ERR_OUT_OF_RANGE('options.timeout', 'a non-negative finite number', timeout);
  }
  return num;
}

function validateMaxBuffer(maxBuffer: unknown): number {
  if (maxBuffer === undefined) return MAX_BUFFER;
  validateNumber(maxBuffer, 'options.maxBuffer');
  const num = maxBuffer as number;
  if (num < 0) {
    throw new ERR_OUT_OF_RANGE('options.maxBuffer', 'a positive number', maxBuffer);
  }
  return num;
}

function toInputBytes(input: unknown): { bytes: Uint8Array; hasInput: boolean } {
  if (input === undefined || input === null) {
    return { bytes: new Uint8Array(0), hasInput: false };
  }
  if (typeof input === 'string') {
    return { bytes: Buffer.from(input, 'utf8'), hasInput: true };
  }
  if (isArrayBufferView(input)) {
    const view = input as ArrayBufferView;
    return { bytes: new Uint8Array(view.buffer, view.byteOffset, view.byteLength), hasInput: true };
  }
  throw new ERR_INVALID_ARG_TYPE('options.input', ['string', 'Buffer', 'TypedArray', 'DataView'], input);
}

export interface SpawnOptions {
  serialization?: 'json' | 'advanced';
  cwd?: string | { href: string };
  env?: Record<string, string | undefined>;
  stdio?: string | unknown[];
  shell?: boolean | string;
  signal?: AbortSignal;
  timeout?: number;
  killSignal?: string | number;
  windowsHide?: boolean;
  windowsVerbatimArguments?: boolean;
  detached?: boolean;
  argv0?: string;
}

export interface SpawnSyncOptions extends SpawnOptions {
  input?: string | ArrayBufferView;
  encoding?: string;
  maxBuffer?: number;
}

export interface SpawnSyncReturns<T = Buffer | string> {
  pid: number;
  /** None, nor what follows, when the program did not start. */
  output: Array<T | null> | null;
  stdout: T | null | undefined;
  stderr: T | null | undefined;
  status: number | null;
  signal: string | null;
  error?: Error;
}

export interface ExecOptions extends SpawnOptions {
  encoding?: string;
  maxBuffer?: number;
}

function resolveCwd(cwd: unknown): string {
  if (cwd === undefined || cwd === null) return '';
  if (typeof cwd === 'string') return cwd;
  if (isURL(cwd)) {
    return fileURLToPath(cwd);
  }
  throw new ERR_INVALID_ARG_TYPE('options.cwd', ['string', 'URL'], cwd);
}

type ReadableInstance = InstanceType<typeof Readable>;
type WritableInstance = InstanceType<typeof Writable>;

/** A child's output pipe as a stream: `read` gives its next bytes (none at its end), and
 * `onClosed` runs once, when it ended or was destroyed. */
function outputStream(read: () => Promise<[number, Uint8Array]>, onClosed: () => void): InstanceType<typeof Readable> {
  let reading = false;
  let ended = false;
  const end = (): void => {
    reading = false;
    ended = true;
    stream.push(null);
  };
  const pump = (): void => {
    reading = true;
    read().then(({ 0: errno, 1: bytes }) => {
      if (errno !== 0 || bytes.length === 0) return end();
      reading = false;
      if (stream.push(Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength))) pump();
    }, end);
  };
  const stream = new Readable({
    read() {
      if (!reading && !ended) pump();
    },
  });
  stream.once('end', onClosed);
  stream.once('close', () => {
    if (!ended) {
      ended = true;
      onClosed();
    }
  });
  return stream;
}

class ChildProcess extends EventEmitter {
  [kChannelHandle]: unknown = null;
  pid: number | undefined = undefined;
  exitCode: number | null = null;
  signalCode: string | null = null;
  killed = false;
  connected = false;
  spawnfile = '';
  spawnargs: string[] = [];
  stdin: WritableInstance | null = null;
  _channelInput: WritableInstance | null = null;
  stdout: ReadableInstance | null = null;
  stderr: ReadableInstance | null = null;
  stdio: [WritableInstance | null, ReadableInstance | null, ReadableInstance | null] = [null, null, null];

  #handleId = 0;
  #keep = new KeepAlive();
  #exited = false;
  #closed = false;
  #pendingStreams = 0;
  #killSignal: number = signals.SIGTERM ?? 15;
  #timeoutTimer: ReturnType<typeof setTimeout> | undefined;
  #abortListener: { [Symbol.dispose](): void } | undefined;
  _ipcSendFn: ((message: unknown, callback?: (err: Error | null) => void) => boolean) | null = null;
  _ipcDisconnectFn: (() => void) | null = null;

  constructor() {
    super();
  }

  send(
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
      validateObject(options, 'options');
    }
    if (typeof sendHandle !== 'function' && sendHandle !== undefined && sendHandle !== null) {
      if (typeof sendHandle !== 'object' || !isSendableHandle(sendHandle)) {
        throw new ERR_INVALID_HANDLE_TYPE();
      }
    }
    if (message === undefined) {
      throw new ERR_INVALID_ARG_TYPE('message', 'not undefined', message);
    }
    if (!this.connected || !this._ipcSendFn) {
      const err = new Error('Channel closed') as Error & { code?: string };
      err.code = 'ERR_IPC_CHANNEL_CLOSED';
      if (cb) {
        process.nextTick(cb, err);
      } else {
        process.nextTick(() => this.emit('error', err));
      }
      return false;
    }
    return this._ipcSendFn(message, cb);
  }

  disconnect(): void {
    if (!this.connected) {
      this.emit('error', new ERR_IPC_DISCONNECTED());
      return;
    }
    this.connected = false;
    if (this._ipcDisconnectFn) {
      const fn = this._ipcDisconnectFn;
      this._ipcDisconnectFn = null;
      fn();
    }
    process.nextTick(() => this.emit('disconnect'));
  }

  _spawn(
    file: string,
    args: string[],
    options: SpawnOptions,
  ): void {
    const cwd = resolveCwd(options.cwd);
    const { pairs: envPairs, hasEnv } = encodeEnv(options.env);
    const [stdinMode, stdoutMode, stderrMode] = stdioModes(options.stdio, false);
    const timeout = validateTimeout(options.timeout);
    this.#killSignal = convertSignal(options.killSignal);

    if (options.signal !== undefined) {
      validateAbortSignal(options.signal, 'options.signal');
    }

    const resolved = resolveShell(file, args, options.shell);
    this.spawnfile = resolved.file;
    this.spawnargs = [resolved.file, ...resolved.args];

    if (options.signal?.aborted) {
      const reason = options.signal.reason;
      process.nextTick(() => {
        this.emit('error', new AbortError(undefined, { cause: reason }));
      });
      return;
    }

    const ipc = ArrayIsArray(options.stdio) && options.stdio[3] === 'ipc';
    const [handleId, pid, errno] = hostSpawn(
      resolved.file,
      resolved.args,
      cwd,
      envPairs,
      hasEnv,
      [stdinMode, stdoutMode, stderrMode, ipc ? kStdioIpc : kStdioIgnore],
    );

    if (errno !== 0) {
      if (!isRuntimeError(errno)) throw new ErrnoException(errno, 'spawn');
      const err = spawnError(errno, 'spawn', resolved.file, resolved.args);
      process.nextTick(() => {
        this.exitCode = errno;
        this.emit('error', err);
        this.emit('close', errno, null);
      });
      return;
    }

    this.#handleId = handleId;
    this.pid = pid;

    const inputStream = (channel: boolean): WritableInstance => new Writable({
      write(chunk: unknown, encoding: string, callback: (err?: Error | null) => void) {
        const buf = Buffer.isBuffer(chunk)
          ? chunk
          : Buffer.from(String(chunk), encoding);
        writeInput(handleId, channel, buf).then(
          (writeErrno) => {
            if (writeErrno !== 0) {
              callback(new ErrnoException(writeErrno, 'write'));
            } else {
              callback(null);
            }
          },
          (err: unknown) => callback(err as Error),
        );
      },
      final(callback: (err?: Error | null) => void) {
        endInput(handleId, channel);
        callback(null);
      },
    });
    if (stdinMode === kStdioPipe) this.stdin = inputStream(false);
    if (ipc) this._channelInput = inputStream(true);

    const onStreamClosed = (): void => {
      this.#pendingStreams--;
      this.#maybeEmitClose();
    };

    if (stdoutMode === kStdioPipe) {
      this.#pendingStreams++;
      this.stdout = outputStream(() => readStdout(handleId), onStreamClosed);
    }
    if (stderrMode === kStdioPipe) {
      this.#pendingStreams++;
      this.stderr = outputStream(() => readStderr(handleId), onStreamClosed);
    }

    this.stdio = [this.stdin, this.stdout, this.stderr];

    if (timeout > 0) {
      this.#timeoutTimer = setTimeout(() => {
        this.kill(this.#killSignal);
      }, timeout);
      this.#timeoutTimer.unref();
    }

    if (options.signal) {
      const sig = options.signal;
      this.#abortListener = addAbortListener(sig, () => {
        this.kill(this.#killSignal);
        this.emit('error', new AbortError(undefined, { cause: sig.reason }));
      });
    }

    process.nextTick(() => {
      this.emit('spawn');
    });

    this.#keep.track(waitChild(handleId)).then(([status, sigNum]) => {
      if (this.#timeoutTimer !== undefined) {
        clearTimeout(this.#timeoutTimer);
        this.#timeoutTimer = undefined;
      }
      this.#abortListener?.[Symbol.dispose]();
      this.#abortListener = undefined;

      this.exitCode = status >= 0 ? status : null;
      this.signalCode = signalNameFromNumber(sigNum);
      this.#exited = true;
      this.emit('exit', this.exitCode, this.signalCode);
      // If nobody is reading stdout/stderr, allow 'close' once drained.
      if (this.stdout && !this.stdout.readableFlowing && this.stdout.listenerCount('data') === 0 && this.stdout.listenerCount('readable') === 0) {
        this.stdout.resume();
      }
      if (this.stderr && !this.stderr.readableFlowing && this.stderr.listenerCount('data') === 0 && this.stderr.listenerCount('readable') === 0) {
        this.stderr.resume();
      }
      this.#maybeEmitClose();
    });
  }

  #maybeEmitClose(): void {
    if (this.#exited && !this.#closed && this.#pendingStreams <= 0) {
      this.#closed = true;
      this.emit('close', this.exitCode, this.signalCode);
    }
  }

  kill(signal?: string | number): boolean {
    const sigNum = convertSignal(signal);
    if (this.#handleId === 0 || this.#exited) {
      return false;
    }
    const errno = killChild(this.#handleId, sigNum);
    if (errno === 0) {
      this.killed = true;
      return true;
    }
    return false;
  }

  ref(): void {
    this.#keep.ref();
  }

  unref(): void {
    this.#keep.unref();
  }

  [SymbolDispose](): void {
    if (!this.killed) {
      this.kill();
    }
  }
}

function validateArgumentNullCheck(arg: unknown, propName: string): void {
  if (typeof arg === 'string' && StringPrototypeIncludes(arg, '\u0000')) {
    throw new ERR_INVALID_ARG_VALUE(propName, arg, 'must be a string without null bytes');
  }
}

function validateArgumentsNullCheck(args: unknown[], propName: string): void {
  for (let i = 0; i < args.length; i++) {
    validateArgumentNullCheck(args[i], `${propName}[${i}]`);
  }
}

function validateOptionsNullCheck(options: SpawnOptions): void {
  validateArgumentNullCheck(options.cwd, 'options.cwd');
  validateArgumentNullCheck(options.argv0, 'options.argv0');
  validateArgumentNullCheck(options.shell, 'options.shell');
  if (options.env !== undefined && options.env !== null) {
    for (const key of ObjectKeys(options.env)) {
      validateArgumentNullCheck(key, `options.env['${key}']`);
      validateArgumentNullCheck(options.env[key], `options.env['${key}']`);
    }
  }
}

function normalizeSpawnArgs(
  file: unknown,
  args?: unknown,
  options?: unknown,
): { file: string; args: string[]; options: SpawnOptions } {
  validateString(file, 'file');
  validateArgumentNullCheck(file, 'file');
  if ((file as string).length === 0) {
    throw new ERR_INVALID_ARG_VALUE('file', file, 'cannot be empty');
  }

  let resolvedArgs: string[];
  let resolvedOptions: SpawnOptions;

  if (ArrayIsArray(args)) {
    resolvedArgs = ArrayPrototypeSlice(args).map((a: unknown) => String(a));
    resolvedOptions = (options ?? kEmptyObject) as SpawnOptions;
  } else if (args == null) {
    resolvedArgs = [];
    resolvedOptions = (options ?? kEmptyObject) as SpawnOptions;
  } else if (typeof args === 'object') {
    resolvedArgs = [];
    resolvedOptions = args as SpawnOptions;
  } else {
    throw new ERR_INVALID_ARG_TYPE('args', 'Array', args);
  }

  validateObject(resolvedOptions, 'options');
  validateArgumentsNullCheck(resolvedArgs, 'args');
  validateOptionsNullCheck(resolvedOptions);
  if (resolvedOptions.shell !== undefined && typeof resolvedOptions.shell !== 'boolean' && typeof resolvedOptions.shell !== 'string') {
    throw new ERR_INVALID_ARG_TYPE('options.shell', ['boolean', 'string'], resolvedOptions.shell);
  }
  validateOneOf(resolvedOptions.serialization, 'options.serialization', [undefined, 'json', 'advanced']);

  return { file: file as string, args: resolvedArgs, options: resolvedOptions };
}

function stdioHasIpc(stdio: unknown): boolean {
  if (!ArrayIsArray(stdio)) return false;
  for (let i = 0; i < stdio.length; i++) {
    if (stdio[i] === 'ipc') return true;
  }
  return false;
}

function spawn(file: string, args?: string[] | SpawnOptions, options?: SpawnOptions): ChildProcess {
  const normalized = normalizeSpawnArgs(file, args, options);
  const child = new ChildProcess();
  if (!stdioHasIpc(normalized.options.stdio)) {
    child._spawn(normalized.file, normalized.args, normalized.options);
    return child;
  }
  const serialization = normalized.options.serialization ?? 'json';
  const [input, output, error] = stdioModes(normalized.options.stdio, false);
  // The child has its own copy of a descriptor to write to; here one is kept for what it writes.
  const shared = output > 2 ? duplicate(output) : output;
  const childEnv: Record<string, string | undefined> = ObjectAssign(
    {},
    normalized.options.env ?? process.env,
    {
      __VELA_IPC_CHANNEL: '1',
      __VELA_IPC_SERIALIZATION: serialization,
    },
  );
  // The child writes IPC frames on stdout, so the parent always pipes stdout and
  // forwards the program's own output when the caller asked to inherit it.
  child._spawn(normalized.file, normalized.args, {
    ...normalized.options,
    env: childEnv,
    stdio: [input, 'pipe', error, 'ipc'],
  });
  attachIpc(child, serialization, shared);
  return child;
}

function attachIpc(child: ChildProcess, serialization: string, output: number): void {
  const rawStdout = child.stdout;
  const channelInput = child._channelInput;
  const stdout = output === kStdioPipe ? new PassThrough() : null;
  child.stdout = stdout;
  child.stdio[1] = stdout;
  child.connected = true;
  channelInput?.on('error', () => {});
  const sendFailed = (err: Error, callback?: (err: Error | null) => void): void => {
    const cause = channelInput?.errored ?? err;
    if (callback) process.nextTick(callback, cause);
    else process.nextTick(() => child.emit('error', cause));
  };
  child._ipcSendFn = (message: unknown, callback?: (err: Error | null) => void): boolean => {
    if (!child.connected || !channelInput || channelInput.destroyed) {
      const err = new Error('Channel closed') as Error & { code?: string };
      err.code = 'ERR_IPC_CHANNEL_CLOSED';
      sendFailed(err, callback);
      return false;
    }
    try {
      const payload = encodeIpcPayload(message, serialization);
      channelInput.write(`${IPC_PREFIX}M:${payload}\n`, (err?: Error | null) => {
        if (err) sendFailed(err, callback);
        else if (callback) callback(null);
      });
      return true;
    } catch (err) {
      if (callback) process.nextTick(callback, err as Error);
      return false;
    }
  };
  child._ipcDisconnectFn = (): void => {
    try {
      if (channelInput && !channelInput.destroyed) {
        channelInput.write(`${IPC_PREFIX}D\n`);
        channelInput.end();
      }
    } catch {
      // ignore
    }
  };
  const writeOutput = (bytes: Buffer): void => {
    if (stdout) stdout.write(bytes);
    else if (output === 1) process.stdout.write(bytes);
    else if (output >= 0) writeSync(output, bytes);
  };
  const disconnected = (): void => {
    if (!child.connected) return;
    child.connected = false;
    if (channelInput && !channelInput.destroyed) channelInput.end();
    child.emit('disconnect');
  };
  const frames = new FrameSplitter(IPC_PREFIX, (body) => {
    if (body === 'D') {
      disconnected();
    } else if (body.startsWith('M:')) {
      let msg: unknown;
      try {
        msg = decodeIpcPayload(body.slice(2), serialization);
      } catch {
        return;
      }
      child.emit('message', msg);
    }
  }, writeOutput);
  rawStdout?.on('data', (chunk: Buffer) => frames.push(chunk));
  rawStdout?.prependListener('end', () => {
    frames.end();
    stdout?.end();
    if (output > 2) closeSync(output);
    disconnected();
  });
}

function spawnSync(
  file: string,
  args?: string[] | SpawnSyncOptions,
  options?: SpawnSyncOptions,
): SpawnSyncReturns {
  const normalized = normalizeSpawnArgs(file, args, options);
  const opts = normalized.options as SpawnSyncOptions;
  const cwd = resolveCwd(opts.cwd);
  const { pairs: envPairs, hasEnv } = encodeEnv(opts.env);
  const [stdinMode, stdoutMode, stderrMode] = stdioModes(opts.stdio, true);
  const { bytes: inputBytes, hasInput } = toInputBytes(opts.input);
  const timeout = validateTimeout(opts.timeout);
  const maxBuffer = validateMaxBuffer(opts.maxBuffer);
  const killSignal = convertSignal(opts.killSignal);

  const resolved = resolveShell(normalized.file, normalized.args, opts.shell);
  const [pid, status, sigNum, stdoutBytes, stderrBytes, errno] = hostSpawnSync(
    resolved.file,
    resolved.args,
    cwd,
    envPairs,
    [stdinMode, stdoutMode, stderrMode],
    inputBytes,
    [hasEnv ? 1 : 0, hasInput ? 1 : 0, timeout, killSignal],
  );

  const encoding = opts.encoding;
  const hasEncoding = encoding !== undefined && encoding !== 'buffer';

  let stdoutVal: Buffer | string | null = null;
  let stderrVal: Buffer | string | null = null;
  let error: Error | undefined;

  if (stdoutMode === kStdioPipe) {
    const buf = Buffer.from(stdoutBytes.buffer, stdoutBytes.byteOffset, stdoutBytes.byteLength);
    if (buf.length > maxBuffer) {
      error = new ERR_CHILD_PROCESS_STDIO_MAXBUFFER('stdout');
    }
    stdoutVal = hasEncoding ? buf.toString(encoding) : buf;
  }
  if (stderrMode === kStdioPipe) {
    const buf = Buffer.from(stderrBytes.buffer, stderrBytes.byteOffset, stderrBytes.byteLength);
    if (buf.length > maxBuffer && !error) {
      error = new ERR_CHILD_PROCESS_STDIO_MAXBUFFER('stderr');
    }
    stderrVal = hasEncoding ? buf.toString(encoding) : buf;
  }

  if (errno !== 0 && !error) {
    error = spawnError(errno, 'spawnSync', resolved.file, resolved.args);
  }

  // A program that did not start has no output.
  const output = pid === 0 ? null : [null, stdoutVal, stderrVal];
  return {
    ...(error && { error }),
    status: status >= 0 ? status : null,
    signal: signalNameFromNumber(sigNum),
    output,
    pid,
    stdout: output?.[1],
    stderr: output?.[2],
  };
}

type ExecCallback = (error: Error | null, stdout: string | Buffer, stderr: string | Buffer) => void;

function execFile(
  file: string,
  args?: string[] | ExecOptions | ExecCallback,
  options?: ExecOptions | ExecCallback,
  callback?: ExecCallback,
): ChildProcess {
  let resolvedArgs: string[] = [];
  let resolvedOptions: ExecOptions = {};
  let cb: ExecCallback | undefined;

  if (ArrayIsArray(args)) {
    resolvedArgs = ArrayPrototypeSlice(args).map((a: unknown) => String(a));
    if (typeof options === 'function') {
      cb = options;
    } else {
      resolvedOptions = (options ?? {}) as ExecOptions;
      cb = callback;
    }
  } else if (typeof args === 'function') {
    cb = args;
  } else if (args != null && typeof args === 'object') {
    resolvedOptions = args as ExecOptions;
    if (typeof options === 'function') {
      cb = options;
    } else {
      cb = callback;
    }
  } else if (typeof options === 'function') {
    cb = options;
  } else {
    resolvedOptions = (options ?? {}) as ExecOptions;
    cb = callback;
  }

  if (cb !== undefined) {
    validateFunction(cb, 'callback');
  }

  const maxBuffer = validateMaxBuffer(resolvedOptions.maxBuffer);
  const encoding = resolvedOptions.encoding ?? 'utf8';

  const child = spawn(file, resolvedArgs, {
    ...resolvedOptions,
    stdio: 'pipe',
  });

  const stdoutChunks: Buffer[] = [];
  const stderrChunks: Buffer[] = [];
  let stdoutLen = 0;
  let stderrLen = 0;
  let exited = false;
  let overflowErr: Error | null = null;

  const finish = (err: Error | null): void => {
    if (exited) return;
    exited = true;
    if (!cb) return;
    const outBuf = Buffer.concat(stdoutChunks);
    const errBuf = Buffer.concat(stderrChunks);
    const out = encoding === 'buffer' ? outBuf : outBuf.toString(encoding);
    const errOut = encoding === 'buffer' ? errBuf : errBuf.toString(encoding);
    cb(err, out, errOut);
  };

  if (encoding !== 'buffer' && Buffer.isEncoding(encoding)) {
    child.stdout?.setEncoding(encoding);
    child.stderr?.setEncoding(encoding);
  }

  child.stdout?.on('data', (chunk: Buffer | string) => {
    const buf = typeof chunk === 'string' ? Buffer.from(chunk, encoding === 'buffer' ? 'utf8' : encoding) : chunk;
    stdoutLen += buf.length;
    if (stdoutLen > maxBuffer) {
      overflowErr = new ERR_CHILD_PROCESS_STDIO_MAXBUFFER('stdout');
      child.kill(resolvedOptions.killSignal);
      return;
    }
    ArrayPrototypePush(stdoutChunks, buf);
  });

  child.stderr?.on('data', (chunk: Buffer | string) => {
    const buf = typeof chunk === 'string' ? Buffer.from(chunk, encoding === 'buffer' ? 'utf8' : encoding) : chunk;
    stderrLen += buf.length;
    if (stderrLen > maxBuffer) {
      overflowErr = new ERR_CHILD_PROCESS_STDIO_MAXBUFFER('stderr');
      child.kill(resolvedOptions.killSignal);
      return;
    }
    ArrayPrototypePush(stderrChunks, buf);
  });

  const cmdStr = resolvedArgs.length > 0 ? `${file} ${resolvedArgs.join(' ')}` : file;

  child.on('error', (err: Error & { cmd?: string }) => {
    err.cmd ??= cmdStr;
    finish(err);
  });

  child.on('close', (code: number | null, signal: string | null) => {
    if (overflowErr) {
      finish(overflowErr);
      return;
    }
    if (code === 0 && signal === null) {
      finish(null);
      return;
    }
    const err = new Error(`Command failed: ${cmdStr}`) as Error & {
      code?: number | string | null;
      killed?: boolean;
      signal?: string | null;
      cmd?: string;
    };
    if (typeof code === 'number' && code < 0) {
      err.code = getSystemErrorName(code);
    } else {
      err.code = code;
    }
    err.killed = child.killed;
    err.signal = signal;
    err.cmd = cmdStr;
    finish(err);
  });

  return child;
}

ObjectDefineProperty(execFile, promisify.custom, {
  enumerable: false,
  value(file: string, args?: string[] | ExecOptions, options?: ExecOptions) {
    let resolve!: (value: { stdout: string | Buffer; stderr: string | Buffer }) => void;
    let reject!: (err: unknown) => void;
    const promise = new Promise<{ stdout: string | Buffer; stderr: string | Buffer }>((res, rej) => {
      resolve = res;
      reject = rej;
    }) as Promise<{ stdout: string | Buffer; stderr: string | Buffer }> & { child?: ChildProcess };
    const child = execFile(file, args as string[], options as ExecOptions, (err, stdout, stderr) => {
      if (err) {
        const augmented = err as Error & { stdout?: string | Buffer; stderr?: string | Buffer };
        augmented.stdout = stdout;
        augmented.stderr = stderr;
        reject(augmented);
      } else {
        resolve({ stdout, stderr });
      }
    });
    promise.child = child;
    return promise;
  },
});

function exec(
  command: string,
  options?: ExecOptions | ExecCallback,
  callback?: ExecCallback,
): ChildProcess {
  validateString(command, 'command');
  validateArgumentNullCheck(command, 'command');
  if (typeof options === 'function') {
    return execFile(command, [], { shell: true }, options);
  }
  const opts: ExecOptions = { shell: true, ...(options ?? {}) };
  return execFile(command, [], opts, callback);
}

ObjectDefineProperty(exec, promisify.custom, {
  enumerable: false,
  value(command: string, options?: ExecOptions) {
    let resolve!: (value: { stdout: string | Buffer; stderr: string | Buffer }) => void;
    let reject!: (err: unknown) => void;
    const promise = new Promise<{ stdout: string | Buffer; stderr: string | Buffer }>((res, rej) => {
      resolve = res;
      reject = rej;
    }) as Promise<{ stdout: string | Buffer; stderr: string | Buffer }> & { child?: ChildProcess };
    const child = exec(command, options as ExecOptions, (err, stdout, stderr) => {
      if (err) {
        const augmented = err as Error & { stdout?: string | Buffer; stderr?: string | Buffer };
        augmented.stdout = stdout;
        augmented.stderr = stderr;
        reject(augmented);
      } else {
        resolve({ stdout, stderr });
      }
    });
    promise.child = child;
    return promise;
  },
});

function execFileSync(
  file: string,
  args?: string[] | SpawnSyncOptions,
  options?: SpawnSyncOptions,
): Buffer | string {
  const ret = spawnSync(file, args, options);
  if (ret.error) {
    throw ret.error;
  }
  if (ret.status !== 0) {
    const err = new Error(`Command failed: ${file}`) as Error & {
      status?: number | null;
      signal?: string | null;
      output?: unknown[] | null;
      pid?: number;
      stdout?: Buffer | string | null;
      stderr?: Buffer | string | null;
    };
    err.status = ret.status;
    err.signal = ret.signal;
    err.output = ret.output;
    err.pid = ret.pid;
    err.stdout = ret.stdout;
    err.stderr = ret.stderr;
    throw err;
  }
  return ret.stdout ?? Buffer.alloc(0);
}

function execSync(command: string, options?: SpawnSyncOptions): Buffer | string {
  validateString(command, 'command');
  validateArgumentNullCheck(command, 'command');
  const opts: SpawnSyncOptions = { shell: true, ...(options ?? {}) };
  return execFileSync(command, [], opts);
}

interface ForkOptions extends SpawnOptions {
  execPath?: string;
  execArgv?: string[];
  silent?: boolean;
  serialization?: 'json' | 'advanced';
}

const IPC_PREFIX = '\x00__VELA_IPC__:';

function encodeIpcPayload(message: unknown, serialization: string): string {
  if (serialization === 'advanced') {
    const v8 = require('node:v8') as { serialize: (v: unknown) => Buffer };
    return v8.serialize(message).toString('base64');
  }
  return Buffer.from(JSON.stringify(message), 'utf8').toString('base64');
}

function decodeIpcPayload(b64: string, serialization: string): unknown {
  const buf = Buffer.from(b64, 'base64');
  if (serialization === 'advanced') {
    const v8 = require('node:v8') as { deserialize: (b: Buffer) => unknown };
    return v8.deserialize(buf);
  }
  return JSON.parse(buf.toString('utf8'));
}

/** The options a child program starts with: `given`, else this program's own without the
 * source it evaluates, which Node's `fork` leaves out so the child runs its file. */
export function childExecArgv(given: string[] | undefined): string[] {
  const own = process.execArgv;
  if (given !== undefined && given !== own) return given;
  const source = process._eval;
  const at = source === undefined ? -1 : ArrayPrototypeLastIndexOf(own, source);
  if (at <= 0) return own;
  return ArrayPrototypeConcat(ArrayPrototypeSlice(own, 0, at - 1), ArrayPrototypeSlice(own, at + 1));
}

function fork(modulePath: string | { href: string }, args?: string[] | ForkOptions, options?: ForkOptions): ChildProcess {
  let resolvedPath: string;
  if (typeof modulePath === 'string') {
    resolvedPath = modulePath;
  } else if (isURL(modulePath)) {
    resolvedPath = fileURLToPath(modulePath);
  } else {
    throw new ERR_INVALID_ARG_TYPE('modulePath', ['string', 'URL'], modulePath);
  }
  validateArgumentNullCheck(resolvedPath, 'modulePath');
  let resolvedArgs: string[];
  let resolvedOptions: ForkOptions;
  if (ArrayIsArray(args)) {
    resolvedArgs = ArrayPrototypeSlice(args).map((a: unknown) => String(a));
    resolvedOptions = options ?? {};
  } else if (args != null && typeof args === 'object') {
    resolvedArgs = [];
    resolvedOptions = args;
  } else if (args === undefined || args === null) {
    resolvedArgs = [];
    resolvedOptions = options ?? {};
  } else {
    throw new ERR_INVALID_ARG_TYPE('args', 'Array', args);
  }
  validateArgumentsNullCheck(resolvedArgs, 'args');
  validateObject(resolvedOptions, 'options');
  validateArgumentNullCheck(resolvedOptions.execPath, 'options.execPath');
  validateOptionsNullCheck(resolvedOptions);
  if (resolvedOptions.execArgv !== undefined) {
    validateArray(resolvedOptions.execArgv, 'options.execArgv');
    validateArgumentsNullCheck(resolvedOptions.execArgv, 'options.execArgv');
  }
  if (resolvedOptions.silent !== undefined) {
    validateBoolean(resolvedOptions.silent, 'options.silent');
  }
  const serialization = resolvedOptions.serialization ?? 'json';
  if (serialization !== 'json' && serialization !== 'advanced') {
    throw new ERR_INVALID_ARG_VALUE('options.serialization', serialization);
  }
  const execPath = resolvedOptions.execPath ?? process.execPath;
  const execArgv = childExecArgv(resolvedOptions.execArgv);
  const fullArgs = ArrayPrototypeConcat(execArgv, [resolvedPath], resolvedArgs);

  const childEnv: Record<string, string | undefined> = ObjectAssign(
    {},
    resolvedOptions.env ?? process.env,
    {
      __VELA_IPC_CHANNEL: '1',
      __VELA_IPC_SERIALIZATION: serialization,
    },
  );

  // Node's fork: a string or omitted stdio gets an IPC channel appended.
  // An explicit array must already name 'ipc'.
  let modes: unknown[];
  if (typeof resolvedOptions.stdio === 'string') {
    if (resolvedOptions.stdio !== 'pipe' && resolvedOptions.stdio !== 'ignore' && resolvedOptions.stdio !== 'inherit' && resolvedOptions.stdio !== 'overlapped') {
      throw new ERR_INVALID_ARG_VALUE('stdio', resolvedOptions.stdio);
    }
    modes = resolvedOptions.stdio === 'inherit'
      ? [0, 1, 2, 'ipc']
      : [resolvedOptions.stdio, resolvedOptions.stdio, resolvedOptions.stdio, 'ipc'];
  } else if (!ArrayIsArray(resolvedOptions.stdio)) {
    modes = resolvedOptions.silent ? ['pipe', 'pipe', 'pipe', 'ipc'] : [0, 1, 2, 'ipc'];
  } else if (!stdioHasIpc(resolvedOptions.stdio)) {
    throw new ERR_CHILD_PROCESS_IPC_REQUIRED('options.stdio');
  } else {
    modes = ArrayPrototypeSlice(resolvedOptions.stdio);
  }
  return spawn(execPath, fullArgs, {
    ...resolvedOptions,
    env: childEnv,
    stdio: modes,
    serialization,
  });
}

function stdioStringToArray(stdio: string): unknown[] {
  switch (stdio) {
    case 'ignore':
    case 'overlapped':
    case 'pipe': return [stdio, stdio, stdio];
    case 'inherit': return [0, 1, 2];
    default:
      throw new ERR_INVALID_ARG_VALUE('stdio', stdio);
  }
}

interface StdioEntry {
  type: string;
  fd?: number;
  readable?: boolean;
  writable?: boolean;
  ipc?: boolean;
}

/** Whether `value` is a stream without a descriptor: a pipe of another child, a socket. */
function isStream(value: object): boolean {
  // A file's stream has one, which is null until it is open; Node refuses it until then.
  if ('fd' in value) return false;
  return ('pipe' in value && typeof value.pipe === 'function') ||
    ('write' in value && typeof value.write === 'function');
}

// Node's, but for the handles: there are none here to make or to share, so the stream of
// another child or a socket is a pipe of its own.
function getValidStdio(stdio: unknown, sync?: boolean): {
  stdio: StdioEntry[];
  ipc: number | undefined;
  ipcFd: number | undefined;
} {
  let list: unknown[];
  if (typeof stdio === 'string') {
    list = stdioStringToArray(stdio);
  } else if (!ArrayIsArray(stdio)) {
    throw new ERR_INVALID_ARG_VALUE('stdio', stdio);
  } else {
    list = stdio;
  }
  while (list.length < 3) {
    ArrayPrototypePush(list, undefined);
  }

  let ipc: number | undefined;
  const result: StdioEntry[] = [];
  for (let i = 0; i < list.length; i++) {
    const entry = list[i] ?? (i < 3 ? 'pipe' : 'ignore');
    if (entry === 'ignore') {
      ArrayPrototypePush(result, { type: 'ignore' });
    } else if (entry === 'pipe' || entry === 'overlapped' || (typeof entry === 'number' && entry < 0)) {
      ArrayPrototypePush(result, {
        type: entry === 'overlapped' ? 'overlapped' : 'pipe',
        readable: i === 0,
        writable: i !== 0,
      });
    } else if (entry === 'ipc') {
      if (sync) throw new ERR_IPC_SYNC_FORK();
      if (ipc !== undefined) throw new ERR_IPC_ONE_PIPE();
      ipc = i;
      ArrayPrototypePush(result, { type: 'pipe', ipc: true });
    } else if (entry === 'inherit') {
      ArrayPrototypePush(result, { type: 'inherit', fd: i });
    } else if (typeof entry === 'number') {
      ArrayPrototypePush(result, { type: 'fd', fd: entry });
    } else if (typeof entry === 'object' && 'fd' in entry && typeof entry.fd === 'number') {
      ArrayPrototypePush(result, { type: 'fd', fd: entry.fd });
    } else if (typeof entry === 'object' && isStream(entry)) {
      ArrayPrototypePush(result, { type: 'pipe', readable: i === 0, writable: i !== 0 });
    } else if (isArrayBufferView(entry) || typeof entry === 'string') {
      if (!sync) throw new ERR_INVALID_SYNC_FORK_INPUT(inspect(entry));
    } else {
      throw new ERR_INVALID_ARG_VALUE('stdio', entry);
    }
  }
  return { stdio: result, ipc, ipcFd: ipc };
}

const childProcess = {
  ChildProcess,
  exec,
  execFile,
  execFileSync,
  execSync,
  fork,
  spawn,
  spawnSync,
};

const internalChildProcess = {
  ChildProcess,
  exec,
  execFile,
  execFileSync,
  execSync,
  fork,
  spawn,
  spawnSync,
  getValidStdio,
  kChannelHandle,
};

export default childProcess;
export {
  internalChildProcess as 'module.exports',
  childProcess,
  ChildProcess,
  exec,
  execFile,
  execFileSync,
  execSync,
  fork,
  spawn,
  spawnSync,
  getValidStdio,
  kChannelHandle,
};
