// Ported from Node.js v26.12.1, lib/async_hooks.js (MIT: see crates/vela-node/LICENSE).

import {
  AsyncLocalStorage,
  AsyncResource,
  asyncWrapProviders,
  createHook,
  executionAsyncId,
  executionAsyncResource,
  triggerAsyncId,
} from 'node:internal/async_hooks';

const asyncHooks = {
  AsyncLocalStorage,
  createHook,
  executionAsyncId,
  triggerAsyncId,
  executionAsyncResource,
  asyncWrapProviders,
  AsyncResource,
};

export default asyncHooks;
export {
  asyncHooks as 'module.exports',
  AsyncLocalStorage,
  AsyncResource,
  asyncWrapProviders,
  createHook,
  executionAsyncId,
  executionAsyncResource,
  triggerAsyncId,
};
export type { AsyncResourceOptions, HookCallbacks } from 'node:internal/async_hooks';
