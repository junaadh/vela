// Ported from Node.js v26.12.1, lib/internal/vfs/../../vfs.js (MIT: see crates/vela-node/LICENSE).

const {
  FunctionPrototypeSymbolHasInstance,
} = primordials;

import type { VfsOptions } from 'node:internal/vfs/types';
import { VirtualFileSystem } from 'node:internal/vfs/file_system';
import { VirtualProvider } from 'node:internal/vfs/provider';
import { MemoryProvider } from 'node:internal/vfs/providers/memory';
import { ComposableProvider } from 'node:internal/vfs/providers/composable';
import { RealFSProvider } from 'node:internal/vfs/providers/real';
import { ZipProvider } from 'node:internal/vfs/providers/ziparchive';
import { registerProvider } from 'node:internal/vfs/provider_registry';
import { getVfsRoot } from 'node:internal/vfs/router';


/**
 * Creates a new VirtualFileSystem instance.
 * @param {VirtualProvider} [provider] The provider to use (defaults to MemoryProvider)
 * @param {object} [options] Configuration options
 * @param {boolean} [options.moduleHooks] Whether to enable require/import hooks (default: true)
 * @param {boolean} [options.virtualCwd] Whether to enable virtual working directory
 * @returns {VirtualFileSystem}
 */
function create(provider?: VirtualProvider, options?: VfsOptions): VirtualFileSystem {
  // Handle case where first arg is options (no provider)
  if (provider != null &&
      !FunctionPrototypeSymbolHasInstance(VirtualProvider, provider) &&
      typeof provider === 'object') {
    options = provider as VfsOptions;
    provider = undefined;
  }
  return new VirtualFileSystem(provider, options);
}

/**
 * Returns the directory that holds the mount points of every mounted virtual
 * file system.
 * @returns {string} The absolute path of the reserved root directory
 */
function vfsBase(): string {
  return getVfsRoot();
}

const vfs = {
  create,
  vfsBase,
  registerProvider,
  VirtualFileSystem,
  VirtualProvider,
  MemoryProvider,
  ComposableProvider,
  RealFSProvider,
  ZipProvider,
};

export default vfs;
export {
  vfs as 'module.exports',
  create,
  vfsBase,
  registerProvider,
  VirtualFileSystem,
  VirtualProvider,
  MemoryProvider,
  ComposableProvider,
  RealFSProvider,
  ZipProvider,
};
