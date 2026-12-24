// Ported from Node.js v26.12.1, lib/internal/cluster/round_robin_handle.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import net from 'node:net';
import type { Server } from 'node:net';
import assert from 'node:internal/assert';
import { sendHelper, type ClusterMessage } from 'node:internal/cluster/utils';
import type Worker from 'node:internal/cluster/worker';
import { append, init, isEmpty, peek, remove, type Linked } from 'node:internal/linkedlist';
import type { Pipe } from 'vela:node/pipe_wrap';
import type { SocketName } from 'vela:node/stream_wrap';
import { constants, type TCP } from 'vela:node/tcp_wrap';

const {
  Boolean,
  SafeMap,
} = primordials;

type WorkerInstance = InstanceType<typeof Worker>;
type StreamHandle = TCP | Pipe;
/** Tells a worker what came of its request: an error, what else to say, and a handle to listen on. */
type Send = (errno: number | null | undefined, reply: ClusterMessage | null, handle?: object | null) => void;

class RoundRobinHandle {
  key: string;
  all = new SafeMap<number, WorkerInstance>();
  free = new SafeMap<number, WorkerInstance>();
  handles: Linked = init({ __proto__: null } as Linked);
  handle: StreamHandle | null = null;
  server: Server | null;
  data: unknown = undefined;

  constructor(
    key: string,
    address: string | null | undefined,
    { port, fd, flags, backlog, readableAll, writableAll }: ClusterMessage,
  ) {
    this.key = key;
    const server = this.server = net.createServer(() => assert.fail());

    if (fd! >= 0)
      server.listen({ fd, backlog });
    else if (port! >= 0) {
      server.listen({
        port,
        host: address,
        // Currently, net module only supports `ipv6Only` option in `flags`.
        ipv6Only: Boolean(flags! & constants.UV_TCP_IPV6ONLY),
        backlog,
      });
    } else
      server.listen({
        path: address,
        backlog,
        readableAll,
        writableAll,
      });  // UNIX socket path.
    server.once('listening', () => {
      this.handle = server._handle as StreamHandle;
      this.handle.onconnection = (err: number, handle?: object) => this.distribute(err, handle as StreamHandle | undefined);
      server._handle = null;
      this.server = null;
    });
  }

  add(worker: WorkerInstance, send: Send): void {
    assert(this.all.has(worker.id) === false);
    this.all.set(worker.id, worker);

    const done = (): void => {
      const handle = this.handle!;
      if ('getsockname' in handle) {
        const out: SocketName = {};
        handle.getsockname(out);
        // TODO(bnoordhuis) Check err.
        send(null, { sockname: out }, null);
      } else {
        send(null, null, null);  // UNIX socket.
      }

      this.handoff(worker);  // In case there are connections pending.
    };

    if (this.server === null)
      return done();

    // Still busy binding.
    this.server.once('listening', done);
    this.server.once('error', (err: Error & { errno?: number }) => {
      send(err.errno, null);
    });
  }

  remove(worker: WorkerInstance): boolean {
    const existed = this.all.delete(worker.id);

    if (!existed)
      return false;

    this.free.delete(worker.id);

    if (this.all.size !== 0)
      return false;

    while (!isEmpty(this.handles)) {
      const handle = peek(this.handles) as Linked & StreamHandle;
      handle.close();
      remove(handle);
    }

    this.handle!.close();
    this.handle = null;
    return true;
  }

  distribute(err: number, handle?: StreamHandle): void {
    // If `accept` fails just skip it (handle is undefined)
    if (err) {
      return;
    }
    append(this.handles, handle as Linked & StreamHandle);
    const { value: workerEntry } = this.free.entries().next();

    if (workerEntry !== undefined) {
      const { 0: workerId, 1: worker } = workerEntry;
      this.free.delete(workerId);
      this.handoff(worker);
    }
  }

  handoff(worker: WorkerInstance): void {
    if (!this.all.has(worker.id)) {
      return;  // Worker is closing (or has closed) the server.
    }

    const handle = peek(this.handles) as (Linked & StreamHandle) | null;

    if (handle === null) {
      this.free.set(worker.id, worker);  // Add to ready queue again.
      return;
    }

    remove(handle);

    const message = { act: 'newconn', key: this.key };

    sendHelper(worker.process, message, handle, (reply) => {
      if (reply.accepted)
        handle.close();
      else
        this.distribute(0, handle);  // Worker is shutting down. Send to another.

      this.handoff(worker);
    });
  }

  has(worker: WorkerInstance): boolean {
    return this.all.has(worker.id);
  }
}

export default RoundRobinHandle;
export { RoundRobinHandle as 'module.exports' };
export type { Send };
