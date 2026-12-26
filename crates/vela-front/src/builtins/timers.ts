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
const timerAsyncCtx: unique symbol = __vela_native("newPrivateSymbol", "asyncCtx");
const timerTriggerId: unique symbol = __vela_native("newPrivateSymbol", "triggerId");

const timerAsyncHooks: {
  capture: (() => unknown) | undefined;
  run: ((ctx: unknown, asyncId: number, triggerAsyncId: number, fn: () => void) => void) | undefined;
  handled: (() => void) | undefined;
} = { capture: undefined, run: undefined, handled: undefined };

const timerResourceInit: {
  hook: ((resource: object, type: string) => number) | undefined;
  destroy: ((asyncId: number) => void) | undefined;
} = { hook: undefined, destroy: undefined };

function capturedTrigger(captured: unknown): number {
  return __vela_native("isArray", captured) && typeof captured[0] === "number" ? captured[0] : 1;
}

function destroyTimerResource(asyncId: number): void {
  if (asyncId !== 0 && timerResourceInit.destroy !== undefined) {
    timerResourceInit.destroy(asyncId);
  }
}

const timerState = {
  // Node's async ids number every resource; here only timers, from 1.
  asyncId: 1,
  // The timers whose id `[Symbol.toPrimitive]()` handed out: `clearTimeout(id)`.
  known: __vela_native("createObject", null) as Record<string, Timeout | undefined>,
  // Immediates not run yet, in order, and how many of them keep the loop running.
  immediates: [] as Immediate[],
  refedImmediates: 0,
  // Node's native immediates: run before the others of a check phase; whether one keeps the loop running.
  native: [] as (() => void)[],
  // What requests of the thread pool call back with, from `completedHead` on.
  completed: [] as ((() => void) | undefined)[],
  completedHead: 0,
  nativeRefed: false,
  // The timeout whose callback runs: it is off the schedule, but still active.
  running: undefined as Timeout | undefined,
};

// How many timeouts and immediates keep the loop running (Node's `getTimerCounts`).
function activeTimers(): [number, number] {
  const running = timerState.running;
  const own = running !== undefined && running[timerRefed] && running[timerRecord] === -1 && running._idleTimeout !== -1;
  return [__vela_native("timersRefed") + (own ? 1 : 0), timerState.refedImmediates];
}

// How a delay outside 1 to TIMEOUT_MAX is reported: Node's bootstrap sets it
// (`internalBinding('vela_loop').setTimerWarning`) to `process.emitWarning`. Node warns
// of a negative delay and of NaN once per process.
const timerWarnings: {
  emit: ((message: string, type: string) => void) | undefined;
  negative: boolean;
  nan: boolean;
} = { emit: undefined, negative: false, nan: false };

