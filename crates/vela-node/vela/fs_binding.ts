// Vela's own: Node's `internalBinding('fs')` (src/node_file.cc) as node:fs and its
// internals use it, over the host's calls (`vela:node/fs`, in Rust). Each call runs at once
// and throws Node's UVException when the system call fails, or, given an FSReqCallback,
// runs on the worker pool and calls its `oncomplete` (as libuv's threadpool and Node's
// AfterNoArgs/AfterInteger/... do), or, given `kUsePromises`, gives a promise. Paths may
// be strings or Buffers, as Node's BufferValue takes them; results are encoded as Node's
// StringBytes::Encode encodes them. Node's native recursive readdir is not here: node:fs
// reads a tree directory by directory, as Node itself does under the permission model.

import { Buffer } from 'node:buffer';
import {
  destroyNativeResource,
  enterNativeScope,
  failNativeScope,
  hidePromises,
  leaveNativeScope,
  newNativeResource,
} from 'node:internal/async_hooks';
import { UVException, systemError, uvErrmapGet } from 'node:internal/errors';
import { isArrayBufferView, isUint8Array } from 'node:internal/util/types';
import { validateInt32 } from 'node:internal/validators';
import { kDeserialize, kDiscard, kReceiver, kTransfer, kTransferList, type Transferred } from 'node:internal/worker/js_transferable';
import * as host from 'vela:node/fs';
import { refusal } from 'vela:node/refusal';

const {
  ArrayPrototypePush,
  ErrorCaptureStackTrace,
  Float64Array,
  FunctionPrototypeCall,
  MathTrunc,
  Number,
  NumberIsFinite,
  ObjectAssign,
  RangeError,
  ObjectIs,
  ObjectSetPrototypeOf,
  Promise,
  PromisePrototypeThen,
  PromiseReject,
  Symbol,
  TypeError,
  TypedArrayPrototypeSet,
  Uint8Array,
} = primordials;

const { setCompleted } = internalBinding('vela_loop');

/** What fs passes for a path once it is validated. */
type PathArg = string | Uint8Array;
/** A position as Node's GetOffset reads it: a number, a BigInt, else -1 (the file's own). */
type Position = number | bigint | null | undefined;

/**
 * Node's `kUsePromises`: in place of a request, asks for a promise. Node's is a symbol;
 * only node:fs's internals see it, so here it is the one instance of a class of its own.
 */
class UsePromises {
  readonly usePromises = true;
}
export const kUsePromises: UsePromises = new UsePromises();

/**
 * Node's FSReqCallback: the request an async call completes. `oncomplete` is called with
 * the request as `this`, with only the error when there is no value (as Node's
 * FSReqCallback::Resolve does for `undefined`).
 */
// Vela: `oncomplete` is declared as a method so that a request for a narrower value (say a
// directory's names alone) is also a request for the wider one the binding's general
// signature takes.
// eslint-disable-next-line @typescript-eslint/no-unsafe-declaration-merging
export interface FSReqCallback<T = unknown, C = unknown> {
  /**
   * Called with the request as `this` (a callback that reads `this` says what it needs of
   * it): with the error alone when the call failed, else with `null` and the value.
   */
  oncomplete(err: Error | null, value: T): void;
}
// eslint-disable-next-line @typescript-eslint/no-unsafe-declaration-merging
export class FSReqCallback<T = unknown, C = unknown> {
  /** What the caller keeps with the request (Node's JS sets it before the call). */
  declare context: C;
  readonly bigint: boolean;
  constructor(bigint?: boolean) {
    this.oncomplete = () => {};
    this.bigint = bigint === true;
  }
}

type Req<T> = FSReqCallback<T> | UsePromises | undefined;

/** An encoding name as node:buffer takes it, `'buffer'` for Buffers, or none (UTF-8). */
type Encoding = string | null | undefined;

/** Who and what a failure names: Node's UVException's `syscall`, `path` and `dest`. */
interface Site {
  syscall: string;
  path?: PathArg;
  dest?: PathArg;
  /** Whether a request the permission model refuses throws, as some of Node's do, and is not told. */
  throws?: boolean;
}

/**
 * Node's GetValidatedFd (src/util.cc): what every call on a descriptor checks first, as
 * fs's `getValidatedFd` checks it (an int32 of at least 0; -0 is 0).
 */
function getValidatedFd(fd: unknown): number {
  if (ObjectIs(fd, -0)) {
    return 0;
  }
  validateInt32(fd, 'fd', 0);
  return fd;
}

function pathString(path: PathArg): string {
  return typeof path === 'string' ? path : Buffer.from(path.buffer, path.byteOffset, path.byteLength).toString();
}

function uvError(errno: number, site: Site): Error {
  const name = uvErrmapGet(errno);
  const error = new UVException({
    errno,
    code: name === undefined ? 'UNKNOWN' : name[0],
    syscall: site.syscall,
    path: site.path === undefined ? undefined : pathString(site.path),
    dest: site.dest === undefined ? undefined : pathString(site.dest),
  });
  // Node's C++ makes it: no frame of its constructor. This module's own frames are
  // hidden as C++ ones are (the compiler gives `vela:node/*` no file).
  ErrorCaptureStackTrace(error, uvError);
  return error;
}

/** A sync call's failure (`ctx` filled in by the host) as the error Node throws. */
function throwIfFailed(ctx: VelaUVContext, site: Site): void {
  if (ctx.errno !== undefined) {
    throw uvError(ctx.errno, site);
  }
}

/**
 * Runs a call: at once when `req` is undefined; else on the pool, completing `req` or
 * the promise. `map` turns the host's value into Node's.
 */
function call<H, T>(req: Req<T>, site: Site,
                    now: (ctx: VelaUVContext) => H | undefined,
                    later: () => Promise<host.Outcome<H>>,
                    map: (value: H) => T | undefined): T | undefined | void | Promise<T | undefined> {
  if (req === undefined) {
    const ctx: VelaUVContext = {};
    // Node's C++ fills no JS object; this one must not reach Object.prototype (a test
    // there may define `errno` on it).
    ObjectSetPrototypeOf(ctx, null);
    const value = now(ctx);
    throwIfFailed(ctx, site);
    return map(value as H);
  }
  if (req instanceof UsePromises) {
    let started: Promise<host.Outcome<H>>;
    try {
      started = later();
    } catch (error) {
      return PromiseReject(refusal(error));
    }
    return PromisePrototypeThen(started, ({ 0: errno, 1: value }) => {
      if (errno !== 0) throw uvError(errno, site);
      return map(value as H);
    });
  }
  runAsRequest(req, later, ({ 0: errno, 1: value }) => complete(req, site, errno, value, map),
               (error) => {
                 if (site.throws) throw error;
                 FunctionPrototypeCall(req.oncomplete, req, error);
               });
}

