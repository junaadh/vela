// Ported from Node.js v26.12.1, src/stream_pipe.cc and the stream half of node_file.cc's FileHandle
// (MIT: see crates/vela-node/LICENSE). `internalBinding('stream_pipe')`: a file is written to a stream
// handle, without JavaScript's streams between them.

import {
  destroyNativeResource,
  enterNativeScope,
  leaveNativeScope,
  newNativeResource,
} from 'node:internal/async_hooks';
import { UV_EOF } from 'node:internal/uv';
import { close, FSReqCallback, kUsePromises, read } from 'vela:node/fs_binding';
import {
  kArrayBufferOffset,
  kReadBytesOrError,
  ShutdownWrap,
  streamBaseState,
  type StreamHandle,
} from 'vela:node/stream_wrap';

const { MathMin, ReflectApply, Uint8Array } = primordials;
const { setNativeImmediate } = internalBinding('vela_loop');

/** How much is read at once, and how many writes may wait while more is read. */
const kChunk = 65536;
const kMaxPending = 2;

/** What a pipe reads of a file: `length` bytes from `offset`; -1 is all of it, from where it is. */
class FileSource<Owner> {
  readonly fd: number;
  /** Told of the end and of errors, which `streamBaseState` has. */
  onread: ((this: FileSource<Owner>) => void) | undefined;
  stream: Owner;
  #offset: number;
  #left: number;

  constructor(fd: number, offset: number, length: number, stream: Owner) {
    this.fd = fd;
    this.stream = stream;
    this.#offset = offset;
    this.#left = length;
  }

  close(): Promise<void> {
    return close(this.fd, kUsePromises);
  }

  /** Someone else closes it. */
  releaseFD(): number {
    return this.fd;
  }

  /** Reads the next piece, or tells of an error or of the end. */
  next(done: (status: number, bytes: Uint8Array | undefined) => void): void {
    const length = this.#left < 0 ? kChunk : MathMin(kChunk, this.#left);
    if (length === 0) {
      done(UV_EOF, undefined);
      return;
    }
    const buffer = new Uint8Array(length);
    const req = new FSReqCallback<number>();
    req.oncomplete = (error: (Error & { errno?: number }) | null, count?: number) => {
      if (error) {
        done(error.errno ?? UV_EOF, undefined);
      } else if (count === undefined || count === 0) {
        done(UV_EOF, undefined);
      } else {
        if (this.#left > 0) this.#left -= count;
        if (this.#offset >= 0) this.#offset += count;
        done(0, count === length ? buffer : new Uint8Array(buffer.buffer, 0, count));
      }
    };
    read(this.fd, buffer, 0, length, this.#offset, req);
  }

  /** Tells `onread` why there is no more. */
  end(status: number): void {
    streamBaseState[kReadBytesOrError] = status;
    streamBaseState[kArrayBufferOffset] = 0;
    this.onread?.();
  }
}

class StreamPipe<Owner> {
  source: FileSource<Owner>;
  sink: StreamHandle;
  onunpipe: ((this: StreamPipe<Owner>) => void) | undefined;
  oncomplete: ((this: StreamPipe<Owner>) => void) | undefined;
  #made = newNativeResource(this, 'STREAMPIPE');
  #closed = true;
  #reading = false;
  #ended = false;
  #pending = 0;

  constructor(source: FileSource<Owner>, sink: StreamHandle) {
    this.source = source;
    this.sink = sink;
  }

  start(): void {
    this.#closed = false;
    this.#pump();
  }

  isClosed(): boolean {
    return this.#closed;
  }

  pendingWrites(): number {
    return this.#pending;
  }

  #pump(): void {
    if (this.#reading || this.#closed || this.#ended || this.#pending >= kMaxPending) return;
    this.#reading = true;
    this.source.next((status, bytes) => {
      this.#reading = false;
      if (this.#closed) {
        // The file is closed once nothing reads it.
        this.#tellUnpiped();
      } else if (bytes === undefined) {
        this.#ended = true;
        this.source.end(status);
        if (this.#pending === 0) this.#finish();
      } else {
        this.#write(bytes);
      }
    });
  }

  #write(bytes: Uint8Array): void {
    this.#pending++;
    const result = this.sink.writeBuffer(null, bytes);
    if (typeof result === 'number') {
      this.#wrote(result);
      return;
    }
    result.oncomplete = (status) => this.#wrote(status);
    this.#pump();
  }

  #wrote(status: number): void {
    this.#pending--;
    if (this.#closed) {
      if (this.#pending === 0) this.#call(this.oncomplete);
    } else if (status !== 0) {
      this.unpipe();
    } else if (!this.#ended) {
      this.#pump();
    } else if (this.#pending === 0) {
      this.#finish();
    }
  }

  #finish(): void {
    this.sink.shutdown(new ShutdownWrap());
    this.unpipe();
  }

  unpipe(): void {
    if (this.#closed) return;
    this.#closed = true;
    if (!this.#reading) this.#tellUnpiped();
  }

  #tellUnpiped(): void {
    setNativeImmediate(() => {
      this.#call(this.onunpipe);
      destroyNativeResource(this.#made);
    });
  }

  #call(callback: ((this: StreamPipe<Owner>) => void) | undefined): void {
    if (callback === undefined) return;
    enterNativeScope(this.#made, this);
    ReflectApply(callback, this, []);
    leaveNativeScope(false);
  }
}

export { FileSource, StreamPipe };
