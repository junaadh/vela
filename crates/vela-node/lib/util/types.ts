// Ported from Node.js v26.12.1, lib/util/types.js (MIT: see crates/vela-node/LICENSE).
// Vela's change: ES module exports in place of `module.exports` (internal/util/types's
// object as the default export, its members by name).

import types from 'node:internal/util/types';

export default types;
export { types as 'module.exports' };
export * from 'node:internal/util/types';
