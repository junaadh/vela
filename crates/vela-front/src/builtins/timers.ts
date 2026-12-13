// Timers and Node's event loop: `setTimeout`, `setInterval`, `setImmediate`, their
// `clear` functions, and the loop that runs them once the main module is done.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.
//
// The schedule is the VM's (vela-vm src/heap/timers.rs, a 4-ary heap); `Timeout`,
// `Immediate`, the immediates queue and the loop's phases are here, as Node's
// lib/timers.js and lib/internal/timers.js have them.

// Node's TIMEOUT_MAX: a delay outside 1 to this becomes 1 ms.
const TIMEOUT_MAX = 2147483647;

// Timeout's and Immediate's state no program sees: the VM's record of a scheduled timer
// (-1 when it is not scheduled), whether it keeps the loop running, its id as a number
// (`[Symbol.toPrimitive]()`), and whether that id was handed out.
const timerRecord: unique symbol = __vela_native("newPrivateSymbol", "timerRecord");
const timerRefed: unique symbol = __vela_native("newPrivateSymbol", "refed");
const timerAsyncId: unique symbol = __vela_native("newPrivateSymbol", "asyncId");
const timerKnown: unique symbol = __vela_native("newPrivateSymbol", "hasPrimitive");

const timerState = {
  // Node's async ids number every resource; here only timers, from 1.
  asyncId: 1,
  // The timers whose id `[Symbol.toPrimitive]()` handed out: `clearTimeout(id)`.
  known: __vela_native("createObject", null) as Record<string, Timeout | undefined>,
  // Immediates not run yet, in order, and how many of them keep the loop running.
  immediates: [] as Immediate[],
  refedImmediates: 0,
};

// `after *= 1`, then outside 1 to TIMEOUT_MAX: 1.
function timerDelay(after: unknown): number {
  const ms = toNumber(after);
  return ms >= 1 && ms <= TIMEOUT_MAX ? ms : 1;
}

// What `setTimeout` and `setInterval` return.
class Timeout {
  _idleTimeout: number;
  _idlePrev: unknown;
  _idleNext: unknown;
  _idleStart: number;
  _onTimeout: unknown;
  _timerArgs: unknown[] | undefined;
  _repeat: number | null;
  _destroyed: boolean;
  declare [timerRecord]: number;
  declare [timerRefed]: boolean;
  declare [timerAsyncId]: number;
  declare [timerKnown]: boolean;
  constructor(callback: unknown, after: number, args: unknown[] | undefined, repeat: boolean) {
    this._idleTimeout = after;
    this._idlePrev = null;
    this._idleNext = null;
    this._idleStart = 0;
    this._onTimeout = callback;
    this._timerArgs = args;
    this._repeat = repeat ? after : null;
    this._destroyed = false;
    this[timerRefed] = true;
    this[timerAsyncId] = timerState.asyncId++;
    this[timerKnown] = false;
    this[timerRecord] = -1;
    scheduleTimer(this, -1);
  }
  ref(): this {
    if (!this[timerRefed]) {
      this[timerRefed] = true;
      __vela_native("timerRef", this[timerRecord], true);
    }
    return this;
  }
  unref(): this {
    if (this[timerRefed]) {
      this[timerRefed] = false;
      __vela_native("timerRef", this[timerRecord], false);
    }
    return this;
  }
  hasRef(): boolean {
    return this[timerRefed];
  }
  // Starts the delay over from now, also for a timer that already ran (not one cleared).
  refresh(): this {
    if (this._idleTimeout >= 0) {
      __vela_native("timerClear", this[timerRecord]);
      scheduleTimer(this, -1);
    }
    return this;
  }
  close(): this {
    clearTimeout(this);
    return this;
  }
  [Symbol.toPrimitive](): number {
    const id = this[timerAsyncId];
    if (!this[timerKnown]) {
      this[timerKnown] = true;
      timerState.known[id] = this;
    }
    return id;
  }
}

// Schedules `timer` its `_idleTimeout` after `start` (now when negative).
function scheduleTimer(timer: Timeout, start: number): void {
  const at = start < 0 ? __vela_native("loopNow", false) : start;
  timer._idleStart = at;
  timer._destroyed = false;
  timer[timerRecord] = __vela_native("timerStart", timer, timer._idleTimeout, timer[timerRefed], at);
}

// Node's `unenroll`: unscheduled for good.
function unenrollTimer(timer: Timeout): void {
  __vela_native("timerClear", timer[timerRecord]);
  timer[timerRecord] = -1;
  timer._idleTimeout = -1;
  timer._destroyed = true;
  if (timer[timerKnown]) {
    timerState.known[timer[timerAsyncId]] = undefined;
  }
}

// A timer the VM found due (its record already freed), with `this` the timer. An
// interval goes back on the schedule from when it started running.
function runTimer(timer: Timeout): void {
  timer[timerRecord] = -1;
  const repeat = timer._repeat;
  const start = repeat !== null ? __vela_native("loopNow", false) : 0;
  const callback = timer._onTimeout as Callable;
  const args = timer._timerArgs;
  try {
    if (args === undefined) {
      __vela_call(callback, timer);
    } else {
      callback.apply(timer, args);
    }
  } finally {
    if (repeat !== null && timer._idleTimeout !== -1) {
      timer._idleTimeout = repeat;
      if (timer[timerRecord] === -1) {
        scheduleTimer(timer, start);
      }
    } else if (timer[timerRecord] === -1 && !timer._destroyed) {
      timer._destroyed = true;
      if (timer[timerKnown]) {
        timerState.known[timer[timerAsyncId]] = undefined;
      }
    }
  }
}

const setTimeout = function setTimeout(callback: unknown, after?: unknown, ...args: unknown[]): Timeout {
  validateCallback(callback);
  return new Timeout(callback, timerDelay(after), args.length === 0 ? undefined : args, false);
};

