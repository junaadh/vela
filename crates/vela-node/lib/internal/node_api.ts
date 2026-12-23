// What vela-napi has the library do: Node's src/node_api.cc through src/async_wrap.cc.

import { destroyNativeResource, enterNativeScope, leaveNativeScope, newNativeResource } from 'node:internal/async_hooks';
import { getOptionValue } from 'node:internal/options';

/**
 * Whether what a thread-safe function of an addon threw is an uncaught exception. For those of
 * a Node-API `version` before 10 it is a warning, unless an option says otherwise.
 */
function throwsUncaught(version: number): boolean {
  if (version >= 10 || getOptionValue('--force-node-api-uncaught-exceptions-policy')) return true;
  process.emitWarning(
    'Uncaught Node-API callback exception detected, please run node with option ' +
    '--force-node-api-uncaught-exceptions-policy=true to handle those exceptions properly.',
    'DeprecationWarning',
    'DEP0168',
  );
  return false;
}

/** Read by its properties, which are not accessors as a module's are. */
export const nodeApi = {
  newResource: newNativeResource,
  destroyResource: destroyNativeResource,
  enterScope: enterNativeScope,
  leaveScope: leaveNativeScope,
  throwsUncaught,
};