/**
 * Starts a call on the pool. `finish` runs as Node's FSReqCallback calls back: from the loop, as
 * the FSREQCALLBACK async_hooks see in `req`, so that what it throws is an uncaught exception.
 * Inside the promise reaction it would only reject a promise nobody holds. `refused` is told of the
 * permission model's refusal before this returns, as in Node.
 */
function runAsRequest<O>(req: object, start: () => Promise<O>, finish: (outcome: O) => void,
                         refused: (error: Error) => void): void {
  const made = newNativeResource(req, 'FSREQCALLBACK');
  // Node's requests wait on no promise.
  hidePromises(true);
  let refusedWith: Error | undefined;
  try {
    let started: Promise<O>;
    try {
      started = start();
    } catch (error) {
      refusedWith = refusal(error);
    }
    if (refusedWith === undefined) PromisePrototypeThen(started!, (outcome) => setCompleted(() => {
      enterNativeScope(made, req);
      let failed = true;
      try {
        finish(outcome);
        failed = false;
      } finally {
        if (failed) failNativeScope();
        else leaveNativeScope(false);
        destroyNativeResource(made);
      }
    }));
  } finally {
    hidePromises(false);
  }
  if (refusedWith !== undefined) {
    destroyNativeResource(made);
    refused(refusedWith);
  }
}

function complete<H, T>(req: FSReqCallback<T>, site: Site, errno: number, value: H | undefined,
                        map: (value: H) => T | undefined): void {
  if (errno !== 0) {
    FunctionPrototypeCall(req.oncomplete, req, uvError(errno, site));
    return;
  }
  let result: T | undefined;
  try {
    result = map(value as H);
  } catch (err) {
    FunctionPrototypeCall(req.oncomplete, req, err as Error);
    return;
  }
  if (result === undefined) {
    FunctionPrototypeCall(req.oncomplete, req, null);
  } else {
    FunctionPrototypeCall(req.oncomplete, req, null, result);
  }
}

function same<T>(value: T): T {
  return value;
}

function nothing(): void {}

/** Node's StringBytes::Encode of a path the system gave as UTF-8. */
function encoded(text: string, encoding: Encoding): string | Buffer {
  if (encoding === 'buffer') return Buffer.from(text);
  if (encoding == null || encoding === 'utf8' || encoding === 'utf-8') return text;
  return Buffer.from(text).toString(encoding);
}

/** A view's bytes, as Node's C++ reads any ArrayBufferView. */
function bytesOf(view: ArrayBufferView): Uint8Array {
  return isUint8Array(view) ? view : new Uint8Array(view.buffer, view.byteOffset, view.byteLength);
}

function offsetOf(position: Position): number {
  if (typeof position === 'number') return position;
  if (typeof position === 'bigint') return Number(position);
  return -1;
}

const kFsStatsFieldsNumber = 18;

/** Node's `statValues` / `bigintStatValues` for one stat. */
function statArray(values: Float64Array, bigint: boolean): Float64Array | BigInt64Array {
  return bigint ? host.bigStat(values) : values;
}

/** The buffers' bytes as one Uint8Array. */
function joined(buffers: ArrayBufferView[]): Uint8Array {
  let length = 0;
  for (let i = 0; i < buffers.length; i++) length += buffers[i].byteLength;
  const all = new Uint8Array(length);
  let at = 0;
  for (let i = 0; i < buffers.length; i++) {
    const bytes = bytesOf(buffers[i]);
    TypedArrayPrototypeSet(all, bytes, at);
    at += bytes.length;
  }
  return all;
}

/** Copies `bytes` into the buffers in turn, as readv fills them. */
function scatter(bytes: Uint8Array, buffers: ArrayBufferView[]): number {
  let at = 0;
  for (let i = 0; i < buffers.length && at < bytes.length; i++) {
    const target = bytesOf(buffers[i]);
    const part = bytes.subarray(at, at + target.length);
    TypedArrayPrototypeSet(target, part, 0);
    at += part.length;
  }
  return at;
}

/**
 * src/util.cc's GetValidFileMode, which `access` and `copyFile` check their `mode` with: none is
 * 0, and a fraction goes.
 */
function fileMode(mode: unknown): number {
  if (typeof mode !== 'number') {
    if (mode === null || mode === undefined) return 0;
    throw ObjectAssign(new TypeError('mode must be int32 or null/undefined'), { code: 'ERR_INVALID_ARG_TYPE' });
  }
  if (!NumberIsFinite(mode)) throw ObjectAssign(new RangeError('mode is out of range'), { code: 'ERR_OUT_OF_RANGE' });
  const whole = MathTrunc(mode);
  if (whole < 0 || whole > 7) {
    throw ObjectAssign(new RangeError('mode is out of range: >= 0 && <= 7'), { code: 'ERR_OUT_OF_RANGE' });
  }
  return whole;
}

export function access(path: PathArg, mode: number): void;
export function access(path: PathArg, mode: number, req: FSReqCallback<void>): void;
export function access(path: PathArg, mode: number, req: UsePromises): Promise<void>;
export function access(path: PathArg, mode: number, req?: Req<void>) {
  const p = pathString(path);
  mode = fileMode(mode);
  return call(req, { syscall: 'access', path },
              (ctx) => host.access(p, mode, ctx), () => host.accessAsync(p, mode), nothing);
}

export function existsSync(path: PathArg): boolean {
  return host.existsSync(pathString(path));
}

export function open(path: PathArg, flags: number, mode: number): number;
export function open(path: PathArg, flags: number, mode: number, req: FSReqCallback<number>): void;
export function open(path: PathArg, flags: number, mode: number, req: UsePromises): Promise<number>;
export function open(path: PathArg, flags: number, mode: number, req?: Req<number>) {
  const p = pathString(path);
  return call(req, { syscall: 'open', path },
              (ctx) => host.open(p, flags, mode, ctx), () => host.openAsync(p, flags, mode), same);
}

