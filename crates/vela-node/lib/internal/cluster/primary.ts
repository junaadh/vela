// Ported from Node.js v26.12.1, lib/internal/cluster/primary.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import EventEmitter, { type EventEmitter as EventEmitterInstance } from 'node:events';
import { fork, type ChildProcess } from 'node:child_process';
import path from 'node:path';
import assert from 'node:internal/assert';
import RoundRobinHandle, { type Send } from 'node:internal/cluster/round_robin_handle';
import SharedHandle from 'node:internal/cluster/shared_handle';
import Worker from 'node:internal/cluster/worker';
import { internal, sendHelper, type ClusterMessage } from 'node:internal/cluster/utils';
import { codes } from 'node:internal/errors';
import { getInspectPort, isUsingInspector } from 'node:internal/util/inspector';

const {
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  ArrayPrototypeSome,
  ObjectKeys,
  ObjectValues,
  SafeMap,
  StringPrototypeStartsWith,
} = primordials;
const { ERR_SOCKET_BAD_PORT } = codes;

type WorkerInstance = InstanceType<typeof Worker>;

interface ClusterSettings {
  execArgv?: string[];
  exec?: string;
  args?: string[];
  cwd?: string;
  serialization?: 'json' | 'advanced';
  silent?: boolean;
  stdio?: string | unknown[];
  uid?: number;
  gid?: number;
  inspectPort?: number | (() => number) | null;
  windowsHide?: boolean;
}

interface ClusterPrimary extends EventEmitterInstance {
  isWorker: false;
  isMaster: true;
  isPrimary: true;
  Worker: typeof Worker;
  workers: Record<string, WorkerInstance>;
  settings: ClusterSettings;
  SCHED_NONE: number;
  SCHED_RR: number;
  schedulingPolicy: number;
  setupPrimary(options?: ClusterSettings): void;
  setupMaster(options?: ClusterSettings): void;
  fork(env?: Record<string, unknown>): WorkerInstance;
  disconnect(cb?: () => void): void;
}

const cluster = new EventEmitter() as ClusterPrimary;
const intercom = new EventEmitter();
const SCHED_NONE = 1;
const SCHED_RR = 2;

const handles = new SafeMap<string, RoundRobinHandle | SharedHandle>();
cluster.isWorker = false;
cluster.isMaster = true; // Deprecated alias. Must be same as isPrimary.
cluster.isPrimary = true;
cluster.Worker = Worker;
cluster.workers = {};
cluster.settings = {};
cluster.SCHED_NONE = SCHED_NONE;  // Leave it to the operating system.
cluster.SCHED_RR = SCHED_RR;      // Primary distributes connections.

let ids = 0;
let initialized = false;

function policyOf(name: string | undefined): number {
  if (name === 'rr') return SCHED_RR;
  if (name === 'none') return SCHED_NONE;
  // Round-robin doesn't perform well on
  // Windows due to the way IOCP is wired up.
  return process.platform === 'win32' ? SCHED_NONE : SCHED_RR;
}

// XXX(bnoordhuis) Fold cluster.schedulingPolicy into cluster.settings?
let schedulingPolicy = policyOf(process.env.NODE_CLUSTER_SCHED_POLICY);

cluster.schedulingPolicy = schedulingPolicy;

cluster.setupPrimary = function(options) {
  const settings = {
    args: ArrayPrototypeSlice(process.argv, 2),
    exec: process.argv[1],
    execArgv: process.execArgv,
    silent: false,
    ...cluster.settings,
    ...options,
  };

  // Tell V8 to write profile data for each process to a separate file.
  // Without --logfile=v8-%p.log, everything ends up in a single, unusable
  // file. (Unusable because what V8 logs are memory addresses and each
  // process has its own memory mappings.)
  if (ArrayPrototypeSome(settings.execArgv,
                         (s) => StringPrototypeStartsWith(s, '--prof')) &&
      !ArrayPrototypeSome(settings.execArgv,
                          (s) => StringPrototypeStartsWith(s, '--logfile='))) {
    settings.execArgv = [...settings.execArgv, '--logfile=v8-%p.log'];
  }

  cluster.settings = settings;

  if (initialized === true) {
    process.nextTick(setupSettingsNT, settings);
    return;
  }

  initialized = true;
  schedulingPolicy = cluster.schedulingPolicy;  // Freeze policy.
  assert(schedulingPolicy === SCHED_NONE || schedulingPolicy === SCHED_RR,
         `Bad cluster.schedulingPolicy: ${schedulingPolicy}`);

  process.nextTick(setupSettingsNT, settings);

  // Vela: Node listens here for a worker's debugger, which Vela has none of.
};

