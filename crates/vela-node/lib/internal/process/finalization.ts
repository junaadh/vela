// Ported from Node.js v26.12.1, lib/internal/process/finalization.js (MIT: see crates/vela-node/LICENSE).
// A modified version of the on-exit-leak-free module on npm: `process.finalization`.

import { kValidateObjectAllowFunction, validateObject } from 'node:internal/validators';

const {
  ObjectCreate,
  SafeFinalizationRegistry,
  SafeSet,
  WeakRef,
} = primordials;

type Event = 'exit' | 'beforeExit';
type Callback = (obj: object, event: Event) => void;

/** A registered object, held weakly, and what to call with it. */
interface Ref extends WeakRef<object> {
  fn: Callback;
}

function createFinalization() {
  let registry: FinalizationRegistry<Ref> | null = null;

  const refs: Record<Event, Set<Ref>> = ObjectCreate(null);
  refs.exit = new SafeSet();
  refs.beforeExit = new SafeSet();

  const functions: Record<Event, () => void> = ObjectCreate(null);
  functions.exit = () => callRefsToFree('exit');
  functions.beforeExit = () => callRefsToFree('beforeExit');

  function install(event: Event): void {
    if (refs[event].size > 0) return;
    process.on(event, functions[event]);
  }

  function uninstall(event: Event): void {
    if (refs[event].size > 0) return;
    process.removeListener(event, functions[event]);
    if (refs.exit.size === 0 && refs.beforeExit.size === 0) registry = null;
  }

  function callRefsToFree(event: Event): void {
    refs[event].forEach((ref) => {
      const obj = ref.deref();
      // It is there unless it was collected.
      if (obj !== undefined) ref.fn(obj, event);
    });
    refs[event].clear();
  }

  function clear(ref: Ref): void {
    if (refs.exit.delete(ref)) uninstall('exit');
    if (refs.beforeExit.delete(ref)) uninstall('beforeExit');
  }

  function add(event: Event, obj: object, fn: Callback): void {
    install(event);

    const ref = new WeakRef(obj) as Ref;
    ref.fn = fn;

    registry ||= new SafeFinalizationRegistry(clear);
    registry.register(obj, ref);

    refs[event].add(ref);
  }

  /** Runs `fn` when the process exits, unless `obj` was collected first. */
  function register(obj: object, fn: Callback): void {
    validateObject(obj, 'obj', kValidateObjectAllowFunction);
    add('exit', obj, fn);
  }

  /** Runs `fn` before the process exits. */
  function registerBeforeExit(obj: object, fn: Callback): void {
    validateObject(obj, 'obj', kValidateObjectAllowFunction);
    add('beforeExit', obj, fn);
  }

  function forget(event: Event, obj: object): void {
    refs[event].forEach((ref) => {
      const held = ref.deref();
      if (!held || held === obj) refs[event].delete(ref);
    });
    uninstall(event);
  }

  function unregister(obj: object): void {
    if (!registry) return;
    registry.unregister(obj);
    forget('exit', obj);
    forget('beforeExit', obj);
  }

  return {
    register,
    registerBeforeExit,
    unregister,
  };
}

export { createFinalization };