export function close(fd: number): void;
export function close(fd: number, req: FSReqCallback<void>): void;
export function close(fd: number, req: UsePromises): Promise<void>;
export function close(fd: number, req?: Req<void>) {
  fd = getValidatedFd(fd);
  return call(req, { syscall: 'close' }, (ctx) => host.close(fd, ctx), () => host.closeAsync(fd), nothing);
}

let nextHandleAsyncId = 1;

/** Node's C++ `binding.FileHandle`: owns an open fd for `internal/fs/promises`. */
export class FileHandle {
  readonly fd: number;
  readonly #asyncId: number;
  constructor(fd: number) {
    this.fd = fd;
    this.#asyncId = nextHandleAsyncId++;
  }
  getAsyncId(): number {
    return this.#asyncId;
  }
  close(): Promise<void> {
    return close(this.fd, kUsePromises);
  }
  closeSync(): void {
    close(this.fd);
  }
  // It moves as it is, with the FileHandle of `fs/promises` that has it.
  [kReceiver](): FileHandle {
    return this;
  }
  [kTransferList](): unknown[] {
    return [];
  }
  [kTransfer](): Transferred {
    return { data: {}, deserializeInfo: 'internal/fs/promises:FileHandle' };
  }
  [kDeserialize](): void {}
  [kDiscard](): void {
    this.closeSync();
  }
}

export function openFileHandle(path: PathArg, flags: number, mode: number, req: UsePromises): Promise<FileHandle> {
  return PromisePrototypeThen(open(path, flags, mode, req), (fd) => new FileHandle(fd));
}

export function read(fd: number, buffer: ArrayBufferView, offset: number, length: number, position: Position): number;
export function read(fd: number, buffer: ArrayBufferView, offset: number, length: number, position: Position,
                     req: FSReqCallback<number>): void;
export function read(fd: number, buffer: ArrayBufferView, offset: number, length: number, position: Position,
                     req: UsePromises): Promise<number>;
export function read(fd: number, buffer: ArrayBufferView, offset: number, length: number, position: Position,
                     req?: Req<number>) {
  fd = getValidatedFd(fd);
  const bytes = bytesOf(buffer);
  const at = offsetOf(position);
  return call(req, { syscall: 'read' },
              (ctx) => host.read(fd, bytes, offset, length, at, ctx),
              () => host.readAsync(fd, length, at),
              (read: number | Uint8Array) => {
                if (typeof read === 'number') return read;
                TypedArrayPrototypeSet(bytes, read, offset);
                return read.length;
              });
}

export function readBuffers(fd: number, buffers: ArrayBufferView[], position: Position): number;
export function readBuffers(fd: number, buffers: ArrayBufferView[], position: Position,
                            req: FSReqCallback<number>): void;
export function readBuffers(fd: number, buffers: ArrayBufferView[], position: Position,
                            req: UsePromises): Promise<number>;
export function readBuffers(fd: number, buffers: ArrayBufferView[], position: Position, req?: Req<number>) {
  fd = getValidatedFd(fd);
  const at = offsetOf(position);
  let length = 0;
  for (let i = 0; i < buffers.length; i++) length += buffers[i].byteLength;
  return call(req, { syscall: 'read' },
              (ctx) => {
                const all = new Uint8Array(length);
                const read = host.read(fd, all, 0, length, at, ctx);
                return read === undefined ? undefined : all.subarray(0, read);
              },
              () => host.readAsync(fd, length, at),
              (bytes: Uint8Array) => scatter(bytes, buffers));
}

export function writeBuffer(fd: number, buffer: ArrayBufferView, offset: number, length: number,
                            position: Position): number;
export function writeBuffer(fd: number, buffer: ArrayBufferView, offset: number, length: number,
                            position: Position, req: FSReqCallback<number>): void;
export function writeBuffer(fd: number, buffer: ArrayBufferView, offset: number, length: number,
                            position: Position, req: UsePromises): Promise<number>;
export function writeBuffer(fd: number, buffer: ArrayBufferView, offset: number, length: number,
                            position: Position, req?: Req<number>) {
  fd = getValidatedFd(fd);
  return writeBytes(fd, bytesOf(buffer), offset, length, position, req);
}

function writeBytes(fd: number, bytes: Uint8Array, offset: number, length: number, position: Position,
                    req: Req<number>) {
  const at = offsetOf(position);
  return call(req, { syscall: 'write' },
              (ctx) => host.write(fd, bytes, offset, length, at, ctx),
              () => host.writeAsync(fd, bytes.slice(offset, offset + length), at),
              same);
}

export function writeBuffers(fd: number, buffers: ArrayBufferView[], position: Position): number;
export function writeBuffers(fd: number, buffers: ArrayBufferView[], position: Position,
                             req: FSReqCallback<number>): void;
export function writeBuffers(fd: number, buffers: ArrayBufferView[], position: Position,
                             req: UsePromises): Promise<number>;
export function writeBuffers(fd: number, buffers: ArrayBufferView[], position: Position, req?: Req<number>) {
  fd = getValidatedFd(fd);
  const bytes = joined(buffers);
  return writeBytes(fd, bytes, 0, bytes.length, position, req);
}

/** Node's WriteString: `text` encoded with `encoding`, at `position`. */
export function writeString(fd: number, text: string, position: Position, encoding: Encoding): number;
export function writeString(fd: number, text: string, position: Position, encoding: Encoding,
                            req: FSReqCallback<number>): void;
export function writeString(fd: number, text: string, position: Position, encoding: Encoding,
                            req: UsePromises): Promise<number>;
export function writeString(fd: number, text: string, position: Position, encoding: Encoding,
                            req?: Req<number>) {
  fd = getValidatedFd(fd);
  const bytes = Buffer.from(text, encoding ?? 'utf8');
  return writeBytes(fd, bytes, 0, bytes.length, position, req);
}

export function rename(from: PathArg, to: PathArg): void;
export function rename(from: PathArg, to: PathArg, req: FSReqCallback<void>): void;
export function rename(from: PathArg, to: PathArg, req: UsePromises): Promise<void>;
export function rename(from: PathArg, to: PathArg, req?: Req<void>) {
  const a = pathString(from);
  const b = pathString(to);
  return call(req, { syscall: 'rename', path: from, dest: to },
              (ctx) => host.rename(a, b, ctx), () => host.renameAsync(a, b), nothing);
}

export function ftruncate(fd: number, length: number): void;
export function ftruncate(fd: number, length: number, req: FSReqCallback<void>): void;
export function ftruncate(fd: number, length: number, req: UsePromises): Promise<void>;
export function ftruncate(fd: number, length: number, req?: Req<void>) {
  fd = getValidatedFd(fd);
  return call(req, { syscall: 'ftruncate' },
              (ctx) => host.ftruncate(fd, length, ctx), () => host.ftruncateAsync(fd, length), nothing);
}

