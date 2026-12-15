// Ported from Node.js v26.12.1, lib/internal/process/task_queues.js (MIT: see crates/vela-node/LICENSE).
// The microtask queue the prelude already runs. `events.addAbortListener` asks for this
// module when the signal is already aborted.

// Captured before the export: a function named `queueMicrotask` would hide the global.
const hostQueueMicrotask = queueMicrotask;

function enqueue(callback: () => void): void {
  hostQueueMicrotask(callback);
}

export { enqueue as queueMicrotask };
