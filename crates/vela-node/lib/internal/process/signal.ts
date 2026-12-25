// Ported from Node.js v26.12.1, lib/internal/process/signal.js (MIT: see crates/vela-node/LICENSE).
// Vela: `Signal` is Node's C++ `signal_wrap` class, over the host module.

const {
  FunctionPrototypeBind,
  ObjectSetPrototypeOf,
  SafeMap,
} = primordials;

import { ErrnoException } from 'node:internal/errors';
import { KeepAlive } from 'vela:node/keepalive';
import { signals as osSignals } from 'vela:node/os';
import { next as hostNext, setRefed, start as hostStart, stop as hostStop } from 'vela:node/signal';

// Without a prototype, as Node's: `__proto__` and `toString` are no signals.
const signals: Record<string, number> = ObjectSetPrototypeOf(osSignals(), null);

class Signal {
  onsignal: ((signum: number) => void) | undefined;
  #id = 0;
  #signum = 0;
  #keep = new KeepAlive();

  unref(): void {
    this.#keep.unref();
    if (this.#id !== 0) setRefed(this.#id, false);
  }

  start(signum: number): number {
    const { 0: err, 1: id } = hostStart(signum);
    if (err === 0) {
      this.#id = id;
      this.#signum = signum;
      setRefed(id, this.#keep.hasRef());
      this.#pump();
    }
    return err;
  }

  #pump(): void {
    this.#keep.track(hostNext(this.#id)).then((count) => {
      for (let i = 0; i < count && this.#id !== 0; i++) {
        try {
          this.onsignal?.(this.#signum);
        } catch (err) {
          process.nextTick(() => {
            throw err;
          });
        }
      }
      if (this.#id !== 0) this.#pump();
    });
  }

  close(): void {
    if (this.#id === 0) return;
    hostStop(this.#id);
    this.#id = 0;
  }
}

const signalWraps = new SafeMap<unknown, Signal>();

function isSignal(event: unknown): event is string {
  return typeof event === 'string' && signals[event] !== undefined;
}

// Detect presence of a listener for the special signal types
function startListeningIfSignal(type: unknown): void {
  if (isSignal(type) && !signalWraps.has(type)) {
    const wrap = new Signal();

    wrap.unref();

    wrap.onsignal = FunctionPrototypeBind(process.emit, process, type, type);

    const signum = signals[type];
    const err = wrap.start(signum);
    if (err) {
      wrap.close();
      throw new ErrnoException(err, 'uv_signal_start');
    }

    signalWraps.set(type, wrap);
  }
}

function stopListeningIfSignal(type: unknown): void {
  const wrap = signalWraps.get(type);
  if (wrap !== undefined && process.listenerCount(type as string) === 0) {
    wrap.close();
    signalWraps.delete(type);
  }
}

export {
  startListeningIfSignal,
  stopListeningIfSignal,
};
