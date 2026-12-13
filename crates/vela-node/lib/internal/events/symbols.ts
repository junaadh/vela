// Ported from Node.js v26.12.1, lib/internal/events/symbols.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types and ES module exports in place of
// `module.exports`.

const {
  Symbol,
} = primordials;

// TypeScript gives a `unique symbol` type only to a call of the global `Symbol`, not of
// the primordial; this says what it is.
const kFirstEventParam: unique symbol = Symbol('kFirstEventParam') as typeof kFirstEventParam;

export {
  kFirstEventParam,
};
