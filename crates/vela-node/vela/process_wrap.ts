// Ported from Node.js v26.12.1, src/process_wrap.cc and src/spawn_sync.cc (MIT: see
// crates/vela-node/LICENSE).
// `internalBinding('process_wrap')` and `internalBinding('spawn_sync')`.

import {
  destroyNativeResource,
  enterNativeScope,
  leaveNativeScope,
  newNativeResource,
  symbols,
  type NativeResource,
} from 'node:internal/async_hooks';
import { Buffer } from 'node:buffer';
import { LibuvStreamWrap } from 'vela:node/stream_wrap';
import { signals as osSignals } from 'vela:node/os';
import { close, kill, setRef, spawn, spawnSync as hostSpawnSync } from 'vela:node/processes';

const { ArrayPrototypePush, ReflectApply, String, Uint8Array } = primordials;

const { owner_symbol } = symbols;

const constants = {
  kProcessFlagDetached: 1,
  kProcessFlagWindowsHide: 2,
  kProcessFlagWindowsVerbatimArguments: 4,
};

/** What a stream of a child is: an element of `getValidStdio`'s `stdio`. */
interface StdioEntry {
  type: 'ignore' | 'pipe' | 'overlapped' | 'inherit' | 'fd' | 'wrap';
  handle?: object;
  fd?: number;
  /** Whether the child reads and writes a pipe of `spawnSync`. */
  readable?: boolean;
  writable?: boolean;
  input?: ArrayBufferView | null;
}

// What the host takes a stream to be, each with a number.
const kIgnored = 0;
const kPiped = 1;
const kDescriptor = 2;

let signalNames: string[] | undefined;

/** The name of the signal that ended a child, `''` for none. */
function signalName(signal: number): string {
  if (signal === 0) return '';
  if (signalNames === undefined) {
    signalNames = [];
    const signals = osSignals();
    // The first name of a number is the one the system tells.
    for (const name in signals) signalNames[signals[name]] ??= name;
  }
  return signalNames[signal] ?? '';
}

/** What a program is given: text, whatever the caller's array has. */
function asTexts(args: readonly unknown[]): string[] {
  const texts: string[] = [];
  for (let i = 0; i < args.length; i++) ArrayPrototypePush(texts, String(args[i]));
  return texts;
}

// The children that run, by the slot in their id, which the low bits are.
const children: (Process | undefined)[] = [];
const kSlots = 0xfffff;

class Process {
  declare pid: number | undefined;
  [owner_symbol]: object | null = null;
  onexit: ((this: Process, exitCode: number, signalCode: string) => void) | undefined = undefined;
  #id = 0;
  #refed = true;
  #closed = false;
  #made: NativeResource;

  constructor() {
    this.#made = newNativeResource(this, 'PROCESSWRAP');
  }