const setInterval = function setInterval(callback: unknown, repeat?: unknown, ...args: unknown[]): Timeout {
  validateCallback(callback);
  return new Timeout(callback, timerDelay(repeat), args.length === 0 ? undefined : args, true);
};

// A `Timeout` (anything with an `_onTimeout`, as Node checks), or the id one handed out.
const clearTimeout = function clearTimeout(timer: unknown): void {
  if (timer !== null && typeof timer === "object" && (timer as Properties)._onTimeout) {
    (timer as Properties)._onTimeout = null;
    if (timer instanceof Timeout) {
      unenrollTimer(timer);
    }
    return;
  }
  if (typeof timer === "number" || typeof timer === "string") {
    const known = timerState.known[timer];
    if (known !== undefined) {
      unenrollTimer(known);
    }
  }
};

const clearInterval = function clearInterval(timer: unknown): void {
  clearTimeout(timer);
};

// What `setImmediate` returns.
class Immediate {
  _idleNext: unknown;
  _idlePrev: unknown;
  _onImmediate: unknown;
  _argv: unknown[] | undefined;
  _destroyed: boolean;
  declare [timerRefed]: boolean | null;
  constructor(callback: unknown, args: unknown[] | undefined) {
    this._idleNext = null;
    this._idlePrev = null;
    this._onImmediate = callback;
    this._argv = args;
    this._destroyed = false;
    this[timerRefed] = true;
    timerState.immediates.push(this);
    timerState.refedImmediates++;
  }
  ref(): this {
    if (!this[timerRefed]) {
      this[timerRefed] = true;
      if (!this._destroyed) {
        timerState.refedImmediates++;
      }
    }
    return this;
  }
  unref(): this {
    if (this[timerRefed]) {
      this[timerRefed] = false;
      if (!this._destroyed) {
        timerState.refedImmediates--;
      }
    }
    return this;
  }
  hasRef(): boolean {
    return !!this[timerRefed];
  }
}

// Done with, run or cleared: it no longer keeps the loop running.
function retireImmediate(immediate: Immediate): void {
  immediate._destroyed = true;
  if (immediate[timerRefed]) {
    timerState.refedImmediates--;
  }
  immediate[timerRefed] = null;
}

const setImmediate = function setImmediate(callback: unknown, ...args: unknown[]): Immediate {
  validateCallback(callback);
  return new Immediate(callback, args.length === 0 ? undefined : args);
};

const clearImmediate = function clearImmediate(immediate: unknown): void {
  if (!(immediate instanceof Immediate) || immediate._destroyed) {
    return;
  }
  retireImmediate(immediate);
  immediate._onImmediate = null;
};

// What runs when nothing keeps the loop alive (phases 3 and 4 of `loopTurn`), and when a
// throw goes uncaught (phase 5). Node's bootstrap sets them
// (`internalBinding('vela_loop').setExitHooks`) to emit `process`'s 'beforeExit', 'exit'
// and 'uncaughtException'; `exit` gives the exit code, `fatal` -1 when a listener handled
// the throw, else the exit code (after emitting 'exit').
const exitHooks: {
  beforeExit: (() => void) | undefined;
  exit: (() => number) | undefined;
  fatal: ((error: unknown) => number) | undefined;
} = {
  beforeExit: undefined,
  exit: undefined,
  fatal: undefined,
};

// One phase of an event loop turn, which the host's loop (`Run::poll` in Rust) calls
// in Node's order: 0 runs the timers due (on the first turn waiting for a timer due within
// a millisecond, so that a zero timeout from the main module runs before an immediate),
// 1 the check phase (the immediates queued before it began), 2 only the job queues, after
// the host settled promises in the poll phase. The `nextTick` queue and the microtasks
// run after each callback. Returns what is left: 1 when immediates are queued, plus 2
// when one of them keeps the loop alive. When nothing is left, the host calls phase 3
// ('beforeExit', whose listeners may queue more work: the loop goes on if they did), then
// phase 4 ('exit'), which returns the exit code instead. Phase 5 is a throw nothing caught
// (`thrown`): -1 when a listener handled it, so the loop goes on, else the exit code.
const loopTurn = (phase: number, first: boolean, thrown?: unknown): number => {
  if (phase === 0) {
    const now = __vela_native("loopNow", first);
    for (;;) {
      const timer = __vela_native("timerDue", now) as Timeout | undefined;
      if (timer === undefined) {
        break;
      }
      runTimer(timer);
      runJobs(false);
    }
  } else if (phase === 1) {
    const queue = timerState.immediates;
    if (queue.length > 0) {
      timerState.immediates = [];
      for (let i = 0; i < queue.length; i++) {
        const immediate = queue[i];
        if (immediate._destroyed) {
          continue;
        }
        retireImmediate(immediate);
        const callback = immediate._onImmediate as Callable;
        const args = immediate._argv;
        if (args === undefined) {
          __vela_call(callback, immediate);
        } else {
          callback.apply(immediate, args);
        }
        runJobs(false);
      }
    }
  } else if (phase === 3) {
    const hook = exitHooks.beforeExit;
    if (hook !== undefined) {
      hook();
    }
    runJobs(false);
  } else if (phase === 4) {
    const hook = exitHooks.exit;
    return hook === undefined ? 0 : hook();
  } else if (phase === 5) {
    const hook = exitHooks.fatal;
    if (hook === undefined) {
      return 1;
    }
    const code = hook(thrown);
    if (code < 0) {
      runJobs(false);
    }
    return code;
  } else {
    runJobs(false);
  }
  return (timerState.immediates.length > 0 ? 1 : 0) + (timerState.refedImmediates > 0 ? 2 : 0);
};
