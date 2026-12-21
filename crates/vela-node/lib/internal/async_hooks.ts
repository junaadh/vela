// Ported from Node.js v26.12.1, lib/internal/async_hooks.js (MIT: see crates/vela-node/LICENSE).
// The public async_hooks module owns the hook state. This internal module exposes the
// names Node's tests and library read from `internal/async_hooks`.

import {
  enabledHooksExist,
  executionAsyncId,
  newAsyncId,
  triggerAsyncId,
  asyncIdSymbol,
  triggerAsyncIdSymbol,
  asyncLocalStorageContextSymbol,
} from 'node:async_hooks';

const ownerSymbol: unique symbol = Symbol('owner_symbol') as typeof ownerSymbol;

const symbols = {
  async_id_symbol: asyncIdSymbol,
  trigger_async_id_symbol: triggerAsyncIdSymbol,
  async_local_storage_context_symbol: asyncLocalStorageContextSymbol,
  owner_symbol: ownerSymbol,
};

function getDefaultTriggerAsyncId(): number {
  return executionAsyncId();
}

const asyncHooksInternal = {
  executionAsyncId,
  triggerAsyncId,
  symbols,
  enabledHooksExist,
  newAsyncId,
  getDefaultTriggerAsyncId,
};

export default asyncHooksInternal;
export {
  asyncHooksInternal as 'module.exports',
  executionAsyncId,
  triggerAsyncId,
  symbols,
  enabledHooksExist,
  newAsyncId,
  getDefaultTriggerAsyncId,
};
