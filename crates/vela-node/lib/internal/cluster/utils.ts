// Ported from Node.js v26.12.1, lib/internal/cluster/utils.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import type { SocketName } from 'vela:node/stream_wrap';

const {
  ReflectApply,
  SafeMap,
} = primordials;

/** What the primary and its workers tell each other. */
interface ClusterMessage {
  cmd?: string;
  act?: string;
  /** The message's number, and the one it answers. */
  seq?: number;
  ack?: number;
  /** The handle it is about. */
  key?: string;
  errno?: number | null;
  accepted?: boolean;
  sockname?: SocketName;
  data?: unknown;
  // The server a worker wants to listen.
  index?: number;
  address?: string | null;
  port?: number | null;
  addressType?: number | string | null;
  fd?: number;
  flags?: number;
  backlog?: number | false;
  readableAll?: boolean;
  writableAll?: boolean;
}

type Reply = (this: unknown, message: ClusterMessage, handle?: object | null) => void;

/** `process` or a child. */
interface Peer {
  connected?: boolean;
  send?(message: unknown, handle?: unknown): boolean;
}

const callbacks = new SafeMap<number, Reply>();
let seq = 0;

function sendHelper(proc: Peer, message: ClusterMessage, handle?: object | null, cb?: Reply): boolean {
  if (!proc.connected)
    return false;

  // Mark message as internal. See INTERNAL_PREFIX
  // in lib/internal/child_process.js
  message = { cmd: 'NODE_CLUSTER', ...message, seq };

  if (typeof cb === 'function')
    callbacks.set(seq, cb);

  seq += 1;
  return proc.send!(message, handle);
}

// Returns an internalMessage listener that hands off normal messages
// to the callback but intercepts and redirects ACK messages.
function internal(worker: object, cb: Reply): (message: ClusterMessage, handle?: object | null) => void {
  return function onInternalMessage(...args) {
    const message = args[0];
    if (message.cmd !== 'NODE_CLUSTER')
      return;

    let fn = cb;

    if (message.ack !== undefined) {
      const callback = callbacks.get(message.ack);

      if (callback !== undefined) {
        fn = callback;
        callbacks.delete(message.ack);
      }
    }

    ReflectApply(fn, worker, args);
  };
}

export { sendHelper, internal };
export type { ClusterMessage };
