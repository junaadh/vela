// Ported from Node.js v26.12.1, lib/internal/test_runner/mock/mock_timers.js
// (MIT: see crates/vela-node/LICENSE).

import EventEmitter from 'node:events';
import nodeTimers from 'node:timers';
import nodeTimersPromises from 'node:timers/promises';
import { AbortController, AbortSignal } from 'node:internal/abort_controller';
import { AbortError, codes } from 'node:internal/errors';
import { addAbortListener } from 'node:internal/events/abort_listener';
import PriorityQueue from 'node:internal/priority_queue';
import { TIMEOUT_MAX } from 'node:internal/timers';
import {
  validateAbortSignal,
  validateNumber,
  validateStringArray,
  validateUint32,
} from 'node:internal/validators';

const {
  ArrayPrototypeForEach,
  ArrayPrototypeIncludes,
  ArrayPrototypeSlice,
  DatePrototypeGetTime,
  DatePrototypeToString,
  FunctionPrototypeBind,
  FunctionPrototypeToString,
  NumberIsNaN,
  ObjectDefineProperties,
  ObjectDefineProperty,
  ObjectGetOwnPropertyDescriptor,
  ObjectGetOwnPropertyDescriptors,
  ObjectSetPrototypeOf,
  PromiseWithResolvers,
  ReflectApply,
  Symbol,
  SymbolDispose,
  globalThis,
} = primordials;

const { ERR_INVALID_ARG_VALUE, ERR_INVALID_STATE } = codes;

let kMock: symbol | undefined;
const kInitialEpoch = 0;

interface MockTimeoutNode {
  id: number;
  callback: (...args: unknown[]) => unknown;
  runAt: number;
  interval: number | undefined;
  args: unknown[];
  priorityQueuePosition?: number;
}

function compareTimersLists(a: MockTimeoutNode, b: MockTimeoutNode): number {
  return (a.runAt - b.runAt) || (a.id - b.id);
}

function setPosition(node: MockTimeoutNode, pos: number): void {
  node.priorityQueuePosition = pos;
}

function abortIt(signal: AbortSignal): Error {
  return new AbortError(undefined, { cause: signal.reason });
}

const SUPPORTED_APIS = [
  'setTimeout',
  'setInterval',
  'setImmediate',
  'Date',
  'scheduler.wait',
  'AbortSignal.timeout',
] as const;

type SupportedApi = typeof SUPPORTED_APIS[number];

const TIMERS_DEFAULT_INTERVAL = {
  __proto__: null,
  setImmediate: -1,
};

interface TimeoutOpts {
  id: number;
  callback: (...args: unknown[]) => unknown;
  runAt: number;
  interval: number | undefined;
  args: unknown[];
  clear: (timer: Timeout) => void;
}

class Timeout implements MockTimeoutNode {
  #clear: (timer: Timeout) => void;
  id: number;
  callback: (...args: unknown[]) => unknown;
  runAt: number;
  interval: number | undefined;
  args: unknown[];
  priorityQueuePosition?: number;

  constructor(opts: TimeoutOpts) {
    this.id = opts.id;
    this.callback = opts.callback;
    this.runAt = opts.runAt;
    this.interval = opts.interval;
    this.args = opts.args;
    this.#clear = opts.clear;
  }

  hasRef(): boolean {
    return true;
  }

  ref(): this {
    return this;
  }

  unref(): this {
    return this;
  }

  refresh(): this {
    return this;
  }

  close(): this {
    this.#clear(this);
    return this;
  }

  [SymbolDispose](): void {
    this.#clear(this);
  }
}

interface TimerPromiseOptions {
  signal?: AbortSignal;
}

export interface EnableOptions {
  apis?: SupportedApi[];
  now?: number | Date;
}

class MockTimers {
  #realSetTimeout: PropertyDescriptor | undefined;
  #realClearTimeout: PropertyDescriptor | undefined;
  #realSetInterval: PropertyDescriptor | undefined;
  #realClearInterval: PropertyDescriptor | undefined;
  #realSetImmediate: PropertyDescriptor | undefined;
  #realClearImmediate: PropertyDescriptor | undefined;

  #realPromisifiedSetTimeout: PropertyDescriptor | undefined;
  #realPromisifiedSetInterval: PropertyDescriptor | undefined;
  #realTimersPromisifiedSchedulerWait: ((delay?: number, options?: TimerPromiseOptions) => Promise<void>) | undefined;