// Deprecated alias must be same as setupPrimary
cluster.setupMaster = cluster.setupPrimary;

function setupSettingsNT(settings: ClusterSettings): void {
  cluster.emit('setup', settings);
}

function createWorkerProcess(id: number, env?: Record<string, unknown>): ChildProcess {
  const workerEnv = { ...process.env, ...env, NODE_UNIQUE_ID: `${id}` };
  const execArgv = [...cluster.settings.execArgv!];

  if (cluster.settings.inspectPort === null) {
    throw new ERR_SOCKET_BAD_PORT('Port', null, true);
  }
  if (isUsingInspector(cluster.settings.execArgv)) {
    ArrayPrototypePush(execArgv, `--inspect-port=${getInspectPort(cluster.settings.inspectPort)}`);
  }

  return fork(cluster.settings.exec!, cluster.settings.args, {
    cwd: cluster.settings.cwd,
    env: workerEnv,
    serialization: cluster.settings.serialization,
    silent: cluster.settings.silent,
    windowsHide: cluster.settings.windowsHide,
    execArgv: execArgv,
    stdio: cluster.settings.stdio,
    gid: cluster.settings.gid,
    uid: cluster.settings.uid,
  });
}

function removeWorker(worker: WorkerInstance): void {
  assert(worker);
  delete cluster.workers[worker.id];

  if (ObjectKeys(cluster.workers).length === 0) {
    assert(handles.size === 0, 'Resource leak detected.');
    intercom.emit('disconnect');
  }
}

function removeHandlesForWorker(worker: WorkerInstance): void {
  assert(worker);

  for (const { 0: key, 1: handle } of handles) {
    if (handle.remove(worker))
      handles.delete(key);
  }
}

cluster.fork = function(env) {
  cluster.setupPrimary();
  const id = ++ids;
  const workerProcess = createWorkerProcess(id, env);
  const worker = new Worker({
    id: id,
    process: workerProcess,
  });

  worker.on('message', function(this: WorkerInstance, message: unknown, handle: unknown) {
    cluster.emit('message', this, message, handle);
  });

  worker.process.once('exit', (exitCode: number | null, signalCode: string | null) => {
    /*
     * Remove the worker from the workers list only
     * if it has disconnected, otherwise we might
     * still want to access it.
     */
    if (!worker.isConnected()) {
      removeHandlesForWorker(worker);
      removeWorker(worker);
    }

    worker.exitedAfterDisconnect = !!worker.exitedAfterDisconnect;
    worker.state = 'dead';
    worker.emit('exit', exitCode, signalCode);
    cluster.emit('exit', worker, exitCode, signalCode);
  });

  worker.process.once('disconnect', () => {
    /*
     * Now is a good time to remove the handles
     * associated with this worker because it is
     * not connected to the primary anymore.
     */
    removeHandlesForWorker(worker);

    /*
     * Remove the worker from the workers list only
     * if its process has exited. Otherwise, we might
     * still want to access it.
     */
    if (worker.isDead())
      removeWorker(worker);

    worker.exitedAfterDisconnect = !!worker.exitedAfterDisconnect;
    worker.state = 'disconnected';
    worker.emit('disconnect');
    cluster.emit('disconnect', worker);
  });

  worker.process.on('internalMessage', internal(worker, onmessage));
  process.nextTick(emitForkNT, worker);
  cluster.workers[worker.id] = worker;
  return worker;
};

function emitForkNT(worker: WorkerInstance): void {
  cluster.emit('fork', worker);
}

