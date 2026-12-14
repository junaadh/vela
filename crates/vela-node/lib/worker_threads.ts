// Ported from Node.js v26.12.1, lib/worker_threads.js (MIT: see crates/vela-node/LICENSE).

import EventEmitter from 'node:events';
import { spawn, type ChildProcess } from 'node:child_process';
import { read as fsRead, writeFileSync, unlinkSync } from 'node:fs';
import { tmpdir } from 'node:os';
import pathModule from 'node:path';
import { PassThrough, Readable, Writable } from 'node:stream';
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
import { structuredClone } from 'node:internal/structured_clone';
import { validateObject, validateStringArray } from 'node:internal/validators';

const {
  Error,
  JSONParse,
  JSONStringify,
  Number,
  ObjectAssign,
  Promise,
  PromiseResolve,
  SafeMap,
  String,
  SymbolFor,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
} = codes;

export const SHARE_ENV = SymbolFor('nodejs.worker_threads.SHARE_ENV');

const IPC_PREFIX = '\x00__VELA_WT_IPC__:';

const envThreadId = process.env.__VELA_WORKER_THREAD_ID;
export const isMainThread = !envThreadId;
export const threadId = envThreadId ? Number(envThreadId) : 0;
export const isInternalThread = false;
export const resourceLimits: Record<string, number> = {};

let parsedWorkerData: unknown = null;
if (process.env.__VELA_WORKER_DATA) {
  try {
    parsedWorkerData = JSONParse(Buffer.from(process.env.__VELA_WORKER_DATA, 'base64').toString('utf8'));
  } catch {
    parsedWorkerData = null;
  }
}
export const workerData: unknown = parsedWorkerData;

const environmentData = new SafeMap<unknown, unknown>();
if (process.env.__VELA_WORKER_ENV_DATA) {
  try {
    const entries = JSONParse(Buffer.from(process.env.__VELA_WORKER_ENV_DATA, 'base64').toString('utf8')) as Array<[unknown, unknown]>;
    for (let i = 0; i < entries.length; i++) {
      environmentData.set(entries[i][0], entries[i][1]);
    }
  } catch {
    // ignore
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
  const port = new MessagePort();
  port._customSend = (value: unknown): void => {
    const payload = Buffer.from(JSONStringify({ t: 'msg', d: value }), 'utf8').toString('base64');
    process.stdout.write(`${IPC_PREFIX}${payload}\n`);
  };
  let readingStdin = false;
  let inBuf = '';
  const origStart = port.start.bind(port);
  port.start = function startWithStdin(): void {
    origStart();
    if (readingStdin || port._closed) return;
    readingStdin = true;
    const buf = Buffer.allocUnsafe(4096);
    const pump = (): void => {
      if (port._closed) return;
      fsRead(0, buf, 0, buf.length, null, (err, bytesRead) => {
        if (err || !bytesRead || bytesRead <= 0) return;
        inBuf += buf.toString('utf8', 0, bytesRead);
        let nl: number;
        while ((nl = inBuf.indexOf('\n')) !== -1) {
          const line = inBuf.slice(0, nl);
          inBuf = inBuf.slice(nl + 1);
          if (line.startsWith(IPC_PREFIX)) {
            try {
              const b64 = line.slice(IPC_PREFIX.length);
              const frame = JSONParse(Buffer.from(b64, 'base64').toString('utf8')) as { t: string; d?: unknown };
              if (frame.t === 'msg') {
                port._enqueue(frame.d);
              }
            } catch {
              // ignore
            }
          }
        }
        pump();
      });
    };
    pump();
  };
  activeParentPort = port;
  const onlinePayload = Buffer.from(JSONStringify({ t: 'online' }), 'utf8').toString('base64');
  process.stdout.write(`${IPC_PREFIX}${onlinePayload}\n`);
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
    if (opts.workerData !== undefined) {
      // Eagerly validate cloneability of workerData
      structuredClone(opts.workerData);
    }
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
    if (opts.workerData !== undefined) {
      try {
        childEnv.__VELA_WORKER_DATA = Buffer.from(JSONStringify(opts.workerData), 'utf8').toString('base64');
      } catch {
        // non-JSON workerData fallback
      }
    }
    if (environmentData.size > 0) {
      try {
        const arr: Array<[unknown, unknown]> = [];
        environmentData.forEach((v, k) => arr.push([k, v]));
        childEnv.__VELA_WORKER_ENV_DATA = Buffer.from(JSONStringify(arr), 'utf8').toString('base64');
      } catch {
        // ignore
      }
    }

    const args: string[] = [];
    if (Array.isArray(opts.execArgv)) {
      for (let i = 0; i < opts.execArgv.length; i++) {
        args.push(opts.execArgv[i]);
      }
    }
    args.push(targetPath);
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
      stdio: ['pipe', 'pipe', 'pipe'],
    });
    this.#child = child;
    if (opts.stdin && child.stdin) {
      this.stdin = child.stdin;
    }

    let onlineEmitted = false;
    let outBuf = '';
    child.stdout?.on('data', (chunk: Buffer) => {
      const text = chunk.toString('utf8');
      if (!text.includes(IPC_PREFIX) && outBuf === '') {
        if (opts.stdout) {
          outStream.write(chunk);
        } else {
          process.stdout.write(chunk);
        }
        return;
      }
      outBuf += text;
      let nl: number;
      while ((nl = outBuf.indexOf('\n')) !== -1) {
        const line = outBuf.slice(0, nl);
        outBuf = outBuf.slice(nl + 1);
        if (line.startsWith(IPC_PREFIX)) {
          try {
            const b64 = line.slice(IPC_PREFIX.length);
            const frame = JSONParse(Buffer.from(b64, 'base64').toString('utf8')) as { t: string; d?: unknown };
            if (frame.t === 'online' && !onlineEmitted) {
              onlineEmitted = true;
              this.emit('online');
            } else if (frame.t === 'msg') {
              this.emit('message', frame.d);
            }
          } catch {
            // ignore malformed frame
          }
        } else {
          const buf = Buffer.from(line + '\n', 'utf8');
          if (opts.stdout) {
            outStream.write(buf);
          } else {
            process.stdout.write(buf);
          }
        }
      }
    });

    let errText = '';
    child.stderr?.on('data', (chunk: Buffer) => {
      errText += chunk.toString('utf8');
      if (opts.stderr) {
        errStream.write(chunk);
      } else {
        process.stderr.write(chunk);
      }
    });

    child.on('exit', (code: number | null) => {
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
    if (this.#exited || !this.#child?.stdin) return;
    try {
      const payload = Buffer.from(JSONStringify({ t: 'msg', d: value }), 'utf8').toString('base64');
      this.#child.stdin.write(`${IPC_PREFIX}${payload}\n`);
    } catch {
      // ignore
    }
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