  #realTimersSetTimeout: PropertyDescriptor | undefined;
  #realTimersClearTimeout: PropertyDescriptor | undefined;
  #realTimersSetInterval: PropertyDescriptor | undefined;
  #realTimersClearInterval: PropertyDescriptor | undefined;
  #realTimersSetImmediate: PropertyDescriptor | undefined;
  #realTimersClearImmediate: PropertyDescriptor | undefined;
  #realPromisifiedSetImmediate: PropertyDescriptor | undefined;

  #nativeDateDescriptor: PropertyDescriptor | undefined;
  #realAbortSignalTimeout: PropertyDescriptor | undefined;

  #timersInContext: SupportedApi[] = [];
  #isEnabled = false;
  #currentTimer = 1;
  #now = kInitialEpoch;

  #executionQueue = new PriorityQueue<Timeout>(compareTimersLists, setPosition);

  #setTimeout = FunctionPrototypeBind(this.#createTimer, this, false);
  #clearTimeout = FunctionPrototypeBind(this.#clearTimer, this);
  #setInterval = FunctionPrototypeBind(this.#createTimer, this, true);
  #clearInterval = FunctionPrototypeBind(this.#clearTimer, this);
  #clearImmediate = FunctionPrototypeBind(this.#clearTimer, this);

  #restoreSetImmediate(): void {
    if (this.#realSetImmediate) ObjectDefineProperty(globalThis, 'setImmediate', this.#realSetImmediate);
    if (this.#realClearImmediate) ObjectDefineProperty(globalThis, 'clearImmediate', this.#realClearImmediate);
    if (this.#realTimersSetImmediate) ObjectDefineProperty(nodeTimers, 'setImmediate', this.#realTimersSetImmediate);
    if (this.#realTimersClearImmediate) ObjectDefineProperty(nodeTimers, 'clearImmediate', this.#realTimersClearImmediate);
    if (this.#realPromisifiedSetImmediate) ObjectDefineProperty(nodeTimersPromises, 'setImmediate', this.#realPromisifiedSetImmediate);
  }

  #restoreOriginalSetInterval(): void {
    if (this.#realSetInterval) ObjectDefineProperty(globalThis, 'setInterval', this.#realSetInterval);
    if (this.#realClearInterval) ObjectDefineProperty(globalThis, 'clearInterval', this.#realClearInterval);
    if (this.#realTimersSetInterval) ObjectDefineProperty(nodeTimers, 'setInterval', this.#realTimersSetInterval);
    if (this.#realTimersClearInterval) ObjectDefineProperty(nodeTimers, 'clearInterval', this.#realTimersClearInterval);
    if (this.#realPromisifiedSetInterval) ObjectDefineProperty(nodeTimersPromises, 'setInterval', this.#realPromisifiedSetInterval);
  }

  #restoreOriginalSchedulerWait(): void {
    if (this.#realTimersPromisifiedSchedulerWait) {
      nodeTimersPromises.scheduler.wait = FunctionPrototypeBind(
        this.#realTimersPromisifiedSchedulerWait,
        this,
      );
    }
  }

  #restoreOriginalSetTimeout(): void {
    if (this.#realSetTimeout) ObjectDefineProperty(globalThis, 'setTimeout', this.#realSetTimeout);
    if (this.#realClearTimeout) ObjectDefineProperty(globalThis, 'clearTimeout', this.#realClearTimeout);
    if (this.#realTimersSetTimeout) ObjectDefineProperty(nodeTimers, 'setTimeout', this.#realTimersSetTimeout);
    if (this.#realTimersClearTimeout) ObjectDefineProperty(nodeTimers, 'clearTimeout', this.#realTimersClearTimeout);
    if (this.#realPromisifiedSetTimeout) ObjectDefineProperty(nodeTimersPromises, 'setTimeout', this.#realPromisifiedSetTimeout);
  }

  #storeOriginalSetImmediate(): void {
    this.#realSetImmediate = ObjectGetOwnPropertyDescriptor(globalThis, 'setImmediate');
    this.#realClearImmediate = ObjectGetOwnPropertyDescriptor(globalThis, 'clearImmediate');
    this.#realTimersSetImmediate = ObjectGetOwnPropertyDescriptor(nodeTimers, 'setImmediate');
    this.#realTimersClearImmediate = ObjectGetOwnPropertyDescriptor(nodeTimers, 'clearImmediate');
    this.#realPromisifiedSetImmediate = ObjectGetOwnPropertyDescriptor(nodeTimersPromises, 'setImmediate');
  }

  #storeOriginalSetInterval(): void {
    this.#realSetInterval = ObjectGetOwnPropertyDescriptor(globalThis, 'setInterval');
    this.#realClearInterval = ObjectGetOwnPropertyDescriptor(globalThis, 'clearInterval');
    this.#realTimersSetInterval = ObjectGetOwnPropertyDescriptor(nodeTimers, 'setInterval');
    this.#realTimersClearInterval = ObjectGetOwnPropertyDescriptor(nodeTimers, 'clearInterval');
    this.#realPromisifiedSetInterval = ObjectGetOwnPropertyDescriptor(nodeTimersPromises, 'setInterval');
  }

  #storeOriginalSchedulerWait(): void {
    this.#realTimersPromisifiedSchedulerWait = FunctionPrototypeBind(
      nodeTimersPromises.scheduler.wait,
      this,
    );
  }

  #storeOriginalSetTimeout(): void {
    this.#realSetTimeout = ObjectGetOwnPropertyDescriptor(globalThis, 'setTimeout');
    this.#realClearTimeout = ObjectGetOwnPropertyDescriptor(globalThis, 'clearTimeout');
    this.#realTimersSetTimeout = ObjectGetOwnPropertyDescriptor(nodeTimers, 'setTimeout');
    this.#realTimersClearTimeout = ObjectGetOwnPropertyDescriptor(nodeTimers, 'clearTimeout');
    this.#realPromisifiedSetTimeout = ObjectGetOwnPropertyDescriptor(nodeTimersPromises, 'setTimeout');
  }

  #storeOriginalAbortSignalTimeout(): void {
    this.#realAbortSignalTimeout = ObjectGetOwnPropertyDescriptor(AbortSignal, 'timeout');
  }

  #restoreOriginalAbortSignalTimeout(): void {
    if (this.#realAbortSignalTimeout) {
      ObjectDefineProperty(AbortSignal, 'timeout', ObjectSetPrototypeOf(this.#realAbortSignalTimeout, null));
    }
  }

  #createTimer(
    isInterval: boolean,
    callback: (...args: unknown[]) => unknown,
    delay = 1,
    ...args: unknown[]
  ): Timeout {
    if (delay > TIMEOUT_MAX) {
      delay = 1;
    }

    const timerId = this.#currentTimer++;
    const opts: TimeoutOpts = {
      id: timerId,
      callback,
      runAt: this.#now + delay,
      interval: isInterval ? delay : undefined,
      args,
      clear: this.#clearTimeout,
    };

    const timer = new Timeout(opts);
    this.#executionQueue.insert(timer);
    return timer;
  }

  #clearTimer(timer?: Timeout): void {
    if (timer?.priorityQueuePosition !== undefined) {
      this.#executionQueue.removeAt(timer.priorityQueuePosition);
      timer.priorityQueuePosition = undefined;
      timer.interval = undefined;
    }
  }

  #createDate(): DateConstructor {
    kMock ??= Symbol('MockTimers');
    const mockSymbol = kMock;
    const NativeDateConstructor = this.#nativeDateDescriptor!.value as DateConstructor & { isMock?: boolean };
    if (NativeDateConstructor.isMock) {
      throw new ERR_INVALID_STATE('Date is already being mocked!');
    }

    type MockDateCtor = {
      (year?: number | string | Date, month?: number, date?: number, hours?: number, minutes?: number, seconds?: number, ms?: number): string;
      new (year?: number | string | Date, month?: number, date?: number, hours?: number, minutes?: number, seconds?: number, ms?: number): Date;
      now: () => number;
      parse: typeof Date.parse;
      UTC: typeof Date.UTC;
      toString: () => string;
      prototype: Date;
      [key: symbol]: MockTimers;
      isMock: boolean;
    };

    const MockDate = function MockDate(
      this: unknown,
      year?: number | string | Date,
      month?: number,
      date?: number,
      hours?: number,
      minutes?: number,
      seconds?: number,
      ms?: number,
    ): Date | string {
      const mockTimersSource = (MockDate as MockDateCtor)[mockSymbol];
      const nativeDate = mockTimersSource.#nativeDateDescriptor!.value as DateConstructor;

      if (!new.target) {
        return DatePrototypeToString(new nativeDate(mockTimersSource.#now));
      }

      switch (arguments.length) {
        case 0:
          return new nativeDate(mockTimersSource.#now);
        case 1:
          return new nativeDate(year as number | string | Date);
        case 2:
          return new nativeDate(year as number, month as number);
        case 3:
          return new nativeDate(year as number, month as number, date as number);
        case 4:
          return new nativeDate(year as number, month as number, date as number, hours as number);
        case 5:
          return new nativeDate(year as number, month as number, date as number, hours as number, minutes as number);
        case 6:
          return new nativeDate(year as number, month as number, date as number, hours as number, minutes as number, seconds as number);
        default:
          return new nativeDate(year as number, month as number, date as number, hours as number, minutes as number, seconds as number, ms as number);
      }
    } as MockDateCtor;

    const { prototype: _prototype, ...dateProps } = ObjectGetOwnPropertyDescriptors(NativeDateConstructor);

    ObjectDefineProperties(MockDate, dateProps);

    MockDate.now = function now(): number {
      return MockDate[mockSymbol].#now;
    };

    MockDate.toString = function toString(): string {
      return FunctionPrototypeToString(MockDate[mockSymbol].#nativeDateDescriptor!.value as (...a: unknown[]) => unknown);
    };

    ObjectDefineProperties(MockDate, {
      [mockSymbol]: {
        enumerable: false,
        configurable: false,
        writable: false,
        value: this,
      },
      isMock: {
        enumerable: true,
        configurable: false,
        writable: false,
        value: true,
      },
    });

    MockDate.prototype = NativeDateConstructor.prototype;
    MockDate.parse = NativeDateConstructor.parse;
    MockDate.UTC = NativeDateConstructor.UTC;
    MockDate.prototype.toUTCString = NativeDateConstructor.prototype.toUTCString;
    return MockDate as DateConstructor;
  }

  async * #setIntervalPromisified<T>(
    interval?: number,
    result?: T,
    options?: TimerPromiseOptions,
  ): AsyncGenerator<T | undefined, void, unknown> {
    const emitter = new EventEmitter();

    let abortListener: { [Symbol.dispose](): void } | undefined;
    if (options?.signal) {
      validateAbortSignal(options.signal, 'options.signal');

      if (options.signal.aborted) {
        throw abortIt(options.signal);
      }

      abortListener = addAbortListener(options.signal, () => {
        emitter.emit('error', abortIt(options.signal!));
      });
    }

    const eventIt = EventEmitter.on(emitter, 'data');
    const timer = this.#createTimer(true, () => emitter.emit('data'), interval, options);

    try {
      while (true) {
        const next = await eventIt.next();
        if (next.done) break;
        yield result;
      }
    } finally {
      abortListener?.[Symbol.dispose]();
      this.#clearInterval(timer);
    }
  }

  #setImmediate(callback: (...args: unknown[]) => unknown, ...args: unknown[]): Timeout {
    return this.#createTimer(
      false,
      callback,
      TIMERS_DEFAULT_INTERVAL.setImmediate,
      ...args,
    );
  }

  async #promisifyTimer<T>({
    timerFn,
    clearFn,
    ms,
    result,
    options,
  }: {
    timerFn: (cb: () => void, ms?: number) => Timeout;
    clearFn: (timer: Timeout) => void;
    ms?: number;
    result?: T;
    options?: TimerPromiseOptions;
  }): Promise<T | undefined> {
    const { promise, resolve, reject } = PromiseWithResolvers<void>();

    let abortListener: { [Symbol.dispose](): void } | undefined;
    if (options?.signal) {
      validateAbortSignal(options.signal, 'options.signal');

      if (options.signal.aborted) {
        throw abortIt(options.signal);
      }

      abortListener = addAbortListener(options.signal, () => {
        reject(abortIt(options.signal!));
      });
    }

    const timer = timerFn(() => resolve(), ms);

    try {
      await promise;
      return result;
    } finally {
      abortListener?.[Symbol.dispose]();
      clearFn(timer);
    }
  }

  #setImmediatePromisified<T>(result?: T, options?: TimerPromiseOptions): Promise<T | undefined> {
    return this.#promisifyTimer({
      timerFn: FunctionPrototypeBind(this.#setImmediate, this),
      clearFn: FunctionPrototypeBind(this.#clearImmediate, this),
      ms: TIMERS_DEFAULT_INTERVAL.setImmediate,
      result,
      options,
    });
  }

  #setTimeoutPromisified<T>(ms?: number, result?: T, options?: TimerPromiseOptions): Promise<T | undefined> {
    return this.#promisifyTimer({
      timerFn: FunctionPrototypeBind(this.#setTimeout, this),
      clearFn: FunctionPrototypeBind(this.#clearTimeout, this),
      ms,
      result,
      options,
    });
  }