export function rmdir(path: PathArg): void;
export function rmdir(path: PathArg, req: FSReqCallback<void>): void;
export function rmdir(path: PathArg, req: UsePromises): Promise<void>;
export function rmdir(path: PathArg, req?: Req<void>) {
  const p = pathString(path);
  return call(req, { syscall: 'rmdir', path, throws: true }, (ctx) => host.rmdir(p, ctx), () => host.rmdirAsync(p), nothing);
}

export function unlink(path: PathArg): void;
export function unlink(path: PathArg, req: FSReqCallback<void>): void;
export function unlink(path: PathArg, req: UsePromises): Promise<void>;
export function unlink(path: PathArg, req?: Req<void>) {
  const p = pathString(path);
  return call(req, { syscall: 'unlink', path }, (ctx) => host.unlink(p, ctx), () => host.unlinkAsync(p), nothing);
}

export function fsync(fd: number): void;
export function fsync(fd: number, req: FSReqCallback<void>): void;
export function fsync(fd: number, req: UsePromises): Promise<void>;
export function fsync(fd: number, req?: Req<void>) {
  fd = getValidatedFd(fd);
  return call(req, { syscall: 'fsync' }, (ctx) => host.fsync(fd, ctx), () => host.fsyncAsync(fd), nothing);
}

export function fdatasync(fd: number): void;
export function fdatasync(fd: number, req: FSReqCallback<void>): void;
export function fdatasync(fd: number, req: UsePromises): Promise<void>;
export function fdatasync(fd: number, req?: Req<void>) {
  fd = getValidatedFd(fd);
  return call(req, { syscall: 'fdatasync' },
              (ctx) => host.fdatasync(fd, ctx), () => host.fdatasyncAsync(fd), nothing);
}

export function mkdir(path: PathArg, mode: number, recursive: boolean): string | undefined;
export function mkdir(path: PathArg, mode: number, recursive: boolean,
                      req: FSReqCallback<string | undefined>): void;
export function mkdir(path: PathArg, mode: number, recursive: boolean,
                      req: UsePromises): Promise<string | undefined>;
export function mkdir(path: PathArg, mode: number, recursive: boolean, req?: Req<string | undefined>) {
  const p = pathString(path);
  return call(req, { syscall: 'mkdir', path, throws: true },
              (ctx) => host.mkdir(p, mode, recursive, ctx), () => host.mkdirAsync(p, mode, recursive),
              (first: string | undefined) => first);
}

type Names = (string | Buffer)[];

/** What a read of a folder's handle gives: each entry's name and `UV_DIRENT_*` type in turn. */
export type DirBatch = (string | Buffer | number)[] | null;

/** Node's `DirHandle` (src/node_dir.cc): an open folder, read some entries at a time. */
export class DirHandle {
  #id: number;
  #path: PathArg;

  constructor(id: number, path: PathArg) {
    this.#id = id;
    this.#path = path;
  }

