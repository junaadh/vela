// Ported from Node.js v26.12.1, lib/worker_threads.js (MIT: see crates/vela-node/LICENSE).

import EventEmitter from 'node:events';
import { spawn, type ChildProcess } from 'node:child_process';
import { FrameSplitter, readFrames, told } from 'node:internal/channel';
import { childExecArgv } from 'node:internal/child_process';
import { writeFileSync, unlinkSync } from 'node:fs';
import { tmpdir } from 'node:os';
import pathModule from 'node:path';
import { PassThrough, type ReadableInstance as Readable, type WritableInstance as Writable } from 'node:stream';
import { fileURLToPath, isURL } from 'node:internal/url';
import { codes } from 'node:internal/errors';
import {
  BroadcastChannel,
  MessageChannel,
  MessagePort,
  isMarkedAsUntransferable,
  markAsUncloneable,
  markAsUntransferable,
  moveMessagePortToContext,
  receiveMessageOnPort,
} from 'node:internal/worker/io';
import { deserialize, serialize } from 'node:v8';
import { validateObject, validateStringArray } from 'node:internal/validators';

const {
  ArrayBufferIsView,
  Error,
  Number,
  ObjectAssign,
  Promise,
  PromiseResolve,
  ReflectApply,
  SafeMap,
  String,
  SymbolFor,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
} = codes;

export const SHARE_ENV = SymbolFor('nodejs.worker_threads.SHARE_ENV');

const IPC_PREFIX = '\x00__VELA_WT_IPC__:';

const envThreadId = told.__VELA_WORKER_THREAD_ID;
export const isMainThread = !envThreadId;
export const threadId = envThreadId ? Number(envThreadId) : 0;
export const isInternalThread = false;
export const resourceLimits: Record<string, number> = {};

/** A value as text for a frame or a variable, cloned as `postMessage` clones. */
const encode = (value: unknown): string => serialize(value).toString('base64');
const decode = (text: string): unknown => deserialize(Buffer.from(text, 'base64'));

export const workerData: unknown = told.__VELA_WORKER_DATA === undefined ? null : decode(told.__VELA_WORKER_DATA);

const environmentData = new SafeMap<unknown, unknown>();
if (told.__VELA_WORKER_ENV_DATA !== undefined) {
  const entries = decode(told.__VELA_WORKER_ENV_DATA) as Array<[unknown, unknown]>;
  for (let i = 0; i < entries.length; i++) {
    environmentData.set(entries[i][0], entries[i][1]);
  }
}

export function getEnvironmentData(key: unknown): unknown {
  return environmentData.get(key);
}

export function setEnvironmentData(key: unknown, value?: unknown): void {
  if (value === undefined) {
    environmentData.delete(key);
  } else {
    environmentData.set(key, value);
  }
}

let activeParentPort: MessagePort | null = null;
if (!isMainThread) {
  // Each write reaches the parent as a chunk of its own, as Node's worker stdio does over
  // its message port; a pipe alone would join two written close together.
  const rawWrite = process.stdout.write;
  const writeFrame = (body: string, callback?: unknown): boolean =>
    ReflectApply(rawWrite, process.stdout, [`${IPC_PREFIX}${body}\n`, callback]) as boolean;
  process.stdout.write = function write(chunk: unknown, encoding?: unknown, callback?: unknown): boolean {
    const done = typeof encoding === 'function' ? encoding : callback;
    const bytes = typeof chunk === 'string'
      ? Buffer.from(chunk, typeof encoding === 'string' ? encoding : 'utf8')
      : ArrayBufferIsView(chunk) ? Buffer.from(chunk.buffer, chunk.byteOffset, chunk.byteLength) : undefined;
    // Not something a stream takes: its own error.
    if (bytes === undefined) return ReflectApply(rawWrite, process.stdout, [chunk, encoding, callback]) as boolean;
    return writeFrame(`O:${bytes.toString('base64')}`, done);
  } as typeof process.stdout.write;
  const port = new MessagePort();
  port._customSend = (value: unknown): void => {
    writeFrame(`M:${encode(value)}`);
  };
  let reading = false;
  const origStart = port.start.bind(port);
  port.start = function startReading(): void {
    origStart();
    if (reading || port._closed) return;
    reading = true;
    readFrames(IPC_PREFIX, () => !port._closed, (body) => {
      if (body.startsWith('M:')) port._enqueue(decode(body.slice(2)));
    }, () => {});
  };
  const origClose = port.close.bind(port);
  port.close = function closeWithStdin(): void {
    if (!port._closed) writeFrame('C');
    origClose();
  };
  activeParentPort = port;
  writeFrame('N');
}
export const parentPort: MessagePort | null = activeParentPort;

let nextThreadId = 1;

export interface WorkerOptions {
  argv?: unknown[];
  env?: Record<string, string | undefined> | symbol;
  eval?: boolean;
  execArgv?: string[];
  stdin?: boolean;
  stdout?: boolean;
  stderr?: boolean;
  workerData?: unknown;
  trackUnmanagedFds?: boolean;
  transferList?: unknown[];
  resourceLimits?: Record<string, number>;
  name?: string;
}

export class Worker extends EventEmitter {
  threadId: number;
  stdin: Writable | null = null;
  stdout: Readable;
  stderr: Readable;
  resourceLimits: Record<string, number> = {};
  #child: ChildProcess | null = null;
  #tempFile: string | null = null;
  #exited = false;
  #exitCode: number | null = null;
  #exitResolvers: Array<(code: number) => void> = [];