cluster.disconnect = function(cb) {
  const workers = ObjectValues(cluster.workers);

  if (workers.length === 0) {
    process.nextTick(() => intercom.emit('disconnect'));
  } else {
    for (const worker of workers) {
      if (worker.isConnected()) {
        worker.disconnect();
      }
    }
  }

  if (typeof cb === 'function')
    intercom.once('disconnect', cb);
};

const methodMessageMapping: Record<string, (worker: WorkerInstance, message: ClusterMessage) => void> = {
  close,
  exitedAfterDisconnect,
  listening,
  online,
  queryServer,
};

function onmessage(this: unknown, message: ClusterMessage): void {
  const worker = this as WorkerInstance;

  const fn = methodMessageMapping[message.act!];

  if (typeof fn === 'function')
    fn(worker, message);
}

function online(worker: WorkerInstance): void {
  worker.state = 'online';
  worker.emit('online');
  cluster.emit('online', worker);
}

function exitedAfterDisconnect(worker: WorkerInstance, message: ClusterMessage): void {
  worker.exitedAfterDisconnect = true;
  send(worker, { ack: message.seq });
}

function queryServer(worker: WorkerInstance, message: ClusterMessage): void {
  // Stop processing if worker already disconnecting
  if (worker.exitedAfterDisconnect)
    return;

  const key = `${message.address}:${message.port}:${message.addressType}:` +
              `${message.fd}` + (message.port === 0 ? `:${message.index}` : '');
  const cachedHandle = handles.get(key);
  let handle: RoundRobinHandle | SharedHandle | undefined;
  if (cachedHandle && !cachedHandle.has(worker)) {
    handle = cachedHandle;
  }

  if (handle === undefined) {
    let address = message.address;

    // Find shortest path for unix sockets because of the ~100 byte limit
    if (message.port! < 0 && typeof address === 'string' &&
        process.platform !== 'win32') {
      const full = address;

      address = path.relative(process.cwd(), full);

      if (full.length < address.length)
        address = full;
    }

    // Vela: a worker's dgram sockets are its own, so only servers are asked for.
    if (schedulingPolicy !== SCHED_RR) {
      handle = new SharedHandle(key, address, message);
    } else {
      handle = new RoundRobinHandle(key, address, message);
    }

    if (!cachedHandle) {
      handles.set(key, handle);
    }
  }

  handle.data ||= message.data;

  // Set custom server data
  const reply: Send = (errno, reply, serverHandle) => {
    if (!errno) {
      handles.set(key, handle);  // Update in case it was replaced.
    }
    const { data } = handles.get(key)!;
    if (!cachedHandle && errno) {
      handles.delete(key);
    }

    send(worker, {
      errno,
      key,
      ack: message.seq,
      data,
      ...reply,
    }, serverHandle);
  };
  handle.add(worker, reply);
}

function listening(worker: WorkerInstance, message: ClusterMessage): void {
  const info = {
    addressType: message.addressType,
    address: message.address,
    port: message.port,
    fd: message.fd,
  };

  worker.state = 'listening';
  worker.emit('listening', info);
  cluster.emit('listening', worker, info);
}

// Server in worker is closing, remove from list. The handle may have been
// removed by a prior call to removeHandlesForWorker() so guard against that.
function close(worker: WorkerInstance, message: ClusterMessage): void {
  const key = message.key!;
  const handle = handles.get(key);

  if (handle && handle.remove(worker))
    handles.delete(key);
}

function send(worker: WorkerInstance, message: ClusterMessage, handle?: object | null): boolean {
  return sendHelper(worker.process, message, handle);
}

// Extend generic Worker with methods specific to the primary process.
Worker.prototype.disconnect = function() {
  this.exitedAfterDisconnect = true;
  send(this, { act: 'disconnect' });
  removeHandlesForWorker(this);
  removeWorker(this);
  return this;
};

Worker.prototype.destroy = function(signo) {
  const signal = signo || 'SIGTERM';
  (this.process as ChildProcess).kill(signal);
};

export default cluster;
export { cluster as 'module.exports' };
export type { ClusterPrimary, ClusterSettings };
