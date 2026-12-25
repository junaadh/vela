// `internalBinding('heap_utils')` (src/heap_utils.cc) over the host's heap snapshots.

import fsBinding from 'vela:node/fs_binding';
import { checkWrite } from 'vela:node/permission';
import { heapSnapshot, requestHeapSnapshot } from 'vela:node/process';
import { diagnosticName } from 'vela:node/report';

const { TypedArrayPrototypeGetLength } = primordials;

/** What `getHeapSnapshotOptions` gives: whether to show internals, which Vela has none of, and numbers. */
type Options = Uint8Array;

export function takeHeapSnapshot(options: Options): Uint8Array {
  requestHeapSnapshot(options[1] !== 0);
  return heapSnapshot();
}

export function triggerHeapSnapshot(filename: string | Uint8Array | undefined, options: Options): string | Uint8Array {
  if (filename === undefined) {
    filename = diagnosticName('Heap', 'heapsnapshot');
    checkWrite(process.cwd());
  }
  const { O_CREAT, O_TRUNC, O_WRONLY } = fsBinding.constants;
  const fd = fsBinding.open(filename, O_WRONLY | O_CREAT | O_TRUNC, 0o600);
  try {
    const text = takeHeapSnapshot(options);
    const length = TypedArrayPrototypeGetLength(text);
    for (let written = 0; written < length;) {
      written += fsBinding.writeBuffer(fd, text, written, length - written, null);
    }
  } finally {
    fsBinding.close(fd);
  }
  return filename;
}

/** The native objects behind JavaScript's that `MemoryRetainer`s tell V8 of: Vela has none. */
export function buildEmbedderGraph(): object[] {
  return [];
}