  constructor(filename: string | URL, options: WorkerOptions = {}) {
    super();
    if (options !== undefined && options !== null) {
      validateObject(options, 'options');
    }
    const opts = options ?? {};
    if (opts.execArgv !== undefined) {
      validateStringArray(opts.execArgv, 'options.execArgv');
    }
    // First, as it throws for what cannot be cloned.
    const data = opts.workerData === undefined ? undefined : encode(opts.workerData);
    this.threadId = nextThreadId++;

    let targetPath: string;
    if (opts.eval) {
      if (typeof filename !== 'string') {
        throw new ERR_INVALID_ARG_TYPE('filename', 'string', filename);
      }
      const tmp = pathModule.join(
        tmpdir(),
        `vela-worker-${process.pid}-${this.threadId}-${Date.now()}.cjs`,
      );
      writeFileSync(tmp, filename);
      this.#tempFile = tmp;
      targetPath = tmp;
    } else if (isURL(filename)) {
      targetPath = fileURLToPath(filename);
    } else if (typeof filename === 'string') {
      targetPath = pathModule.resolve(filename);
    } else {
      throw new ERR_INVALID_ARG_TYPE('filename', ['string', 'URL'], filename);
    }

    const childEnv: Record<string, string | undefined> =
      opts.env && typeof opts.env === 'object'
        ? ObjectAssign({}, opts.env)
        : ObjectAssign({}, process.env);

    childEnv.__VELA_WORKER_THREAD_ID = String(this.threadId);
    childEnv.__VELA_TIME_ORIGIN = String(performance.timeOrigin);
    if (data !== undefined) childEnv.__VELA_WORKER_DATA = data;
    if (environmentData.size > 0) {
      const entries: Array<[unknown, unknown]> = [];
      environmentData.forEach((value, key) => entries.push([key, value]));
      childEnv.__VELA_WORKER_ENV_DATA = encode(entries);
    }

    const args: string[] = [...childExecArgv(opts.execArgv), targetPath];
    if (Array.isArray(opts.argv)) {
      for (let i = 0; i < opts.argv.length; i++) {
        args.push(String(opts.argv[i]));
      }
    }

    const outStream = new PassThrough();
    const errStream = new PassThrough();
    this.stdout = outStream;
    this.stderr = errStream;

    const child = spawn(process.execPath, args, {
      env: childEnv as Record<string, string>,
      stdio: [opts.stdin ? 'pipe' : 'ignore', 'pipe', 'pipe', 'ipc'],
    });
    this.#child = child;
    if (opts.stdin && child.stdin) {
      this.stdin = child.stdin;
    }

    const writeOutput = (bytes: Buffer): void => {
      if (opts.stdout) {
        outStream.write(bytes);
      } else {
        process.stdout.write(bytes);
      }
    };
    const frames = new FrameSplitter(IPC_PREFIX, (body) => {
      if (body.startsWith('O:')) {
        writeOutput(Buffer.from(body.slice(2), 'base64'));
        return;
      }
      if (body === 'N') {
        this.emit('online');
      } else if (body === 'C') {
        // The worker waits in a read of its end: closing ours is what lets it exit.
        child._channelInput?.end();
      } else if (body.startsWith('M:')) {
        this.emit('message', decode(body.slice(2)));
      }
    }, writeOutput);
    child.stdout?.on('data', (chunk: Buffer) => frames.push(chunk));
    child.stdout?.on('end', () => frames.end());

    // A message for a worker that has gone is dropped, as a port drops it.
    child._channelInput?.on('error', () => {});

    let errText = '';
    child.stderr?.on('data', (chunk: Buffer) => {
      errText += chunk.toString('utf8');
      if (opts.stderr) {
        errStream.write(chunk);
      } else {
        process.stderr.write(chunk);
      }
    });

    // Not 'exit': the worker's last output and messages may still be in the pipe.
    child.on('close', (code: number | null) => {
      this.#exited = true;
      const finalCode = code ?? 1;
      this.#exitCode = finalCode;
      if (this.#tempFile) {
        try { unlinkSync(this.#tempFile); } catch {}
        this.#tempFile = null;
      }
      outStream.end();
      errStream.end();
      if (finalCode !== 0 && errText.length > 0 && this.listenerCount('error') > 0) {
        this.emit('error', new Error(errText.trim()));
      }
      this.emit('exit', finalCode);
      for (let i = 0; i < this.#exitResolvers.length; i++) {
        this.#exitResolvers[i](finalCode);
      }
      this.#exitResolvers = [];
    });

    child.on('error', (err: Error) => {
      this.emit('error', err);
    });
  }

  postMessage(value: unknown): void {
    if (this.#exited || !this.#child?._channelInput) return;
    this.#child._channelInput.write(`${IPC_PREFIX}M:${encode(value)}\n`);
  }

  terminate(): Promise<number> {
    if (this.#exited) {
      return PromiseResolve(this.#exitCode ?? 0);
    }
    return new Promise<number>((resolve) => {
      this.#exitResolvers.push(resolve);
      this.#child?.kill('SIGTERM');
    });
  }

  ref(): void {
    this.#child?.ref();
  }

  unref(): void {
    this.#child?.unref();
  }
}

export {
  BroadcastChannel,
  MessageChannel,
  MessagePort,
  isMarkedAsUntransferable,
  markAsUncloneable,
  markAsUntransferable,
  moveMessagePortToContext,
  receiveMessageOnPort,
};

const workerThreadsExports = {
  isMainThread,
  isInternalThread,
  MessagePort,
  MessageChannel,
  BroadcastChannel,
  moveMessagePortToContext,
  markAsUntransferable,
  markAsUncloneable,
  isMarkedAsUntransferable,
  receiveMessageOnPort,
  resourceLimits,
  threadId,
  SHARE_ENV,
  Worker,
  parentPort,
  workerData,
  getEnvironmentData,
  setEnvironmentData,
};

export { workerThreadsExports as 'module.exports' };
export default workerThreadsExports;
