// Node's lib/internal/vfs/sea.js (v26.12.1, MIT: see crates/vela-node/LICENSE), for Vela's applications.

import { isVfsEnabled } from 'vela:node/sea';

/**
 * Mounts the files of the application, for `node:fs`: the loader has them already. They are at the
 * same place in every thread.
 */
function initSeaVfs(): void {
  if (!isVfsEnabled()) return;
  const { VirtualFileSystem, kLoadLayer } = require('node:internal/vfs/file_system') as typeof import('node:internal/vfs/file_system');
  const { SEAProvider } = require('node:internal/vfs/providers/sea') as typeof import('node:internal/vfs/providers/sea');
  // The SEA warning already covers the feature.
  new VirtualFileSystem(new SEAProvider(), { emitExperimentalWarning: false, [kLoadLayer]: true }).mount();
}

export { initSeaVfs };
