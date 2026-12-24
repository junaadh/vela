// Ported from Node.js v26.12.1, lib/cluster.js (MIT: see crates/vela-node/LICENSE).

import EventEmitter from 'node:events';
import { fork as cpFork, type ChildProcess } from 'node:child_process';
import { told } from 'node:internal/channel';
import { codes } from 'node:internal/errors';
import { validateObject } from 'node:internal/validators';

const {
  Number,
  ObjectAssign,
  ObjectKeys,
  String,
} = primordials;

export const SCHED_NONE = 1;
export const SCHED_RR = 2;

const envWorkerId = told.__VELA_CLUSTER_WORKER_ID;
export const isWorker = Boolean(envWorkerId);
export const isPrimary = !isWorker;
export const isMaster = isPrimary;

export interface ClusterSettings {
  execArgv?: string[];
  exec?: string;
  args?: string[];
  cwd?: string;
  serialization?: 'json' | 'advanced';
  silent?: boolean;
  stdio?: string | unknown[];
  uid?: number;
  gid?: number;
  inspectPort?: number | (() => number);
  windowsHide?: boolean;
}

export class Worker extends EventEmitter {
  id: number;
  process: ChildProcess;
  exitedAfterDisconnect = false;
  state = 'none';

  constructor(options: { id: number; process: ChildProcess }) {
    super();
    this.id = options.id;
    this.process = options.process;
  }

  send(
    message: unknown,
    sendHandle?: unknown,
    options?: unknown,
    callback?: (err: Error | null) => void,
  ): boolean {
    return this.process.send!(message, sendHandle, options, callback);
  }

  kill(signal?: string | number): void {
    this.exitedAfterDisconnect = true;
    this.process.kill(signal);
  }

  destroy(signal?: string | number): void {
    this.kill(signal);
  }

  disconnect(): this {
    this.exitedAfterDisconnect = true;
    this.process.disconnect!();
    return this;
  }

  isConnected(): boolean {
    return this.process.connected;
  }

  isDead(): boolean {
    return this.process.exitCode !== null || this.process.signalCode !== null;
  }
}

class Cluster extends EventEmitter {
  SCHED_NONE = SCHED_NONE;
  SCHED_RR = SCHED_RR;
  isWorker = isWorker;
  isPrimary = isPrimary;
  isMaster = isMaster;
  schedulingPolicy = SCHED_RR;
  settings: ClusterSettings = {};
  workers: Record<number, Worker> = {};
  worker: Worker | undefined = undefined;
  Worker = Worker;
  #nextId = 1;
  #initialized = false;

  constructor() {
    super();
    if (isWorker) {
      const id = Number(envWorkerId);
      const selfWorker = new Worker({
        id,
        process: process as unknown as ChildProcess,
      });
      selfWorker.state = 'online';
      this.worker = selfWorker;
      process.on('message', (msg: unknown) => {
        selfWorker.emit('message', msg);
      });
      process.on('disconnect', () => {
        selfWorker.state = 'disconnected';
        selfWorker.emit('disconnect');
      });
    }
  }

  setupPrimary(settings?: ClusterSettings): void {
    if (settings !== undefined) {
      validateObject(settings, 'settings');
    }
    this.settings = ObjectAssign({}, this.settings, settings ?? {});
    if (!this.settings.exec) {
      this.settings.exec = process.argv[1];
    }
    if (!this.settings.args) {
      this.settings.args = process.argv.slice(2);
    }
    if (!this.settings.execArgv) {
      this.settings.execArgv = process.execArgv;
    }
    this.#initialized = true;
    this.emit('setup', this.settings);
  }

  setupMaster(settings?: ClusterSettings): void {
    this.setupPrimary(settings);
  }

  fork(env?: Record<string, string | undefined>): Worker {
    if (!this.isPrimary) {
      throw new codes.ERR_INVALID_STATE('Cluster.fork() can only be called from the primary process');
    }
    if (!this.#initialized) {
      this.setupPrimary();
    }
    const id = this.#nextId++;
    const workerEnv = ObjectAssign({}, process.env, env ?? {}, {
      __VELA_CLUSTER_WORKER_ID: String(id),
    });
    const child = cpFork(this.settings.exec || process.argv[1], this.settings.args || [], {
      cwd: this.settings.cwd,
      env: workerEnv,
      execArgv: this.settings.execArgv,
      silent: this.settings.silent,
      serialization: this.settings.serialization,
    });
    const worker = new Worker({ id, process: child });
    this.workers[id] = worker;

    child.on('message', (msg: unknown) => {
      if (msg && typeof msg === 'object' && '__vela_cluster_internal' in msg) {
        const internal = msg as { __vela_cluster_internal: string; address?: unknown };
        if (internal.__vela_cluster_internal === 'listening') {
          worker.state = 'listening';
          worker.emit('listening', internal.address);
          this.emit('listening', worker, internal.address);
        }
        return;
      }
      worker.emit('message', msg);
      this.emit('message', worker, msg);
    });
    child.on('disconnect', () => {
      worker.state = 'disconnected';
      worker.emit('disconnect');
      this.emit('disconnect', worker);
    });
    child.on('exit', (code: number | null, signal: string | null) => {
      worker.state = 'dead';
      delete this.workers[id];
      worker.emit('exit', code, signal);
      this.emit('exit', worker, code, signal);
    });
    child.on('error', (err: Error) => {
      worker.emit('error', err);
    });

    process.nextTick(() => {
      worker.state = 'online';
      this.emit('fork', worker);
      worker.emit('online');
      this.emit('online', worker);
    });

    return worker;
  }

  disconnect(callback?: () => void): void {
    const ids = ObjectKeys(this.workers);
    if (ids.length === 0) {
      if (typeof callback === 'function') process.nextTick(callback);
      return;
    }
    let remaining = ids.length;
    const onDone = (): void => {
      remaining--;
      if (remaining === 0 && typeof callback === 'function') {
        callback();
      }
    };
    for (let i = 0; i < ids.length; i++) {
      const w = this.workers[Number(ids[i])];
      if (w) {
        w.once('exit', onDone);
        w.disconnect();
      } else {
        onDone();
      }
    }
  }
}

const cluster = new Cluster();

export default cluster;
export { cluster as 'module.exports' };
export const schedulingPolicy = cluster.schedulingPolicy;
export const settings = cluster.settings;
export const workers = cluster.workers;
export const worker = cluster.worker;
export const setupPrimary = cluster.setupPrimary.bind(cluster);
export const setupMaster = cluster.setupMaster.bind(cluster);
export const fork = cluster.fork.bind(cluster);
export const disconnect = cluster.disconnect.bind(cluster);
