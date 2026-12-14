// Ported from Node.js v26.12.1, lib/internal/fs/recursive_watch.js (MIT: see crates/vela-node/LICENSE).

import { FSWatcher as BaseFSWatcher, kFSWatchStart } from 'node:internal/fs/watchers';

export class FSWatcher extends BaseFSWatcher {
  #options: {
    persistent?: boolean;
    recursive?: boolean;
    encoding?: string;
    ignore?: unknown;
    throwIfNoEntry?: boolean;
  };

  constructor(options: {
    persistent?: boolean;
    recursive?: boolean;
    encoding?: string;
    ignore?: unknown;
    throwIfNoEntry?: boolean;
  } = {}) {
    super();
    this.#options = options;
  }

  override [kFSWatchStart](filename: string): void {
    super[kFSWatchStart](
      filename,
      this.#options.persistent ?? true,
      true,
      this.#options.encoding ?? 'utf8',
      this.#options.ignore as never,
      this.#options.throwIfNoEntry ?? true,
    );
  }
}

export default {
  FSWatcher,
};