  /** At most `bufferSize` entries, or `null` once there are no more. */
  read(encoding: Encoding, bufferSize: number): DirBatch;
  read(encoding: Encoding, bufferSize: number, req: FSReqCallback<DirBatch>): void;
  read(encoding: Encoding, bufferSize: number, req?: FSReqCallback<DirBatch>) {
    const id = this.#id;
    return call(req, { syscall: 'scandir', path: this.#path },
                (ctx) => host.dirRead(id, bufferSize, ctx), () => host.dirReadAsync(id, bufferSize),
                ({ 0: names, 1: types }): DirBatch => {
                  if (names.length === 0) return null;
                  const out: (string | Buffer | number)[] = [];
                  for (let i = 0; i < names.length; i++) ArrayPrototypePush(out, encoded(names[i], encoding), types[i]);
                  return out;
                });
  }

  close(): void;
  close(req: FSReqCallback<void>): void;
  close(req?: FSReqCallback<void>) {
    const id = this.#id;
    return call(req, { syscall: 'closedir', path: this.#path },
                (ctx) => host.dirClose(id, ctx), () => host.dirCloseAsync(id), nothing);
  }
}

/** Node's `internalBinding('fs_dir').opendir`. */
export function opendir(path: PathArg, req: FSReqCallback<DirHandle>): void;
export function opendir(path: PathArg): DirHandle;
export function opendir(path: PathArg, req?: FSReqCallback<DirHandle>) {
  const p = pathString(path);
  // Node's synchronous `opendir` names no path.
  return call(req, { syscall: 'opendir', path: req === undefined ? undefined : path },
              (ctx) => host.dirOpen(p, ctx), () => host.dirOpenAsync(p),
              (id): DirHandle => new DirHandle(id, path));
}

export function readdir(path: PathArg, encoding: Encoding,
                        withTypes: true): [Names, number[]];
export function readdir(path: PathArg, encoding: Encoding,
                        withTypes: false): Names;
export function readdir(path: PathArg, encoding: Encoding,
                        withTypes: boolean): Names | [Names, number[]];
export function readdir(path: PathArg, encoding: Encoding, withTypes: true,
                        req: FSReqCallback<[Names, number[]]>): void;
export function readdir(path: PathArg, encoding: Encoding, withTypes: true,
                        req: UsePromises): Promise<[Names, number[]]>;
export function readdir(path: PathArg, encoding: Encoding, withTypes: false,
                        req: FSReqCallback<Names>): void;
export function readdir(path: PathArg, encoding: Encoding, withTypes: false,
                        req: UsePromises): Promise<Names>;
export function readdir(path: PathArg, encoding: Encoding, withTypes: boolean,
                        req: FSReqCallback<Names | [Names, number[]]>): void;
export function readdir(path: PathArg, encoding: Encoding, withTypes: boolean,
                        req: UsePromises): Promise<Names | [Names, number[]]>;
export function readdir(path: PathArg, encoding: Encoding, withTypes: boolean,
                        req?: Req<Names | [Names, number[]]>) {
  const p = pathString(path);
  return call(req, { syscall: 'scandir', path },
              (ctx) => host.readdir(p, ctx), () => host.readdirAsync(p),
              ({ 0: names, 1: types }): Names | [Names, number[]] => {
                const out: Names = [];
                for (let i = 0; i < names.length; i++) ArrayPrototypePush(out, encoded(names[i], encoding));
                return withTypes ? [out, types] : out;
              });
}

function statCall(syscall: string, path: PathArg | undefined, bigint: boolean,
                  req: Req<Float64Array | BigInt64Array>, quietIfMissing: boolean,
                  now: (ctx: VelaUVContext) => Float64Array | undefined,
                  later: () => Promise<host.Outcome<Float64Array>>) {
  const site: Site = { syscall, path };
  // `undefined`: a missing entry under throwIfNoEntry: false.
  const map = (values: Float64Array | undefined) => (values === undefined ? undefined : statArray(values, bigint));
  if (!quietIfMissing) return call(req, site, now, later, map);
  // throwIfNoEntry: false: a missing entry (ENOENT, ENOTDIR) is `undefined`, not an error.
  const missing = (errno: number) => {
    const name = uvErrmapGet(errno);
    return name !== undefined && (name[0] === 'ENOENT' || name[0] === 'ENOTDIR');
  };
  if (req === undefined) {
    const ctx: VelaUVContext = {};
    const values = now(ctx);
    if (ctx.errno !== undefined && missing(ctx.errno)) return undefined;
    throwIfFailed(ctx, site);
    return map(values);
  }
  return call(req, site, now, () => PromisePrototypeThen(later(), (outcome: host.Outcome<Float64Array>) =>
    (missing(outcome[0]) ? [0] as host.Outcome<Float64Array> : outcome)), map);
}

export function fstat(fd: number, bigint: boolean | undefined, req?: undefined, shouldNotThrow?: boolean): Float64Array | BigInt64Array;
export function fstat(fd: number, bigint: boolean | undefined, req: FSReqCallback<Float64Array | BigInt64Array>): void;
export function fstat(fd: number, bigint: boolean | undefined, req: UsePromises): Promise<Float64Array | BigInt64Array>;
export function fstat(fd: number, bigint: boolean | undefined, req?: Req<Float64Array | BigInt64Array>, shouldNotThrow?: boolean) {
  fd = getValidatedFd(fd);
  // Node's FStat reads `shouldNotThrow` from the request's place, so it is never set.
  void shouldNotThrow;
  return statCall('fstat', undefined, bigint === true, req, false,
                  (ctx) => host.fstat(fd, ctx), () => host.fstatAsync(fd));
}

export function stat(path: PathArg, bigint: true, req: undefined, throwIfNoEntry?: boolean): BigInt64Array | undefined;
export function stat(path: PathArg, bigint: false, req: undefined, throwIfNoEntry?: boolean): Float64Array | undefined;
export function stat(path: PathArg, bigint: boolean | undefined, req?: undefined, throwIfNoEntry?: boolean): Float64Array | BigInt64Array | undefined;
export function stat(path: PathArg, bigint: boolean | undefined, req: FSReqCallback<Float64Array | BigInt64Array>, throwIfNoEntry?: boolean): void;
export function stat(path: PathArg, bigint: boolean | undefined, req: UsePromises, throwIfNoEntry?: boolean): Promise<Float64Array | BigInt64Array | undefined>;
export function stat(path: PathArg, bigint: boolean | undefined, req?: Req<Float64Array | BigInt64Array>, throwIfNoEntry?: boolean) {
  const p = pathString(path);
  return statCall('stat', path, bigint === true, req, throwIfNoEntry === false,
                  (ctx) => host.stat(p, ctx), () => host.statAsync(p));
}

export function lstat(path: PathArg, bigint: true, req: undefined, throwIfNoEntry?: boolean): BigInt64Array | undefined;
export function lstat(path: PathArg, bigint: false, req: undefined, throwIfNoEntry?: boolean): Float64Array | undefined;
export function lstat(path: PathArg, bigint: boolean | undefined, req?: undefined, throwIfNoEntry?: boolean): Float64Array | BigInt64Array | undefined;
export function lstat(path: PathArg, bigint: boolean | undefined, req: FSReqCallback<Float64Array | BigInt64Array>): void;
export function lstat(path: PathArg, bigint: boolean | undefined, req: UsePromises): Promise<Float64Array | BigInt64Array>;
export function lstat(path: PathArg, bigint: boolean | undefined, req?: Req<Float64Array | BigInt64Array>, throwIfNoEntry?: boolean) {
  const p = pathString(path);
  // Node's LStat honours throwIfNoEntry only when it runs at once.
  return statCall('lstat', path, bigint === true, req, req === undefined && throwIfNoEntry === false,
                  (ctx) => host.lstat(p, ctx), () => host.lstatAsync(p));
}

export function statfs(path: PathArg, bigint: boolean | undefined): Float64Array | BigInt64Array;
export function statfs(path: PathArg, bigint: boolean | undefined, req: FSReqCallback<Float64Array | BigInt64Array>): void;
export function statfs(path: PathArg, bigint: boolean | undefined, req: UsePromises): Promise<Float64Array | BigInt64Array>;
export function statfs(path: PathArg, bigint: boolean | undefined, req?: Req<Float64Array | BigInt64Array>) {
  const p = pathString(path);
  return statCall('statfs', path, bigint === true, req, false, (ctx) => host.statfs(p, ctx), () => host.statfsAsync(p));
}

export function readlink(path: PathArg, encoding: Encoding): string | Buffer;
export function readlink(path: PathArg, encoding: Encoding, req: FSReqCallback<string | Buffer>): void;
export function readlink(path: PathArg, encoding: Encoding, req: UsePromises): Promise<string | Buffer>;
export function readlink(path: PathArg, encoding: Encoding, req?: Req<string | Buffer>) {
  const p = pathString(path);
  return call(req, { syscall: 'readlink', path, throws: true },
              (ctx) => host.readlink(p, ctx), () => host.readlinkAsync(p), (target: string) => encoded(target, encoding));
}

/** Node's Symlink: an error names the target as `path` and the link as `dest`. */
export function symlink(target: PathArg, path: PathArg, flags: number): void;
export function symlink(target: PathArg, path: PathArg, flags: number, req: FSReqCallback<void>): void;
export function symlink(target: PathArg, path: PathArg, flags: number, req: UsePromises): Promise<void>;
export function symlink(target: PathArg, path: PathArg, flags: number, req?: Req<void>) {
  void flags; // UV_FS_SYMLINK_DIR and _JUNCTION only matter on Windows.
  const t = pathString(target);
  const p = pathString(path);
  return call(req, { syscall: 'symlink', path: target, dest: path, throws: true },
              (ctx) => host.symlink(t, p, ctx), () => host.symlinkAsync(t, p), nothing);
}

export function link(existing: PathArg, path: PathArg): void;
export function link(existing: PathArg, path: PathArg, req: FSReqCallback<void>): void;
export function link(existing: PathArg, path: PathArg, req: UsePromises): Promise<void>;
export function link(existing: PathArg, path: PathArg, req?: Req<void>) {
  const e = pathString(existing);
  const p = pathString(path);
  return call(req, { syscall: 'link', path: existing, dest: path },
              (ctx) => host.link(e, p, ctx), () => host.linkAsync(e, p), nothing);
}

export function chmod(path: PathArg, mode: number): void;
export function chmod(path: PathArg, mode: number, req: FSReqCallback<void>): void;
export function chmod(path: PathArg, mode: number, req: UsePromises): Promise<void>;
export function chmod(path: PathArg, mode: number, req?: Req<void>) {
  const p = pathString(path);
  return call(req, { syscall: 'chmod', path, throws: true }, (ctx) => host.chmod(p, mode, ctx), () => host.chmodAsync(p, mode), nothing);
}

export function fchmod(fd: number, mode: number): void;
export function fchmod(fd: number, mode: number, req: FSReqCallback<void>): void;
export function fchmod(fd: number, mode: number, req: UsePromises): Promise<void>;
export function fchmod(fd: number, mode: number, req?: Req<void>) {
  fd = getValidatedFd(fd);
  return call(req, { syscall: 'fchmod' }, (ctx) => host.fchmod(fd, mode, ctx), () => host.fchmodAsync(fd, mode), nothing);
}

export function chown(path: PathArg, uid: number, gid: number): void;
export function chown(path: PathArg, uid: number, gid: number, req: FSReqCallback<void>): void;
export function chown(path: PathArg, uid: number, gid: number, req: UsePromises): Promise<void>;
export function chown(path: PathArg, uid: number, gid: number, req?: Req<void>) {
  const p = pathString(path);
  return call(req, { syscall: 'chown', path },
              (ctx) => host.chown(p, uid, gid, ctx), () => host.chownAsync(p, uid, gid), nothing);
}

export function fchown(fd: number, uid: number, gid: number): void;
export function fchown(fd: number, uid: number, gid: number, req: FSReqCallback<void>): void;
export function fchown(fd: number, uid: number, gid: number, req: UsePromises): Promise<void>;
export function fchown(fd: number, uid: number, gid: number, req?: Req<void>) {
  fd = getValidatedFd(fd);
  return call(req, { syscall: 'fchown' },
              (ctx) => host.fchown(fd, uid, gid, ctx), () => host.fchownAsync(fd, uid, gid), nothing);
}

export function lchown(path: PathArg, uid: number, gid: number): void;
export function lchown(path: PathArg, uid: number, gid: number, req: FSReqCallback<void>): void;
export function lchown(path: PathArg, uid: number, gid: number, req: UsePromises): Promise<void>;
export function lchown(path: PathArg, uid: number, gid: number, req?: Req<void>) {
  const p = pathString(path);
  return call(req, { syscall: 'lchown', path },
              (ctx) => host.lchown(p, uid, gid, ctx), () => host.lchownAsync(p, uid, gid), nothing);
}

export function utimes(path: PathArg, atime: number, mtime: number): void;
export function utimes(path: PathArg, atime: number, mtime: number, req: FSReqCallback<void>): void;
export function utimes(path: PathArg, atime: number, mtime: number, req: UsePromises): Promise<void>;
export function utimes(path: PathArg, atime: number, mtime: number, req?: Req<void>) {
  const p = pathString(path);
  return call(req, { syscall: 'utime', path, throws: true },
              (ctx) => host.utimes(p, atime, mtime, ctx), () => host.utimesAsync(p, atime, mtime), nothing);
}

export function futimes(fd: number, atime: number, mtime: number): void;
export function futimes(fd: number, atime: number, mtime: number, req: FSReqCallback<void>): void;
export function futimes(fd: number, atime: number, mtime: number, req: UsePromises): Promise<void>;
export function futimes(fd: number, atime: number, mtime: number, req?: Req<void>) {
  fd = getValidatedFd(fd);
  return call(req, { syscall: 'futime' },
              (ctx) => host.futimes(fd, atime, mtime, ctx), () => host.futimesAsync(fd, atime, mtime), nothing);
}

export function lutimes(path: PathArg, atime: number, mtime: number): void;
export function lutimes(path: PathArg, atime: number, mtime: number, req: FSReqCallback<void>): void;
export function lutimes(path: PathArg, atime: number, mtime: number, req: UsePromises): Promise<void>;
export function lutimes(path: PathArg, atime: number, mtime: number, req?: Req<void>) {
  const p = pathString(path);
  return call(req, { syscall: 'lutime', path, throws: true },
              (ctx) => host.lutimes(p, atime, mtime, ctx), () => host.lutimesAsync(p, atime, mtime), nothing);
}

export function realpath(path: PathArg, encoding: Encoding): string | Buffer;
export function realpath(path: PathArg, encoding: Encoding, req: FSReqCallback<string | Buffer>): void;
export function realpath(path: PathArg, encoding: Encoding, req: UsePromises): Promise<string | Buffer>;
export function realpath(path: PathArg, encoding: Encoding, req?: Req<string | Buffer>) {
  const p = pathString(path);
  return call(req, { syscall: 'realpath', path },
              (ctx) => host.realpath(p, ctx), () => host.realpathAsync(p), (real: string) => encoded(real, encoding));
}

export function mkdtemp(prefix: PathArg, encoding: Encoding): string | Buffer;
export function mkdtemp(prefix: PathArg, encoding: Encoding, req: FSReqCallback<string | Buffer>): void;
export function mkdtemp(prefix: PathArg, encoding: Encoding, req: UsePromises): Promise<string | Buffer>;
export function mkdtemp(prefix: PathArg, encoding: Encoding, req?: Req<string | Buffer>) {
  const p = pathString(prefix);
  return call(req, { syscall: 'mkdtemp', path: `${p}XXXXXX` },
              (ctx) => host.mkdtemp(p, ctx), () => host.mkdtempAsync(p), (made: string) => encoded(made, encoding));
}

export function copyFile(src: PathArg, dest: PathArg, mode: number): void;
export function copyFile(src: PathArg, dest: PathArg, mode: number, req: FSReqCallback<void>): void;
export function copyFile(src: PathArg, dest: PathArg, mode: number, req: UsePromises): Promise<void>;
export function copyFile(src: PathArg, dest: PathArg, mode: number, req?: Req<void>) {
  const s = pathString(src);
  const d = pathString(dest);
  mode = fileMode(mode);
  return call(req, { syscall: 'copyfile', path: src, dest },
              (ctx) => host.copyFile(s, d, mode, ctx), () => host.copyFileAsync(s, d, mode), nothing);
}

/** Node's ReadFileUtf8: a path opened with `flags`, or a descriptor read from where it is. */
export function readFileUtf8(path: PathArg | number, flags: number): string {
  const ctx: VelaUVContext = {};
  if (typeof path === 'number') {
    const text = host.readFileUtf8Fd(path, ctx);
    throwIfFailed(ctx, { syscall: 'read' });
    return text as string;
  }
  const text = host.readFileUtf8(pathString(path), flags, ctx);
  // Node names the path only when it could not be opened.
  throwIfFailed(ctx, ctx.syscall === 'read' ? { syscall: 'read' } : { syscall: 'open', path });
  return text as string;
}

/** Node's WriteFileUtf8: to a path opened with `flags` and `mode`, or a descriptor. */
export function writeFileUtf8(path: PathArg | number, data: string, flags: number, mode: number): void {
  const ctx: VelaUVContext = {};
  if (typeof path === 'number') {
    host.writeFileUtf8Fd(path, data, ctx);
    throwIfFailed(ctx, { syscall: 'write' });
    return;
  }
  host.writeFileUtf8(pathString(path), data, flags, mode, ctx);
  // Node names the path only when it could not be opened.
  throwIfFailed(ctx, ctx.syscall === 'write' ? { syscall: 'write' } : { syscall: 'open', path });
}

export function internalModuleStat(path: PathArg): number {
  return host.internalModuleStat(pathString(path));
}

/** Node's RmSync, with its errors (ERR_FS_EISDIR is node:fs's to throw: -1 here). */
export function rmSync(path: PathArg, maxRetries: number, recursive: boolean, retryDelay: number): number {
  return host.rmSync(pathString(path), maxRetries, recursive, retryDelay);
}

/** Which kind of failure `vela-node/src/cp.rs` tells of. */
const enum CpFailure {
  None,
  System,
  Uv,
  Invalid,
  SymlinkToSubdirectory,
  Exists,
  Socket,
  Fifo,
  Unknown,
  DirToNonDir,
  NonDirToDir,
  IsDir,
}

/** The codes of those that are Node's own errors, by kind. */
const cpCodes = [
  '', '', '', 'ERR_FS_CP_EINVAL', 'ERR_FS_CP_SYMLINK_TO_SUBDIRECTORY', 'ERR_FS_CP_EEXIST', 'ERR_FS_CP_SOCKET',
  'ERR_FS_CP_FIFO_PIPE', 'ERR_FS_CP_UNKNOWN', 'ERR_FS_CP_DIR_TO_NON_DIR', 'ERR_FS_CP_NON_DIR_TO_DIR', 'ERR_FS_EISDIR',
];

/** Node's `CpError::ToException`: plain errors, as C++ makes them. */
function cpError({ 0: kind, 1: errno, 2: words, 3: syscall, 4: text }: host.CpOutcome): Error {
  if (kind === CpFailure.Uv) return uvError(errno, { syscall, path: text });
  const error = kind === CpFailure.System
    ? systemError(errno, words, syscall, text)
    : ObjectAssign(new Error(text), { code: cpCodes[kind] });
  ErrorCaptureStackTrace(error, cpError);
  return error;
}

function throwCpError(outcome: host.CpOutcome): void {
  if (outcome[0] !== CpFailure.None) throw cpError(outcome);
}

const cpOptions = (force: unknown, dereference: unknown, errorOnExist: unknown, verbatimSymlinks: unknown,
                   preserveTimestamps: unknown): number =>
  (force === true ? 1 : 0) | (dereference === true ? 2 : 0) | (errorOnExist === true ? 4 : 0) |
  (verbatimSymlinks === true ? 8 : 0) | (preserveTimestamps === true ? 16 : 0);

export function cpSyncCheckPaths(src: PathArg, dest: PathArg, dereference?: boolean, recursive?: boolean): void {
  throwCpError(host.cpCheckPaths(pathString(src), pathString(dest), dereference === true, recursive === true));
}

export function cpSyncOverrideFile(src: PathArg, dest: PathArg, mode?: number, preserveTimestamps?: boolean): void {
  throwCpError(host.cpOverrideFile(pathString(src), pathString(dest), fileMode(mode), preserveTimestamps === true));
}

export function cpSyncCopyDir(src: PathArg, dest: PathArg, force?: boolean, dereference?: boolean, errorOnExist?: boolean,
                              verbatimSymlinks?: boolean, preserveTimestamps?: boolean): void {
  const options = cpOptions(force, dereference, errorOnExist, verbatimSymlinks, preserveTimestamps);
  throwCpError(host.cpCopyDir(pathString(src), pathString(dest), options));
}

/** Node's CpDirJob: a whole directory in one trip to the pool. */
export class CpDirJob {
  /** The error, or the kind and path of an entry that cannot be copied. */
  ondone: (err: Error | null, specialFile?: 'socket' | 'fifo' | 'unknown', path?: string) => void = () => {};
  readonly #src: string;
  readonly #dest: string;
  readonly #options: number;
  readonly #mode: number;
  constructor(src: PathArg, dest: PathArg, force?: boolean, dereference?: boolean, errorOnExist?: boolean,
              verbatimSymlinks?: boolean, preserveTimestamps?: boolean, mode?: number) {
    this.#src = pathString(src);
    this.#dest = pathString(dest);
    this.#options = cpOptions(force, dereference, errorOnExist, verbatimSymlinks, preserveTimestamps);
    this.#mode = fileMode(mode);
  }

  run(): void {
    runAsRequest(this, () => host.cpCopyDirAsync(this.#src, this.#dest, this.#options, this.#mode), (outcome) => {
      const kind = outcome[0];
      if (kind === CpFailure.None) this.ondone(null);
      else if (kind === CpFailure.Socket) this.ondone(null, 'socket', outcome[4]);
      else if (kind === CpFailure.Fifo) this.ondone(null, 'fifo', outcome[4]);
      else if (kind === CpFailure.Unknown) this.ondone(null, 'unknown', outcome[4]);
      else this.ondone(cpError(outcome));
    }, (error) => this.ondone(error));
  }
}

/**
 * Node's ReadFileJob: open, fstat and read a file of up to `limit` bytes, then close it; a
 * larger file comes back open, with its size, for node:fs's chunked reader. Node does it
 * in one trip to the pool; here each step is a trip of its own.
 */
export class ReadFileJob<C = unknown> {
  /** What the caller keeps with the job (Node's JS sets it before `run`). */
  declare context: C;
  /** Called with the job as `this`: with the error alone when it failed. */
  ondone: (err: Error | null, buffer: Buffer, fd: number, size: number,
           closeErr?: Error) => void = () => {};
  readonly #path: PathArg;
  readonly #flags: number;
  readonly #limit: number;
  constructor(path: PathArg, flags: number, limit: number, trackFd?: boolean) {
    // Vela: there is no unmanaged-fd tracking for `trackFd` to ask for.
    void trackFd;
    this.#path = path;
    this.#flags = flags;
    this.#limit = limit < 0 ? 0 : limit;
  }

  /**
   * Starts the job: `undefined` (the permission model's refusal goes to `ondone`). As
   * Node's DoThreadPoolWork: open and fstat; a file larger than the limit comes back as
   * its open fd and size; else it is read to its size (to EOF when its size is unknown,
   * as 0 is) and closed. Vela: each step is a call of its own on the pool.
   */
  run(path: PathArg): undefined {
    void path;
    const opened = new FSReqCallback<number>();
    opened.oncomplete = (err, fd) => {
      if (err) {
        this.#fail(err);
        return;
      }
      const statted = new FSReqCallback<Float64Array | BigInt64Array>();
      statted.oncomplete = (err, stats) => {
        if (err) {
          this.#fail(err);
          closeQuietly(fd);
          return;
        }
        const regular = (Number(stats[1]) & constants.S_IFMT) === constants.S_IFREG;
        const size = regular ? Number(stats[8]) : 0;
        if (size > this.#limit) {
          // Too large to read in one go here: hand the fd back.
          FunctionPrototypeCall(this.ondone, this, null, undefined, fd, size, undefined);
          return;
        }
        this.#read(fd, size);
      };
      fstat(fd, false, statted);
    };
    open(this.#path, this.#flags, 0o666, opened);
    return undefined;
  }

  #fail(err: Error): void {
    FunctionPrototypeCall(this.ondone, this, err);
  }

  /** Reads `size` bytes (to EOF when `size` is 0), then closes `fd`. */
  #read(fd: number, size: number): void {
    let data = Buffer.allocUnsafe(size > 0 ? size : kUnknownSizeChunk);
    let length = 0;
    const finish = (error: Error | null) => {
      const closed = new FSReqCallback<void>();
      closed.oncomplete = (closeErr) => {
        if (error !== null) {
          this.#fail(error);
          return;
        }
        FunctionPrototypeCall(this.ondone, this, null, data.subarray(0, length), -1, undefined,
                              closeErr ?? undefined);
      };
      close(fd, closed);
    };
    const next = () => {
      if (length === data.length) {
        if (size > 0) {
          // Read all of the announced size.
          finish(null);
          return;
        }
        // A file that claims size 0 keeps growing until EOF.
        const grown = Buffer.allocUnsafe(data.length * 2);
        TypedArrayPrototypeSet(grown, data);
        data = grown;
      }
      const req = new FSReqCallback<number>();
      req.oncomplete = (err, bytesRead) => {
        if (err) {
          finish(err);
          return;
        }
        if (bytesRead === 0) {
          finish(null);
          return;
        }
        length += bytesRead;
        next();
      };
      read(fd, data, length, data.length - length, -1, req);
    };
    next();
  }
}

/** The first buffer for a file whose size is unknown (Node's kUnknownSizeChunk). */
const kUnknownSizeChunk = 64 * 1024;

/** Closes an fd whose close error nobody asks for (Node's CloseQuietly). */
function closeQuietly(fd: number): void {
  const req = new FSReqCallback<void>();
  req.oncomplete = () => {};
  close(fd, req);
}

/** Node's WriteFileJob: open, write all of `data` and close in one trip to the pool. */
export class WriteFileJob {
  ondone: (err: Error | null) => void = () => {};
  readonly #path: PathArg;
  readonly #flags: number;
  readonly #mode: number;
  readonly #data: Uint8Array;
  constructor(path: PathArg, flags: number, mode: number, data: ArrayBufferView) {
    this.#path = path;
    this.#flags = flags;
    this.#mode = mode;
    this.#data = bytesOf(data).slice();
  }

