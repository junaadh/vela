// Ported from Node.js v26.12.1, lib/internal/heap_utils.js (MIT: see crates/vela-node/LICENSE).

import { FastBuffer } from 'node:internal/buffer';
import { kEmptyObject } from 'node:internal/util';
import { validateBoolean, validateObject, validateSignalName } from 'node:internal/validators';
import { Readable } from 'node:stream';
import { triggerHeapSnapshot } from 'vela:node/heap_utils';
import { diagnosticName } from 'vela:node/report';

const {
  MathMin,
  TypedArrayPrototypeGetBuffer,
  TypedArrayPrototypeGetByteOffset,
  TypedArrayPrototypeGetLength,
  Uint8Array,
} = primordials;

export interface HeapSnapshotOptions {
  exposeInternals?: boolean;
  exposeNumericValues?: boolean;
}

/** `--heapsnapshot-signal` and `--diagnostic-dir` ('' without it). */
export function writeOnSignal(signal: string, diagnosticDir: string): void {
  validateSignalName(signal);
  process.on(signal, function doWriteHeapSnapshot() {
    const filename = diagnosticDir ? `${diagnosticDir}/${diagnosticName('Heap', 'heapsnapshot')}` : undefined;
    triggerHeapSnapshot(filename, getHeapSnapshotOptions());
  });
}

/** What V8 hands over at a time. */
const kChunkSize = 65536;

export function getHeapSnapshotOptions(options: HeapSnapshotOptions = kEmptyObject): Uint8Array {
  validateObject(options, 'options');
  const {
    exposeInternals = false,
    exposeNumericValues = false,
  } = options;
  validateBoolean(exposeInternals, 'options.exposeInternals');
  validateBoolean(exposeNumericValues, 'options.exposeNumericValues');
  return new Uint8Array([+exposeInternals, +exposeNumericValues]);
}

export class HeapSnapshotStream extends Readable {
  #text: Uint8Array | undefined;

  constructor(text: Uint8Array) {
    super({ autoDestroy: true });
    this.#text = text;
  }

  // As Node's handle does once it is started, all of it at once.
  _read(): void {
    const text = this.#text;
    if (text === undefined) return;
    this.#text = undefined;
    const buffer = TypedArrayPrototypeGetBuffer(text);
    const start = TypedArrayPrototypeGetByteOffset(text);
    const length = TypedArrayPrototypeGetLength(text);
    for (let at = 0; at < length; at += kChunkSize) {
      this.push(new FastBuffer(buffer, start + at, MathMin(kChunkSize, length - at)));
    }
    this.push(null);
  }

  _destroy(err: Error | null, callback: (error?: Error | null) => void): void {
    this.#text = undefined;
    callback(err);
  }
}