  #assertTimersAreEnabled(): void {
    if (!this.#isEnabled) {
      throw new ERR_INVALID_STATE(
        'You should enable MockTimers first by calling the .enable function',
      );
    }
  }

  #assertTimeArg(time: number): void {
    if (time < 0) {
      throw new ERR_INVALID_ARG_VALUE('time', 'positive integer', time);
    }
  }

  #isValidDateWithGetTime(maybeDate: unknown): maybeDate is Date {
    try {
      DatePrototypeGetTime(maybeDate as Date);
      return true;
    } catch {
      return false;
    }
  }

  #toggleEnableTimers(activate: boolean): void {
    const toFake: Record<SupportedApi, () => void> = {
      'scheduler.wait': () => {
        this.#storeOriginalSchedulerWait();
        nodeTimersPromises.scheduler.wait = (delay?: number, options?: TimerPromiseOptions) =>
          this.#setTimeoutPromisified(delay, undefined, options) as Promise<void>;
      },
      'setTimeout': () => {
        this.#storeOriginalSetTimeout();
        ObjectDefineProperty(globalThis, 'setTimeout', { __proto__: null, configurable: true, writable: true, value: this.#setTimeout });
        ObjectDefineProperty(globalThis, 'clearTimeout', { __proto__: null, configurable: true, writable: true, value: this.#clearTimeout });
        ObjectDefineProperty(nodeTimers, 'setTimeout', { __proto__: null, configurable: true, writable: true, value: this.#setTimeout });
        ObjectDefineProperty(nodeTimers, 'clearTimeout', { __proto__: null, configurable: true, writable: true, value: this.#clearTimeout });
        ObjectDefineProperty(nodeTimersPromises, 'setTimeout', {
          __proto__: null,
          configurable: true,
          writable: true,
          value: FunctionPrototypeBind(this.#setTimeoutPromisified, this),
        });
      },
      'setInterval': () => {
        this.#storeOriginalSetInterval();
        ObjectDefineProperty(globalThis, 'setInterval', { __proto__: null, configurable: true, writable: true, value: this.#setInterval });
        ObjectDefineProperty(globalThis, 'clearInterval', { __proto__: null, configurable: true, writable: true, value: this.#clearInterval });
        ObjectDefineProperty(nodeTimers, 'setInterval', { __proto__: null, configurable: true, writable: true, value: this.#setInterval });
        ObjectDefineProperty(nodeTimers, 'clearInterval', { __proto__: null, configurable: true, writable: true, value: this.#clearInterval });
        ObjectDefineProperty(nodeTimersPromises, 'setInterval', {
          __proto__: null,
          configurable: true,
          writable: true,
          value: FunctionPrototypeBind(this.#setIntervalPromisified, this),
        });
      },
      'setImmediate': () => {
        this.#storeOriginalSetImmediate();
        const boundSetImmediate = FunctionPrototypeBind(this.#setImmediate, this);
        ObjectDefineProperty(globalThis, 'setImmediate', { __proto__: null, configurable: true, writable: true, value: boundSetImmediate });
        ObjectDefineProperty(globalThis, 'clearImmediate', { __proto__: null, configurable: true, writable: true, value: this.#clearImmediate });
        ObjectDefineProperty(nodeTimers, 'setImmediate', { __proto__: null, configurable: true, writable: true, value: boundSetImmediate });
        ObjectDefineProperty(nodeTimers, 'clearImmediate', { __proto__: null, configurable: true, writable: true, value: this.#clearImmediate });
        ObjectDefineProperty(nodeTimersPromises, 'setImmediate', {
          __proto__: null,
          configurable: true,
          writable: true,
          value: FunctionPrototypeBind(this.#setImmediatePromisified, this),
        });
      },
      'Date': () => {
        const desc = ObjectGetOwnPropertyDescriptor(globalThis, 'Date');
        this.#nativeDateDescriptor = desc ? ObjectSetPrototypeOf(desc, null) : undefined;
        ObjectDefineProperty(globalThis, 'Date', { __proto__: null, configurable: true, writable: true, value: this.#createDate() });
      },
      'AbortSignal.timeout': () => {
        this.#storeOriginalAbortSignalTimeout();
        const mock = this;
        ObjectDefineProperty(AbortSignal, 'timeout', {
          __proto__: null,
          configurable: true,
          writable: true,
          value: function timeout(delay: number): AbortSignal {
            validateUint32(delay, 'delay', false);
            const controller = new AbortController();
            mock.#setTimeout(() => {
              controller.abort();
            }, delay);
            return controller.signal;
          },
        });
      },
    };

    const toReal: Record<SupportedApi, () => void> = {
      'scheduler.wait': () => { this.#restoreOriginalSchedulerWait(); },
      'setTimeout': () => { this.#restoreOriginalSetTimeout(); },
      'setInterval': () => { this.#restoreOriginalSetInterval(); },
      'setImmediate': () => { this.#restoreSetImmediate(); },
      'Date': () => {
        if (this.#nativeDateDescriptor) {
          ObjectDefineProperty(globalThis, 'Date', this.#nativeDateDescriptor);
        }
      },
      'AbortSignal.timeout': () => { this.#restoreOriginalAbortSignalTimeout(); },
    };

    const target = activate ? toFake : toReal;
    ArrayPrototypeForEach(this.#timersInContext, (timer: SupportedApi) => target[timer]());
    this.#isEnabled = activate;
  }

  tick(time = 1): void {
    this.#assertTimersAreEnabled();
    this.#assertTimeArg(time);

    this.#now += time;
    let timer = this.#executionQueue.peek();
    while (timer) {
      if (timer.runAt > this.#now) break;
      ReflectApply(timer.callback, undefined, timer.args);

      const afterCallback = this.#executionQueue.peek();
      if (afterCallback?.id === timer.id) {
        this.#executionQueue.shift();
        timer.priorityQueuePosition = undefined;
      }

      if (timer.interval !== undefined) {
        timer.runAt += timer.interval;
        this.#executionQueue.insert(timer);
      }

      timer = this.#executionQueue.peek();
    }
  }

  enable(options?: EnableOptions): void {
    const internalOptions: EnableOptions = {
      apis: ArrayPrototypeSlice(SUPPORTED_APIS) as SupportedApi[],
      now: 0,
      ...options,
    };
    if (this.#isEnabled) {
      throw new ERR_INVALID_STATE('MockTimers is already enabled!');
    }

    if (typeof internalOptions.now === 'number' && NumberIsNaN(internalOptions.now)) {
      throw new ERR_INVALID_ARG_VALUE('now', internalOptions.now, `epoch must be a positive integer received ${internalOptions.now}`);
    }

    internalOptions.now ||= 0;
    internalOptions.apis ||= [...SUPPORTED_APIS];

    validateStringArray(internalOptions.apis, 'options.apis');
    ArrayPrototypeForEach(internalOptions.apis, (timer: string) => {
      if (!ArrayPrototypeIncludes(SUPPORTED_APIS, timer)) {
        throw new ERR_INVALID_ARG_VALUE(
          'options.apis',
          timer,
          `option ${timer} is not supported`,
        );
      }
    });
    this.#timersInContext = internalOptions.apis;

    if (this.#isValidDateWithGetTime(internalOptions.now)) {
      this.#now = DatePrototypeGetTime(internalOptions.now);
    } else if (validateNumber(internalOptions.now, 'initialTime') === undefined) {
      this.#assertTimeArg(internalOptions.now as number);
      this.#now = internalOptions.now as number;
    }

    this.#toggleEnableTimers(true);
  }

  setTime(time = kInitialEpoch): void {
    validateNumber(time, 'time');
    this.#assertTimeArg(time);
    this.#assertTimersAreEnabled();

    this.#now = time;
  }

  [SymbolDispose](): void {
    this.reset();
  }

  reset(): void {
    if (!this.#isEnabled) return;

    this.#toggleEnableTimers(false);
    this.#timersInContext = [];
    this.#now = kInitialEpoch;

    let timer = this.#executionQueue.peek();
    while (timer) {
      this.#executionQueue.shift();
      timer = this.#executionQueue.peek();
    }
  }

  runAll(): void {
    this.#assertTimersAreEnabled();
    const longestTimer = this.#executionQueue.peekBottom();
    if (!longestTimer) return;
    this.tick(longestTimer.runAt - this.#now);
  }
}

export { MockTimers };