  run(path: PathArg): undefined {
    void path;
    const site: Site = { syscall: 'open', path: this.#path };
    runAsRequest(this, () => host.writeFileAsync(pathString(this.#path), this.#data, this.#flags, this.#mode),
                 ({ 0: errno }) => this.ondone(errno === 0 ? null : uvError(errno, site)),
                 (error) => this.ondone(error));
    return undefined;
  }
}

/** Node's `internalBinding('constants').fs`. */
export const constants: Readonly<Record<string, number>> = host.constants();
// Node's has no prototype (node_constants.cc makes it with a null one).
ObjectSetPrototypeOf(constants, null);

export { kFsStatsFieldsNumber };

/** The binding as one object: tests put functions of their own on it, which node:fs then calls. */
const binding = {
  kUsePromises,
  FSReqCallback,
  access,
  existsSync,
  open,
  close,
  FileHandle,
  openFileHandle,
  read,
  readBuffers,
  writeBuffer,
  writeBuffers,
  writeString,
  rename,
  ftruncate,
  rmdir,
  unlink,
  fsync,
  fdatasync,
  mkdir,
  DirHandle,
  opendir,
  readdir,
  fstat,
  stat,
  lstat,
  statfs,
  readlink,
  symlink,
  link,
  chmod,
  fchmod,
  chown,
  fchown,
  lchown,
  utimes,
  futimes,
  lutimes,
  realpath,
  mkdtemp,
  copyFile,
  readFileUtf8,
  writeFileUtf8,
  internalModuleStat,
  rmSync,
  cpSyncCheckPaths,
  cpSyncOverrideFile,
  cpSyncCopyDir,
  CpDirJob,
  ReadFileJob,
  WriteFileJob,
  constants,
  kFsStatsFieldsNumber,
};
export default binding;