  /** The child with this id ended. */
  static ended(this: void, id: number, exitCode: number, signal: number): void {
    const child = children[id & kSlots];
    if (child === undefined || child.#id !== id) return;
    enterNativeScope(child.#made, child);
    if (child.onexit !== undefined) ReflectApply(child.onexit, child, [exitCode, signalName(signal)]);
    leaveNativeScope(false);
  }

  spawn(
    file: string,
    args: string[] | undefined,
    cwd: string | null | undefined,
    envPairs: string[] | undefined,
    stdio: StdioEntry[],
    flags: number,
    uid?: number | null,
    gid?: number | null,
    worker?: boolean,
  ): number {
    LibuvStreamWrap.serve(Process.ended);
    const streams: number[] = [];
    for (let i = 0; i < stdio.length; i++) {
      const { type, handle, fd } = stdio[i];
      switch (type) {
        case 'ignore':
          ArrayPrototypePush(streams, kIgnored, 0);
          break;
        case 'pipe':
        case 'overlapped':
          ArrayPrototypePush(streams, kPiped, LibuvStreamWrap.idOf(handle as LibuvStreamWrap));
          break;
        case 'wrap':
          ArrayPrototypePush(streams, kDescriptor, (handle as { readonly fd: number }).fd);
          break;
        default:
          ArrayPrototypePush(streams, kDescriptor, fd as number);
      }
    }
    const { 0: id, 1: pid } = spawn(file, args === undefined ? [file] : asTexts(args), cwd ?? '', envPairs ?? getEnvPairs(), streams, [
      flags & constants.kProcessFlagDetached, uid ?? -1, gid ?? -1, worker === true ? 1 : 0,
    ]);
    if (id < 0) return id;
    this.#id = id;
    this.pid = pid;
    children[id & kSlots] = this;
    if (!this.#refed) setRef(id, false);
    return 0;
  }

  kill(signal: number): number {
    // libuv's ESRCH: there is none.
    return this.#id === 0 ? -3 : kill(this.pid as number, signal);
  }

  close(callback?: () => void): void {
    if (this.#closed) return;
    this.#closed = true;
    if (this.#id !== 0) {
      children[this.#id & kSlots] = undefined;
      close(this.#id);
      this.#id = 0;
    }
    if (callback !== undefined) setImmediate(callback);
    destroyNativeResource(this.#made);
  }

  ref(): void {
    this.#refed = true;
    if (this.#id !== 0) setRef(this.#id, true);
  }

  unref(): void {
    this.#refed = false;
    if (this.#id !== 0) setRef(this.#id, false);
  }

  hasRef(): boolean {
    return this.#refed && !this.#closed;
  }

  getAsyncId(): number {
    return this.#made.asyncId;
  }

  getProviderType(): string {
    return 'PROCESSWRAP';
  }
}

/** This program's environment as `NAME=value`. */
function getEnvPairs(): string[] {
  const { env } = process;
  const pairs: string[] = [];
  for (const name in env) ArrayPrototypePush(pairs, `${name}=${env[name]}`);
  return pairs;
}

interface SpawnSyncOptions {
  file: string;
  args: string[];
  cwd?: string | null;
  envPairs: string[];
  stdio: StdioEntry[];
  detached?: boolean;
  uid?: number | null;
  gid?: number | null;
  timeout?: number | null;
  maxBuffer?: number | null;
  killSignal?: number | null;
}

interface SpawnSyncResult {
  /** A number, of which `internal/child_process` makes an error. */
  error?: number | Error;
  status: number | null;
  signal: string | null;
  output: (Buffer | string | null)[] | null;
  pid: number;
  stdout?: Buffer | string | null;
  stderr?: Buffer | string | null;
}

/** `spawn_sync.spawn`. */
function spawnSync(options: SpawnSyncOptions): SpawnSyncResult {
  const streams: number[] = [];
  const inputs: (Uint8Array | undefined)[] = [];
  for (let i = 0; i < options.stdio.length; i++) {
    const { type, fd, readable, writable, input, handle } = options.stdio[i];
    let bytes: Uint8Array | undefined;
    if (type === 'ignore') {
      ArrayPrototypePush(streams, kIgnored, 0);
    } else if (type === 'pipe' || type === 'overlapped') {
      ArrayPrototypePush(streams, kPiped, (readable ? 1 : 0) | (writable ? 2 : 0));
      if (input) bytes = new Uint8Array(input.buffer, input.byteOffset, input.byteLength);
    } else {
      ArrayPrototypePush(streams, kDescriptor, type === 'wrap' ? (handle as { readonly fd: number }).fd : fd as number);
    }
    ArrayPrototypePush(inputs, bytes);
  }
  const outcome = hostSpawnSync(options.file, asTexts(options.args), options.cwd ?? '', options.envPairs, streams, inputs, [
    options.detached ? 1 : 0, options.uid ?? -1, options.gid ?? -1,
    options.timeout ?? 0, options.maxBuffer ?? 0, options.killSignal ?? 15,
  ]);
  const pid = outcome[0] as number;
  const exitCode = outcome[1] as number;
  const signal = outcome[2] as number;
  const error = outcome[3] as number;
  const result = {} as SpawnSyncResult;
  if (error !== 0) result.error = error;
  result.status = exitCode >= 0 && signal === 0 ? exitCode : null;
  result.signal = signal === 0 ? null : signalName(signal);
  result.output = null;
  if (exitCode >= 0) {
    result.output = [];
    for (let i = 4; i < outcome.length; i++) {
      const bytes = outcome[i] as ArrayBuffer | null;
      ArrayPrototypePush(result.output, bytes === null ? null : Buffer.from(bytes));
    }
  }
  result.pid = pid;
  return result;
}

const processWrap = { Process, constants, getEnvPairs };
const spawnSyncBinding = { spawn: spawnSync };

export default processWrap;

export { Process, constants, getEnvPairs, spawnSync, spawnSyncBinding, processWrap as 'module.exports' };
export type { SpawnSyncOptions, SpawnSyncResult, StdioEntry };
