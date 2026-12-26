// Ported from Node.js v26.12.1, lib/internal/promise_hooks.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types and ES module imports and exports.
// Node's `internalBinding('async_wrap').setPromiseHooks` is `vela_loop.setPromiseHooks`.

import { validatePlainFunction } from 'node:internal/validators';

const {
  ArrayPrototypeIndexOf,
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  ArrayPrototypeSplice,
  FunctionPrototypeBind,
} = primordials;

const { setPromiseHooks } = internalBinding('vela_loop');
const { triggerUncaughtException } = internalBinding('errors');

type PromiseHook = (promise: object, parent?: object) => void;

const hooks: {
  init: PromiseHook[];
  before: PromiseHook[];
  after: PromiseHook[];
  settled: PromiseHook[];
} = {
  init: [],
  before: [],
  after: [],
  settled: [],
};

function initAll(promise: object, parent?: object): void {
  // One hook is the usual case: every promise comes here, so it gets no copy of the list.
  if (hooks.init.length === 1) {
    const init = hooks.init[0];
    try {
      init(promise, parent);
    } catch (err) {
      triggerUncaughtException(err, false);
    }
    return;
  }
  const hookSet = ArrayPrototypeSlice(hooks.init);
  const exceptions: unknown[] = [];

  for (let i = 0; i < hookSet.length; i++) {
    const init = hookSet[i];
    try {
      init(promise, parent);
    } catch (err) {
      ArrayPrototypePush(exceptions, err);
    }
  }

  // Triggering exceptions is deferred to allow other hooks to complete
  for (let i = 0; i < exceptions.length; i++) {
    const err = exceptions[i];
    triggerUncaughtException(err, false);
  }
}

function makeRunHook(list: PromiseHook[]): (promise: object) => void {
  return (promise: object): void => {
    if (list.length === 1) {
      const only = list[0];
      try {
        only(promise);
      } catch (err) {
        triggerUncaughtException(err, false);
      }
      return;
    }
    const hookSet = ArrayPrototypeSlice(list);
    const exceptions: unknown[] = [];

    for (let i = 0; i < hookSet.length; i++) {
      const hook = hookSet[i];
      try {
        hook(promise);
      } catch (err) {
        ArrayPrototypePush(exceptions, err);
      }
    }

    // Triggering exceptions is deferred to allow other hooks to complete
    for (let i = 0; i < exceptions.length; i++) {
      const err = exceptions[i];
      triggerUncaughtException(err, false);
    }
  };
}

const beforeAll = makeRunHook(hooks.before);
const afterAll = makeRunHook(hooks.after);
const settledAll = makeRunHook(hooks.settled);

function maybeFastPath(
  list: PromiseHook[],
  runAll: PromiseHook,
): PromiseHook | undefined {
  if (list.length === 0) return undefined;
  // Always run through the wrapper: a hook that throws must become an uncaught
  // exception, including when it is the only hook.
  return runAll;
}

function update(): void {
  const init = maybeFastPath(hooks.init, initAll);
  const before = maybeFastPath(hooks.before, beforeAll);
  const after = maybeFastPath(hooks.after, afterAll);
  const settled = maybeFastPath(hooks.settled, settledAll);
  setPromiseHooks(init, settled, before, after);
}

function stop(list: PromiseHook[], hook: PromiseHook): void {
  const index = ArrayPrototypeIndexOf(list, hook);
  if (index >= 0) {
    ArrayPrototypeSplice(list, index, 1);
    update();
  }
}

function makeUseHook(name: 'init' | 'before' | 'after' | 'settled'): (hook: PromiseHook) => () => void {
  const list = hooks[name];
  return (hook: PromiseHook): () => void => {
    validatePlainFunction(hook, `${name}Hook`);
    ArrayPrototypePush(list, hook);
    update();
    return FunctionPrototypeBind(stop, null, list, hook) as () => void;
  };
}

const onInit = makeUseHook('init');
const onBefore = makeUseHook('before');
const onAfter = makeUseHook('after');
const onSettled = makeUseHook('settled');

interface PromiseHookCallbacks {
  init?: PromiseHook;
  before?: PromiseHook;
  after?: PromiseHook;
  settled?: PromiseHook;
}

function createHook(callbacks: PromiseHookCallbacks = {}): () => void {
  const { init, before, after, settled } = callbacks;
  const stops: Array<() => void> = [];

  if (init) ArrayPrototypePush(stops, onInit(init));
  if (before) ArrayPrototypePush(stops, onBefore(before));
  if (after) ArrayPrototypePush(stops, onAfter(after));
  if (settled) ArrayPrototypePush(stops, onSettled(settled));

  return () => {
    for (const stopHook of stops) {
      stopHook();
    }
  };
}

const promiseHooks = {
  createHook,
  onInit,
  onBefore,
  onAfter,
  onSettled,
};

export default promiseHooks;
export {
  promiseHooks as 'module.exports',
  createHook,
  onInit,
  onBefore,
  onAfter,
  onSettled,
};
