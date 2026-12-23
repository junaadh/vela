// `vela:host`: how a program reaches the page or worker that runs it. What it tells the
// host are effects, in order, and a function it hands over is kept, with an id the host
// calls it by later.
import { input as inputText, nextId, ready, record } from "vela:host";

const { ArrayPrototypePush, JSONParse, JSONStringify, ReflectApply, SafeMap, TypeError } = primordials;

type Callback = (...args: unknown[]) => unknown;

const callbacks = new SafeMap<number, Callback>();

/** Records an effect. `args` are copied as JSON; a function among them is kept, and its id
 * is the effect's `callback`. */
export function emit(fn: string, ...args: unknown[]): void {
  const values: unknown[] = [];
  let callback: Callback | undefined;
  for (let i = 0; i < args.length; i++) {
    const arg = args[i];
    if (typeof arg !== "function") {
      ArrayPrototypePush(values, arg);
    } else if (callback === undefined) {
      callback = arg as Callback;
    } else {
      throw new TypeError("An effect can have only one callback");
    }
  }
  const text = JSONStringify(values);
  if (callback === undefined) {
    record(`${fn}`, text, 0);
    return;
  }
  const id = nextId(callbacks.size);
  record(`${fn}`, text, id);
  callbacks.set(id, callback);
}

/** What the host gave this run or this call. */
export function input(): unknown {
  return JSONParse(inputText());
}

ready(
  (id: number, args: string): boolean => {
    const callback = callbacks.get(id);
    if (callback === undefined) {
      return false;
    }
    ReflectApply(callback, undefined, JSONParse(args) as unknown[]);
    return true;
  },
  (id: number): void => {
    callbacks.delete(id);
  },
);
