// Ported from Node.js v26.12.1, lib/internal/async_context_frame.js (MIT: see crates/vela-node/LICENSE).
// Vela keeps AsyncLocalStorage in the host async context. The frame API is the Map Node
// exposes; `enabled` follows `--async-context-frame`, which Node 26 turns on by default.

import { getOptionValue } from 'node:internal/options';

const { SafeMap } = primordials;

class AsyncContextFrame extends SafeMap<unknown, unknown> {
  static get enabled(): boolean {
    return getOptionValue('--async-context-frame') === true;
  }

  static current(): AsyncContextFrame | undefined {
    return undefined;
  }

  static set(_frame: AsyncContextFrame | undefined): void {}

  static exchange(frame: AsyncContextFrame | undefined): AsyncContextFrame | undefined {
    const prior = AsyncContextFrame.current();
    AsyncContextFrame.set(frame);
    return prior;
  }

  static disable(_store: unknown): void {}
}

export default AsyncContextFrame;
export { AsyncContextFrame as 'module.exports' };