// Node's Timeout constructor: `after *= 1` (undefined is 1), then outside 1 to
// TIMEOUT_MAX: 1, with Node's warning.
function timerDelay(after: unknown): number {
  if (after === undefined) {
    return 1;
  }
  const ms = toNumber(after);
  if (ms >= 1 && ms <= TIMEOUT_MAX) {
    return ms;
  }
  const emit = timerWarnings.emit;
  if (emit !== undefined) {
    if (ms > TIMEOUT_MAX) {
      emit(ms + " does not fit into a 32-bit signed integer.\nTimeout duration was set to 1.", "TimeoutOverflowWarning");
    } else if (ms < 0 && !timerWarnings.negative) {
      timerWarnings.negative = true;
      emit(ms + " is a negative number.\nTimeout duration was set to 1.", "TimeoutNegativeWarning");
    } else if (ms !== ms && !timerWarnings.nan) {
      timerWarnings.nan = true;
      emit(ms + " is not a number.\nTimeout duration was set to 1.", "TimeoutNaNWarning");
    }
  }
  return 1;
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
  declare [timerAsyncCtx]: unknown;
  declare [timerTriggerId]: number;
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
    this[timerAsyncId] = timerResourceInit.hook !== undefined
      ? timerResourceInit.hook(this, "Timeout")
      : timerState.asyncId++;
    this[timerKnown] = false;
    this[timerRecord] = -1;
    this[timerAsyncCtx] = timerAsyncHooks.capture !== undefined ? timerAsyncHooks.capture() : undefined;
    this[timerTriggerId] = capturedTrigger(this[timerAsyncCtx]);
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
  [Symbol.dispose](): void {
    clearTimeout(this);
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
  // Node's insert truncates, so that sub-millisecond accuracy is not assumed.
  const msecs = timer._idleTimeout;
  timer[timerRecord] = __vela_native("timerStart", timer, msecs - (msecs % 1), timer[timerRefed], at);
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
  destroyTimerResource(timer[timerAsyncId]);
}

// Calls the callback of `timer`, in the async context it was made in if any.
function callTimer(timer: Timeout | Immediate, callback: Callable, args: unknown[] | undefined): void {
  const hooked = timerAsyncHooks.run;
  if (hooked !== undefined) {
    hooked(timer[timerAsyncCtx], timer[timerAsyncId], timer[timerTriggerId], () => {
      if (args === undefined) __vela_call(callback, timer);
      else __vela_call(callback, timer, ...args);
    });
  } else if (args === undefined) {
    __vela_call(callback, timer);
  } else {
    // Not `callback.apply`: a program may have replaced it.
    __vela_call(callback, timer, ...args);
  }
}

// A timer the VM found due (its record already freed), with `this` the timer. An
// interval goes back on the schedule from when it started running. As in Node's
// listOnTimeout, `_repeat` is read after the callback ran, so a callback may make its
// timeout an interval (or stop one).
function runTimer(timer: Timeout): void {
  timer[timerRecord] = -1;
  // Node's listOnTimeout: a timer whose callback was taken away is done with.
  if (!timer._onTimeout) {
    if (!timer._destroyed) {
      timer._destroyed = true;
      if (timer[timerKnown]) {
        timerState.known[timer[timerAsyncId]] = undefined;
      }
      destroyTimerResource(timer[timerAsyncId]);
    }
    return;
  }
  const start = __vela_native("loopNow", false);
  const callback = timer._onTimeout as Callable;
  const args = timer._timerArgs;
  timerState.running = timer;
  try {
    callTimer(timer, callback, args);
  } finally {
    timerState.running = undefined;
    const repeat = timer._repeat;
    if (repeat && timer._idleTimeout !== -1) {
      timer._idleTimeout = repeat;
      if (timer[timerRecord] === -1) {
        scheduleTimer(timer, start);
      }
    } else if (timer[timerRecord] === -1 && !timer._destroyed) {
      timer._destroyed = true;
      if (timer[timerKnown]) {
        timerState.known[timer[timerAsyncId]] = undefined;
      }
      destroyTimerResource(timer[timerAsyncId]);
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
  declare [timerAsyncCtx]: unknown;
  declare [timerAsyncId]: number;
  declare [timerTriggerId]: number;
  constructor(callback: unknown, args: unknown[] | undefined) {
    this._idleNext = null;
    this._idlePrev = null;
    this._onImmediate = callback;
    this._argv = args;
    this._destroyed = false;
    this[timerRefed] = true;
    this[timerAsyncCtx] = timerAsyncHooks.capture !== undefined ? timerAsyncHooks.capture() : undefined;
    this[timerTriggerId] = capturedTrigger(this[timerAsyncCtx]);
    this[timerAsyncId] = timerResourceInit.hook !== undefined
      ? timerResourceInit.hook(this, "Immediate")
      : 0;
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
  [Symbol.dispose](): void {
    clearImmediate(this);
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
  destroyTimerResource(immediate[timerAsyncId]);
  immediate._onImmediate = undefined;
};

// What runs when nothing keeps the loop alive (phases 3 and 4 of `loopTurn`), and when a
// throw goes uncaught (phase 5). Node's bootstrap sets them
// (`internalBinding('vela_loop').setExitHooks`) to emit `process`'s 'beforeExit', 'exit'
// and 'uncaughtException'; `exit` gives the exit code, `fatal` -1 when a listener handled
// the throw, else the exit code (after emitting 'exit'). `entry`: when the throw is
// what the main module failed with, its URL, or `""` if it is no ES module of the program's.
const exitHooks: {
  beforeExit: (() => void) | undefined;
  exit: ((unsettled: boolean) => number) | undefined;
  fatal: ((error: unknown, entry: string | undefined) => number) | undefined;
} = {
  beforeExit: undefined,
  exit: undefined,
  fatal: undefined,
};

// What the report of an uncaught throw shows values with, once Node's bootstrap set it
// (`internalBinding('vela_loop').setReportHooks`): `field` a property of the error,
// `whole` all Node prints for it, when Node's own report is asked for.
const reportHooks: {
  field: ((value: unknown) => string) | undefined;
  whole: ((thrown: unknown) => string | undefined) | undefined;
} = { field: undefined, whole: undefined };

const reportedKeys = ["stack", "message", "name", "cause", "errors"];

// The report of `thrown`, which the host prints (`Report` in vela-vm): Node's text or
// nothing, then for the error, its causes and those it gathers, `[how it is related, name,
// message, stack, key, value, key, value...]`. A getter that throws gives nothing.
const uncaughtReport = (thrown: unknown): unknown[] => {
  const guarded = <T>(f: () => T): T | undefined => {
    try {
      return f();
    } catch {
      return undefined;
    }
  };
  const field = (value: unknown): string => {
    const hook = reportHooks.field;
    const shown = guarded(() => (hook !== undefined ? hook(value) : typeof value === "string" ? "'" + value + "'" : shownReceiver(value)));
    return typeof shown === "string" ? shown : "...";
  };
  const errors: string[][] = [];
  const seen: unknown[] = [];
  const add = (error: unknown, relation: string): void => {
    if (errors.length >= 10 || seen.includes(error)) return;
    const read = (key: string): unknown => guarded(() => (error as Properties)[key]);
    const stack = isObject(error) ? read("stack") : undefined;
    if (typeof stack !== "string") {
      errors.push([relation, "", field(error), ""]);
      return;
    }
    seen.push(error);
    const own = guarded(() => (error as { name?: unknown }).name);
    const maker = guarded(() => (error as { constructor: { name?: unknown } }).constructor.name);
    // A subclass that sets no name is known by its class.
    const name = (own === undefined || own === "Error") && typeof maker === "string" && maker !== "" ? maker : own;
    const message = read("message");
    const entry = [relation, typeof name === "string" ? name : "Error", typeof message === "string" ? message : "", (guarded(() => hiddenArrow(error)) ?? "") + stack];
    for (const key of guarded(() => enumerableKeys(error)) ?? []) {
      if (!reportedKeys.includes(key)) entry.push(key, field(read(key)));
    }
    errors.push(entry);
    if (guarded(() => ownFlags(error, "cause") >= 0)) add(read("cause"), "caused by");
    const gathered = read("errors");
    if (__vela_native("isArray", gathered)) for (let at = 0; at < gathered.length; at++) if (at in gathered) add(gathered[at], "errors[" + at + "]");
  };
  add(thrown, "");
  const whole = reportHooks.whole;
  return [whole === undefined ? undefined : guarded(() => whole(thrown)), ...errors];
};

const finalized: unknown[] = [undefined, undefined];

// As V8's task does: one after the other, with no jobs in between.
const runFinalizers = (): void => {
  while (__vela_native("nextFinalized", finalized)) {
    const callback = finalized[0] as Callable;
    const held = finalized[1];
    finalized[0] = finalized[1] = undefined;
    callback(held);
  }
};

const runNativeImmediates = (): void => {
  const native = timerState.native;
  if (native.length === 0) return;
  // Also those that they add, as Node's `RunAndClearNativeImmediates`. After a throw the rest wait.
  let next = 0;
  try {
    while (next < native.length) native[next++]();
  } finally {
    timerState.native = native.slice(next);
    if (next === native.length) timerState.nativeRefed = false;
  }
  runJobs(false);
};

// The callbacks of the requests that ended: the ticks and microtasks run after each, as after
// any callback of the event loop. One that throws leaves the rest to the next call.
const runCompleted = (): void => {
  runJobs(false);
  const completed = timerState.completed;
  while (timerState.completedHead < completed.length) {
    const callback = completed[timerState.completedHead] as () => void;
    completed[timerState.completedHead++] = undefined;
    callback();
    runJobs(false);
  }
  completed.length = 0;
  timerState.completedHead = 0;
};

// What serves the sockets that are ready and the handles that were closed, once Node's
// `stream_wrap` set it (`internalBinding('vela_loop').setStreamHooks`): each call makes one
// callback, and says whether there was one to make.
const streamHooks: { ready: (() => boolean) | undefined; closed: (() => boolean) | undefined } = {
  ready: undefined,
  closed: undefined,
};

// What hears of the garbage collections (`setCollectionHook`).
const collectionHook: { run: (() => void) | undefined } = { run: undefined };

// Set by a timer or an immediate that throws. As in Node, its ticks and microtasks then wait for
// the next callback, even once a listener handled the throw.
let callbackThrew = false;
// A timer threw: the timers phase runs again, as Node's `RunTimers` calls `processTimers` again,
// and what is left of the queues runs at its end.
let timerThrew = false;
// What a throw left of a check phase, as Node's `outstandingQueue`: the check phase runs again
// for these alone, however few, and those queued since wait for the next one.
let outstanding: Immediate[] | undefined;

const runImmediates = (): void => {
  let queue = outstanding;
  if (queue === undefined) {
    queue = timerState.immediates;
    if (queue.length === 0) return;
    timerState.immediates = [];
  }
  outstanding = undefined;
  let next = 0;
  let threw = true;
  try {
    while (next < queue.length) {
      const immediate = queue[next++];
      if (immediate._destroyed) {
        continue;
      }
      retireImmediate(immediate);
      const callback = immediate._onImmediate as Callable;
      const args = immediate._argv;
      try {
        callTimer(immediate, callback, args);
      } finally {
        // The queue lives until the end of the phase; what the callback holds need not.
        immediate._onImmediate = undefined;
        // After its callback, which may still ask about the resource.
        destroyTimerResource(immediate[timerAsyncId]);
      }
      runJobs(false);
    }
    threw = false;
  } finally {
    if (threw) {
      if (next < queue.length) outstanding = queue.slice(next);
      callbackThrew = true;
    }
  }
};

// One phase of an event loop turn, which the host's loop (`Run::poll` in Rust) calls
// in Node's order: 0 runs the timers due (on the first turn waiting for a timer due within
// a millisecond, so that a zero timeout from the main module runs before an immediate),
// 1 the check phase (the immediates queued before it began), 2 only the job queues, after
// the host settled promises in the poll phase. The `nextTick` queue and the microtasks
// run after each callback. Returns what is left: 1 when immediates are queued, plus 2
// when one of them keeps the loop alive, plus 4 when native ones are (phase 7 runs those alone). When nothing is left, the host calls phase 3
// ('beforeExit', whose listeners may queue more work: the loop goes on if they did), then
// phase 4 ('exit'; `thrown` says whether the main module still awaits at its top level),
// which returns the exit code instead. Phase 6, in the poll phase, calls
// the callbacks of `FinalizationRegistry`s whose targets died. Phase 8 serves the sockets that are ready,
// also in the poll phase, and phase 9 those closed, in the closing phase. Phase 10, before the check phase, tells of
// the garbage collections. Phase 5 is a throw nothing caught
// (`thrown`): -1 when a listener handled it, so the loop goes on, else the exit code.
const loopTurn = (phase: number, first: boolean, thrown?: unknown): number => {
  if (phase === 0) {
    const now = __vela_native("loopNow", first);
    for (;;) {
      const timer = __vela_native("timerDue", now) as Timeout | undefined;
      if (timer === undefined) {
        break;
      }
      let threw = true;
      try {
        runTimer(timer);
        runJobs(false);
        threw = false;
      } finally {
        if (threw) callbackThrew = timerThrew = true;
      }
    }
    if (timerThrew) {
      timerThrew = false;
      runJobs(false);
    }
  } else if (phase === 1) {
    // Node's native ones run once for a check phase, not again for what a throw left of it.
    if (outstanding === undefined) runNativeImmediates();
    runImmediates();
  } else if (phase === 3) {
    const hook = exitHooks.beforeExit;
    if (hook !== undefined) {
      hook();
    }
    runJobs(false);
  } else if (phase === 4) {
    const hook = exitHooks.exit;
    return hook === undefined ? 0 : hook(thrown === true);
  } else if (phase === 5) {
    const hook = exitHooks.fatal;
    if (hook === undefined) {
      __vela_native("uncaughtReport", uncaughtReport(thrown));
      return 1;
    }
    // The queues go on after a throw a listener handled; one that throws again is
    // another uncaught exception, as Node delivers each.
    let last = thrown;
    let entry = mainModule.failed || !mainModule.ran ? __vela_entry_url : undefined;
    mainModule.failed = false;
    mainModule.ran = true;
    // A handler that throws ends the process at once (Node's kExceptionInFatalExceptionHandler).
    const handle = (): number => {
      try {
        return hook(last, entry);
      } catch (error) {
        last = error;
        return 7;
      }
    };
    let code = handle();
    const waits = callbackThrew;
    callbackThrew = false;
    // Node's noop immediate: what the ticks then run after, when nothing else is left.
    if (waits && code < 0) setImmediate(() => {});
    while (code < 0) {
      try {
        if (!waits) runCompleted();
        break;
      } catch (error) {
        last = error;
        entry = undefined;
        code = handle();
      }
    }
    // Node prints the error once nothing handled it: read now, so a handler that
    // changed how its `stack` is formatted (the REPL's) had its turn first.
    if (code >= 0) {
      __vela_native("uncaughtReport", uncaughtReport(last));
    }
    return code;
  } else {
    const next = phase === 8 ? streamHooks.ready : phase === 9 ? streamHooks.closed : undefined;
    if (next !== undefined) {
      while (next()) runJobs(false);
    }
    if (phase === 6) runFinalizers();
    else if (phase === 7) runNativeImmediates();
    else if (phase === 10) collectionHook.run?.();
    runCompleted();
  }
  const native = timerState.native.length > 0;
  return (native || timerState.immediates.length > 0 ? 1 : 0) + (timerState.refedImmediates > 0 || timerState.nativeRefed ? 2 : 0) + (native ? 4 : 0);
};
