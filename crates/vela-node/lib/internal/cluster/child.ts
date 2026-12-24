// Ported from Node.js v26.12.1, lib/internal/cluster/child.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import EventEmitter, { type EventEmitter as EventEmitterInstance } from 'node:events';
import type { ClusterServerQuery, ListenHandle, Server } from 'node:net';
import path from 'node:path';
import { clearInterval, setInterval } from 'node:timers';
import assert from 'node:internal/assert';
import { symbols } from 'node:internal/async_hooks';
import Worker from 'node:internal/cluster/worker';
import { internal, sendHelper, type ClusterMessage } from 'node:internal/cluster/utils';
import { TIMEOUT_MAX } from 'node:internal/timers';

const {
  ArrayPrototypeJoin,
  FunctionPrototype,
  FunctionPrototypeCall,
  ObjectAssign,
  ReflectApply,
  SafeMap,
  SafeSet,
} = primordials;
const owner_symbol: typeof symbols.owner_symbol = symbols.owner_symbol;

type WorkerInstance = InstanceType<typeof Worker>;

/** A server that asks for a handle; a TLS one shares its ticket keys. */
interface ListeningServer extends Server {
  _getServerData?(): unknown;
  _setServerData?(data: unknown): void;
}

type Listen = (err: number, handle: ListenHandle | null) => void;

/** Which of the servers that listen on one address a handle is for. */
interface HandleIndex {
  indexesKey: string;
  index: number;
}

interface ClusterChild extends EventEmitterInstance {
  isWorker: true;
  isMaster: false;
  isPrimary: false;
  worker: WorkerInstance | null;
  Worker: typeof Worker;
  _setupWorker(): void;
  _getServer(obj: Server, options: ClusterServerQuery, cb: Listen): void;
}

const kNoFailure = 0;

const cluster = new EventEmitter() as ClusterChild;
const handles = new SafeMap<string, ListenHandle>();
const indexes = new SafeMap<string, { nextIndex: number; set: Set<number> }>();
const noop = FunctionPrototype as () => void;

cluster.isWorker = true;
cluster.isMaster = false; // Deprecated alias. Must be same as isPrimary.
cluster.isPrimary = false;
cluster.worker = null;
cluster.Worker = Worker;

cluster._setupWorker = function() {
  const worker = new Worker({
    id: +process.env.NODE_UNIQUE_ID! | 0,
    process: process,
    state: 'online',
  });

  cluster.worker = worker;

  process.once('disconnect', () => {
    worker.emit('disconnect');

    if (!worker.exitedAfterDisconnect) {
      // Unexpected disconnect, primary exited, or some such nastiness, so
      // worker exits immediately.
      process.exit(kNoFailure);
    }
  });

  process.on('internalMessage', internal(worker, onmessage));
  send({ act: 'online' });

  function onmessage(message: ClusterMessage, handle?: object | null): void {
    if (message.act === 'newconn')
      onconnection(message, handle as ListenHandle);
    else if (message.act === 'disconnect')
      FunctionPrototypeCall(_disconnect, worker, true);
  }
};

// `obj` is a net#Server or a dgram#Socket object.
cluster._getServer = function(obj: ListeningServer, options, cb) {
  let address = options.address;

  // Resolve unix socket paths to absolute paths
  if (options.port! < 0 && typeof address === 'string' &&
      process.platform !== 'win32')
    address = path.resolve(address);

  const indexesKey = ArrayPrototypeJoin(
    [
      address,
      options.port,
      options.addressType,
      options.fd,
    ], ':');

  let indexSet = indexes.get(indexesKey);

  if (indexSet === undefined) {
    indexSet = { nextIndex: 0, set: new SafeSet() };
    indexes.set(indexesKey, indexSet);
  }
  const index = indexSet.nextIndex++;
  indexSet.set.add(index);

  const message: ClusterMessage = {
    act: 'queryServer',
    index,
    data: null,
    ...options,
  };

  message.address = address;

  // Set custom data on handle (i.e. tls tickets key)
  if (obj._getServerData)
    message.data = obj._getServerData();

  send(message, (reply, handle) => {
    if (typeof obj._setServerData === 'function')
      obj._setServerData(reply.data);

    if (handle) {
      // Shared listen socket
      shared(reply, handle as ListenHandle, { indexesKey, index }, cb);
    } else {
      // Round-robin.
      rr(reply, { indexesKey, index }, cb);
    }
  });

  obj.once('listening', () => {
    // short-lived sockets might have been closed
    if (!indexes.has(indexesKey)) {
      return;
    }
    cluster.worker!.state = 'listening';
    const address = obj.address();
    message.act = 'listening';
    message.port = (address as { port?: number } | null)?.port || options.port;
    send(message);
  });
};

function removeIndexesKey(indexesKey: string, index: number): void {
  const indexSet = indexes.get(indexesKey);
  if (!indexSet) {
    return;
  }

  indexSet.set.delete(index);
  if (indexSet.set.size === 0) {
    indexes.delete(indexesKey);
  }
}

