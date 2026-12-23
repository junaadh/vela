// The prelude's timers (crates/vela-front/src/builtins/timers.ts), as globals the ported
// modules call: Node's lib/timers.js and lib/internal/timers.js, the parts programs see.

/** What `setTimeout` and `setInterval` give: Node's Timeout. */
interface VelaTimeout {
  _idleTimeout: number;
  _onTimeout: unknown;
  _timerArgs: unknown[] | undefined;
  _repeat: number | null;
  _destroyed: boolean;
  ref(): this;
  unref(): this;
  hasRef(): boolean;
  refresh(): this;
  close(): this;
  [Symbol.toPrimitive](): number;
}

/** What `setImmediate` gives: Node's Immediate. */
interface VelaImmediate {
  _onImmediate: unknown;
  _destroyed: boolean;
  ref(): this;
  unref(): this;
  hasRef(): boolean;
}

declare function setTimeout<A extends unknown[]>(callback: (...args: A) => void, delay?: number, ...args: A): VelaTimeout;
declare function setInterval<A extends unknown[]>(callback: (...args: A) => void, delay?: number, ...args: A): VelaTimeout;
declare function setImmediate<A extends unknown[]>(callback: (...args: A) => void, ...args: A): VelaImmediate;
declare function clearTimeout(timer: VelaTimeout | string | number | undefined | null): void;
declare function clearInterval(timer: VelaTimeout | string | number | undefined | null): void;
declare function clearImmediate(immediate: VelaImmediate | undefined | null): void;
