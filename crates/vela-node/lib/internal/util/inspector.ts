// Ported from Node.js v26.12.1, lib/internal/util/inspector.js (MIT: see crates/vela-node/LICENSE).
// Vela has no inspector (`process.features.inspector` is false), so a command falls through
// to `onError`, which is Node's path when the inspector is unavailable.

export function sendInspectorCommand<T>(
  _cb: (session: never) => T,
  onError: () => T,
): T {
  return onError();
}
