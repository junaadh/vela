// Ported from Node.js v26.12.1, lib/internal/cluster/shared_handle.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import net from 'node:net';
import assert from 'node:internal/assert';
import type { Send } from 'node:internal/cluster/round_robin_handle';
import type { ClusterMessage } from 'node:internal/cluster/utils';
import type Worker from 'node:internal/cluster/worker';

const {
  SafeMap,
} = primordials;

type WorkerInstance = InstanceType<typeof Worker>;

class SharedHandle {
  key: string;
  workers = new SafeMap<number, WorkerInstance>();
  handle: Exclude<ReturnType<typeof net._createServerHandle>, number> | null = null;
  errno = 0;
  data: unknown = undefined;

  constructor(key: string, address: string | null | undefined, { port, addressType, fd, flags }: ClusterMessage) {
    this.key = key;
    // Vela: a worker's dgram sockets are its own and never asked for here.
    const rval = net._createServerHandle(address ?? null, port ?? null, addressType as number, fd, flags);

    if (typeof rval === 'number')
      this.errno = rval;
    else
      this.handle = rval;
  }

  add(worker: WorkerInstance, send: Send): void {
    assert(!this.workers.has(worker.id));
    this.workers.set(worker.id, worker);
    send(this.errno, null, this.handle);
  }

  remove(worker: WorkerInstance): boolean {
    if (!this.workers.has(worker.id))
      return false;

    this.workers.delete(worker.id);

    if (this.workers.size !== 0)
      return false;

    this.handle!.close();
    this.handle = null;
    return true;
  }

  has(worker: WorkerInstance): boolean {
    return this.workers.has(worker.id);
  }
}

export default SharedHandle;
export { SharedHandle as 'module.exports' };