// Shared listen socket.
function shared(message: ClusterMessage, handle: ListenHandle, { indexesKey, index }: HandleIndex, cb: Listen): void {
  const key = message.key!;
  // Monkey-patch the close() method so we can keep track of when it's
  // closed. Avoids resource leaks when the handle is short-lived.
  const close = handle.close;

  handle.close = function(...args) {
    send({ act: 'close', key });
    handles.delete(key);
    removeIndexesKey(indexesKey, index);
    return ReflectApply(close, handle, args);
  };
  assert(handles.has(key) === false);
  handles.set(key, handle);
  cb(message.errno!, handle);
}

// Round-robin. Master distributes handles across workers.
function rr(message: ClusterMessage, { indexesKey, index }: HandleIndex, cb: Listen): void {
  if (message.errno)
    return cb(message.errno, null);

  let key = message.key;

  let fakeHandle: ReturnType<typeof setInterval> | null = null;

  function ref(): void {
    fakeHandle ||= setInterval(noop, TIMEOUT_MAX);
  }

  function unref(): void {
    if (fakeHandle) {
      clearInterval(fakeHandle);
      fakeHandle = null;
    }
  }

  function listen(_backlog: number): number {
    // TODO(bnoordhuis) Send a message to the primary that tells it to
    // update the backlog size. The actual backlog should probably be
    // the largest requested size by any worker.
    return 0;
  }

  function close(): void {
    // lib/net.js treats server._handle.close() as effectively synchronous.
    // That means there is a time window between the call to close() and
    // the ack by the primary process in which we can still receive handles.
    // onconnection() below handles that by sending those handles back to
    // the primary.
    if (key === undefined)
      return;
    unref();
    // If the handle is the last handle in process,
    // the parent process will delete the handle when worker process exits.
    // So it is ok if the close message get lost.
    // See the comments of https://github.com/nodejs/node/pull/46161
    send({ act: 'close', key });
    handles.delete(key);
    removeIndexesKey(indexesKey, index);
    key = undefined;
  }

  function getsockname(out: object): number {
    if (key)
      ObjectAssign(out, message.sockname);

    return 0;
  }

  // Faux handle. net.Server is not associated with handle,
  // so we control its state(ref or unref) by setInterval.
  const handle: ListenHandle = { close, listen, ref, unref };
  handle.ref();
  if (message.sockname) {
    handle.getsockname = getsockname;  // TCP handles only.
  }

  assert(handles.has(key!) === false);
  handles.set(key!, handle);
  cb(0, handle);
}

// Round-robin connection.
function onconnection(message: ClusterMessage, handle: ListenHandle): void {
  const key = message.key!;
  const server = handles.get(key);
  let accepted = server !== undefined;

  if (accepted && server![owner_symbol]) {
    const self = server![owner_symbol] as Server;
    if (self.maxConnections != null &&
        self._connections >= self.maxConnections &&
        !self.dropMaxConnection) {
      accepted = false;
    }
  }

  send({ ack: message.seq, accepted });

  if (accepted)
    FunctionPrototypeCall(server!.onconnection!, server!, 0, handle);
  else
    handle.close();
}

function send(message: ClusterMessage, cb?: (message: ClusterMessage, handle?: object | null) => void): boolean {
  return sendHelper(process, message, null, cb);
}

function _disconnect(this: WorkerInstance, primaryInitiated?: boolean): void {
  this.exitedAfterDisconnect = true;
  let waitingCount = 1;

  function checkWaitingCount(): void {
    waitingCount--;

    if (waitingCount === 0) {
      // If disconnect is worker initiated, wait for ack to be sure
      // exitedAfterDisconnect is properly set in the primary, otherwise, if
      // it's primary initiated there's no need to send the
      // exitedAfterDisconnect message
      if (primaryInitiated) {
        process.disconnect!();
      } else {
        send({ act: 'exitedAfterDisconnect' }, () => process.disconnect!());
      }
    }
  }

  for (const handle of handles.values()) {
    waitingCount++;

    if (handle[owner_symbol])
      (handle[owner_symbol] as Server).close(checkWaitingCount);
    else
      handle.close(checkWaitingCount);
  }

  handles.clear();
  checkWaitingCount();
}

// Extend generic Worker with methods specific to worker processes.
Worker.prototype.disconnect = function() {
  if (this.state !== 'disconnecting' && this.state !== 'destroying') {
    this.state = 'disconnecting';
    FunctionPrototypeCall(_disconnect, this);
  }

  return this;
};

Worker.prototype.destroy = function() {
  if (this.state === 'destroying')
    return;

  this.exitedAfterDisconnect = true;
  if (!this.isConnected()) {
    process.exit(kNoFailure);
  } else {
    this.state = 'destroying';
    send({ act: 'exitedAfterDisconnect' }, () => process.disconnect!());
    process.once('disconnect', () => process.exit(kNoFailure));
  }
};

export default cluster;
export { cluster as 'module.exports' };
export type { ClusterChild };
