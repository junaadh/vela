// Ported from Node.js v26.12.1, lib/internal/process/permission.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports, that the host says
// whether the model is on (what the host functions ask too), and `publish`, which is C++ in Node
// (src/permission/permission.cc).

import * as host from 'vela:node/permission';
import { validateString } from 'node:internal/validators';
import { isUint8Array } from 'node:internal/util/types';
import { isURL, fileURLToPath } from 'node:internal/url';

const {
  ArrayPrototypePush,
  ObjectFreeze,
  StringPrototypeStartsWith,
} = primordials;

/** Each scope of the host (src/permission.rs), by its number: its name and its channel's. */
const scopes: readonly (readonly [permission: string, channel: string])[] = [
  ['FileSystem', 'fs'],
  ['FileSystemRead', 'fs'],
  ['FileSystemWrite', 'fs'],
  ['ChildProcess', 'child'],
  ['WASI', 'wasi'],
  ['WorkerThreads', 'worker'],
  ['Inspector', 'inspector'],
  ['Net', 'net'],
  ['Addon', 'addon'],
  ['FFI', 'ffi'],
  ['OpenSSLStore', 'openssl-store'],
];

/** Tells `node:permission-model:*` of what was refused, or dropped. */
function publish(scope: number, resource: string, dropped: boolean): void {
  const { 0: permission, 1: name } = scopes[scope];
  const { channel } = require('node:diagnostics_channel') as typeof import('node:diagnostics_channel');
  const told = channel(`node:permission-model:${name}`);
  if (told.hasSubscribers) told.publish({ permission, resource, drop: dropped ? true : undefined });
}

const enabled: boolean = host.enabled();
if (enabled) host.onPublish(publish);

type Reference = string | Uint8Array | null | undefined;

function normalizeReference(scope: string, reference: unknown, name: string): Reference {
  if (reference == null) {
    return reference as null | undefined;
  }

  if (isURL(reference)) {
    // Reference is only meaningful for fs.* scopes (FSPermission does
    // per-path checks); every other scope ignores it (BooleanPermission),
    // so only fs.* scopes require a file: URL.
    if (StringPrototypeStartsWith(scope, 'fs')) {
      return fileURLToPath(reference);
    }
    return reference.href;
  }

  if (isUint8Array(reference)) {
    // Passed through as-is: the native binding copies the raw bytes
    // directly instead of forcing a (potentially lossy) UTF-8 string
    // conversion, since paths are not guaranteed to be valid UTF-8.
    return reference;
  }

  validateString(reference, name);
  return reference;
}

const permission = ObjectFreeze({
  __proto__: null,
  isEnabled(): boolean {
    return enabled;
  },
  isAuditMode(): boolean {
    return host.auditing();
  },
  has(scope: string, reference?: unknown): boolean {
    validateString(scope, 'scope');
    const given = normalizeReference(scope, reference, 'reference');
    return typeof given === 'string' || given == null ?
      host.has(scope, given ?? undefined) : host.has(scope, undefined, given);
  },
  drop(scope: string, reference?: unknown): void {
    validateString(scope, 'scope');
    const given = normalizeReference(scope, reference, 'reference');
    if (typeof given === 'string' || given == null) host.drop(scope, given ?? undefined);
    else host.drop(scope, undefined, given);
  },
  availableFlags(): string[] {
    const { getOptionValue } = require('node:internal/options') as typeof import('node:internal/options');
    const flags = [
      '--allow-fs-read',
      '--allow-fs-write',
      '--allow-fs-vfs',
      '--allow-addons',
      '--allow-child-process',
      '--allow-net',
      '--allow-inspector',
      '--allow-wasi',
      '--allow-worker',
      '--allow-openssl-store',
    ];

    if (getOptionValue('--experimental-ffi')) {
      ArrayPrototypePush(flags, '--allow-ffi');
    }

    return flags;
  },
});

export default permission;
export { permission as 'module.exports' };
