// Ported from Node.js v26.12.1, lib/internal/worker/js_transferable.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.
// Vela: only the names of the methods, for handles that go to another process. Nothing moves
// to another thread yet.

const { Symbol } = primordials;

const kDeserialize: unique symbol = Symbol('messaging_deserialize_symbol') as typeof kDeserialize;
const kTransfer: unique symbol = Symbol('messaging_transfer_symbol') as typeof kTransfer;

export { kDeserialize, kTransfer };
