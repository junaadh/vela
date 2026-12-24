// Ported from Node.js v26.12.1, lib/internal/cluster/worker.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import EventEmitter, { type EventEmitter as EventEmitterInstance } from 'node:events';
import { kEmptyObject } from 'node:internal/util';

const {
  FunctionPrototypeCall,
  ObjectSetPrototypeOf,
  ReflectApply,
} = primordials;

/** A worker's process: a child in the primary, `process` in the worker. */
interface WorkerProcess {
  readonly pid?: number;
  connected?: boolean;
  exitCode?: number | string | null;
  signalCode?: string | null;
  on(event: string, listener: VelaListener): unknown;
  once(event: string, listener: VelaListener): unknown;
  send?(...args: unknown[]): boolean;
  disconnect?(): void;
}

interface WorkerOptions {
  id?: number;
  process?: WorkerProcess;
  state?: string;
}

interface Worker extends EventEmitterInstance {
  exitedAfterDisconnect: boolean | undefined;
  state: string;
  id: number;
  process: WorkerProcess;
  kill(signal?: string | number): void;
  send(...args: unknown[]): boolean;
  isDead(): boolean;
  isConnected(): boolean | undefined;
  // Of the primary's workers and a worker's own: each side has its version.
  disconnect(): Worker;
  destroy(signal?: string | number): void;
}

interface WorkerConstructor {
  new (options?: WorkerOptions | null): Worker;
  (this: Worker | unknown, options?: WorkerOptions | null): Worker | void;
  readonly prototype: Worker;
}

// Common Worker implementation shared between the cluster primary and workers.
const Worker = function Worker(this: Worker, options?: WorkerOptions | null): Worker | void {
  if (!(this instanceof Worker))
    return new (Worker as WorkerConstructor)(options);

  FunctionPrototypeCall(EventEmitter, this);

  const { state, id, process }: WorkerOptions =
    options === null || typeof options !== 'object' ? kEmptyObject : options;

  this.exitedAfterDisconnect = undefined;

  this.state = state || 'none';
  this.id = id! | 0;

  if (process) {
    this.process = process;
    this.process.on('error', (code: unknown, signal: unknown) =>
      this.emit('error', code, signal),
    );
    this.process.on('message', (message: unknown, handle: unknown) =>
      this.emit('message', message, handle),
    );
  }
} as WorkerConstructor;

ObjectSetPrototypeOf(Worker.prototype, EventEmitter.prototype);
ObjectSetPrototypeOf(Worker, EventEmitter);

Worker.prototype.kill = function(...args) {
  ReflectApply(this.destroy, this, args);
};

Worker.prototype.send = function(...args) {
  return ReflectApply(this.process.send!, this.process, args);
};

Worker.prototype.isDead = function() {
  return this.process.exitCode != null || this.process.signalCode != null;
};

Worker.prototype.isConnected = function() {
  return this.process.connected;
};

export default Worker;
export { Worker as 'module.exports' };
export type { WorkerProcess };
