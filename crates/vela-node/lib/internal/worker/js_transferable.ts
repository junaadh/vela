// Ported from Node.js v26.12.1, lib/internal/worker/js_transferable.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.
// Vela: a clone is made where the value is sent, so nothing looks a class up by its
// `deserializeInfo`: what can be transferred makes its own receiver, with `[kReceiver]`.

import {
  messaging_clone_symbol as kClone,
  messaging_deserialize_symbol as kDeserialize,
} from 'node:internal/per_context/domexception';
import { noteMark } from 'node:internal/uncloneable';

const { SafeWeakMap, Symbol } = primordials;

const kTransfer: unique symbol = Symbol('messaging_transfer_symbol') as typeof kTransfer;
const kTransferList: unique symbol = Symbol('messaging_transfer_list_symbol') as typeof kTransferList;
const kReceiver: unique symbol = Symbol('kReceiver') as typeof kReceiver;
const kDiscard: unique symbol = Symbol('kDiscard') as typeof kDiscard;

const kDisallowCloneAndTransfer = 0;
const kTransferable = 1;
const kCloneable = 2;

/** What `[kTransfer]` and `[kClone]` give: what crosses, and Node's name for its class. */
interface Transferred {
  data: object;
  deserializeInfo: string;
}

/** An object of Node's own that a transfer list can hold. */
interface Transferable {
  /** The object that takes its place, still empty; `undefined` when this one cannot move. */
  [kReceiver](): Receiver | undefined;
  [kTransferList](): unknown[];
  [kTransfer](): Transferred;
}

interface Receiver {
  [kDeserialize](data: object): void;
  /** Its message is not delivered: lets go of what it holds. */
  [kDiscard]?(): void;
}

const modes = new SafeWeakMap<object, number>();

/**
 * Mark an object as being transferable or customized cloneable in
 * `.postMessage()`.
 * This should only applied to host objects like Web API interfaces, Node.js'
 * built-in objects.
 */
function markTransferMode(obj: unknown, cloneable = false, transferable = false): void {
  if ((typeof obj !== 'object' && typeof obj !== 'function') || obj === null)
    return;  // This object is a primitive and therefore already untransferable.
  let mode = kDisallowCloneAndTransfer;
  if (cloneable) mode |= kCloneable;
  if (transferable) mode |= kTransferable;
  noteMark();
  modes.set(obj, mode);
}

/** How `obj` was marked, or `undefined`. A web stream needs no mark: it has a receiver. */
function transferMode(obj: object): number | undefined {
  return modes.get(obj) ?? (receiverOf(obj) === undefined ? undefined : kTransferable);
}

function receiverOf(obj: object): Receiver | undefined {
  return (obj as Partial<Transferable>)[kReceiver]?.();
}

export {
  kClone,
  kCloneable,
  kDeserialize,
  kDiscard,
  kReceiver,
  kTransfer,
  kTransferList,
  kTransferable,
  markTransferMode,
  receiverOf,
  transferMode,
};
export type { Receiver, Transferable, Transferred };
