// `gc()`, which V8 gives each context made while `--expose-gc` is set, by the command line or by
// `v8.setFlagsFromString`.

import { exposeGC, requestGC } from 'vela:node/process';
import { getOptionValue } from 'node:internal/options';

const { PromiseResolve } = primordials;

export type GC = (options?: { execution?: string }) => void | Promise<void>;

let set: boolean | undefined;

/** `--expose-gc` from now on, or no longer: contexts made already stay as they are. */
function setExposeGC(on: boolean): void {
  set = on;
}

/** The `gc` of a context made now; `undefined` when it has none. */
function contextGC(): GC | undefined {
  if (!(set ??= getOptionValue('--expose-gc') === true)) return undefined;
  exposeGC();
  // A default keeps `length` at V8's 0. Not by `arguments`: that makes the frame larger, and a
  // collection takes what earlier calls left in a frame's unwritten registers for in use.
  return function gc(options: { execution?: string } | undefined = undefined): void | Promise<void> {
    if (options?.execution === 'async') return PromiseResolve().then(() => requestGC());
    requestGC();
  };
}

export { setExposeGC, contextGC };
