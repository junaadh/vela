// Ported from Node.js v26.12.1, lib/internal/test_runner/test.js
// (MIT: see crates/vela-node/LICENSE).

import assert from 'node:assert';
import { AsyncResource } from 'node:async_hooks';
import { availableParallelism } from 'node:os';
import { relative } from 'node:path';
import { clearTimeout, setTimeout } from 'node:timers';
import { AbortController, type AbortSignal } from 'node:internal/abort_controller';
import { innerOk } from 'node:internal/assert/utils';
import { AbortError, codes, exitCodes } from 'node:internal/errors';
import { kResistStopPropagation } from 'node:internal/event_target';
import { addAbortListener } from 'node:internal/events/abort_listener';
import { TIMEOUT_MAX } from 'node:internal/timers';
import { fileURLToPath } from 'node:internal/url';
import { kEmptyObject, once as runOnce, setOwnProperty } from 'node:internal/util';
import { isPromise, isRegExp } from 'node:internal/util/types';
import {
  validateAbortSignal,
  validateFunction,
  validateNumber,
  validateObject,
  validateOneOf,
  validateString,
  validateUint32,
} from 'node:internal/validators';
import { getAssertionMap, type AssertFn } from 'node:internal/test_runner/assert';
import { MockTracker } from 'node:internal/test_runner/mock/mock';
import { SnapshotManager } from 'node:internal/test_runner/snapshot';
import {
  evaluateTagFilters,
  kEmptyTagArray,
  validateAndCanonicalizeTagValues,
  type TagFilterAst,
} from 'node:internal/test_runner/tag_filter';
import {
  TestsStream,
  type TestDetails,
  type TestDirective,
  type TestLocation,
} from 'node:internal/test_runner/tests_stream';
import {
  createDeferredCallback,
  createSeededGenerator,
  countCompletedTest,
  getCallerLocation,
  isTestFailureError,
  reporterScope,
  testChannel,
  type CoverageSummary,
  type HarnessCounters,
} from 'node:internal/test_runner/utils';

const {
  ArrayFrom,
  ArrayPrototypeEvery,
  ArrayPrototypeJoin,
  ArrayPrototypePush,
  ArrayPrototypePushApply,
  ArrayPrototypeShift,
  ArrayPrototypeSlice,
  ArrayPrototypeSome,
  ArrayPrototypeSplice,
  ArrayPrototypeUnshift,
  ArrayPrototypeUnshiftApply,
  BigInt,
  Error,
  FunctionPrototype,
  MathFloor,
  MathMax,
  MathRound,
  Number,
  NumberPrototypeToFixed,
  ObjectFreeze,
  ObjectKeys,
  ObjectSeal,
  Promise,
  PromisePrototypeThen,
  PromiseResolve,
  PromiseWithResolvers,
  ReflectApply,
  RegExpPrototypeExec,
  SafeMap,
  SafePromiseAll,
  SafePromiseAllReturnVoid,
  SafePromiseRace,
  SafeSet,
  StringPrototypeStartsWith,
  StringPrototypeTrim,
  Symbol,
  SymbolDispose,
  Boolean,
  ObjectCreate,
} = primordials;

const { kGenericUserError } = exitCodes;
const { ERR_INVALID_ARG_TYPE, ERR_INVALID_ARG_VALUE, ERR_TEST_FAILURE } = codes;
const { bigint: hrtime } = process.hrtime;

const kCallbackAndPromisePresent = 'callbackAndPromisePresent';
const kCancelledByParent = 'cancelledByParent';
const kAborted = 'testAborted';
const kParentAlreadyFinished = 'parentAlreadyFinished';
const kSubtestsFailed = 'subtestsFailed';
const kTestCodeFailure = 'testCodeFailure';
const kTestTimeoutFailure = 'testTimeoutFailure';
const kExpectedFailure = 'expectedFailure';
const kHookFailure = 'hookFailed';
const kDefaultTimeout = null;
const noop = (): void => {};
const kShouldAbort = Symbol('kShouldAbort');
const kHookNames: string[] = ObjectSeal(['before', 'after', 'beforeEach', 'afterEach']);
type HookName = 'before' | 'after' | 'beforeEach' | 'afterEach';

const kUnwrapErrors: Set<string> = new SafeSet<string>()
  .add(kTestCodeFailure)
  .add(kHookFailure)
  .add('uncaughtException')
  .add('unhandledRejection');

let assertObj: Map<string, AssertFn> | undefined;
let noopTestStream: TestsStream | undefined;

const kRunOnceOptions = { __proto__: null, preserveReturnValue: true };

function setUnion(a: Set<string>, b: Set<string>): Set<string> {
  const result: Set<string> = new SafeSet(a);
  b.forEach((value) => {
    result.add(value);
  });
  return result;
}

export interface TestConfig {
  cwd: string;
  only: boolean;
  timeout: number;
  sourceMaps: boolean;
  updateSnapshots: boolean;
  forceExit: boolean;
  randomize: boolean;
  randomSeed: number | undefined;
  testNamePatterns: RegExp[] | null;
  testSkipPatterns: RegExp[] | null;
  testTagFilters: TagFilterAst[] | null;
  lineCoverage?: number;
  branchCoverage?: number;
  functionCoverage?: number;
}

interface PreviousAttemptChild {
  name: string;
  line: number;
  column: number;
  file: string;
}

interface PreviousAttemptEntry {
  passed_on_attempt?: number;
  duration_ms?: number;
  children?: PreviousAttemptChild[];
}

export interface TestHarness {
  config: TestConfig;
  counters: HarnessCounters;
  success: boolean;
  watching: boolean;
  buildPromise: Promise<void> | null;
  bootstrapPromise: Promise<void> | null;
  buildSuites: Promise<void>[];
  isWaitingForBuildPhase: boolean;
  shouldColorizeTestFiles: boolean;
  isFilteringByName: boolean;
  isFilteringByOnly: boolean;
  isFilteringByTags: boolean;
  snapshotManager: SnapshotManager | null;
  previousRuns: Record<string, PreviousAttemptEntry>[] | null;
  globalTeardownFunction?: (() => unknown) | null;
  coverage: () => CoverageSummary | null;
  teardown: (kill?: boolean) => Promise<void>;
  resetCounters: () => void;
  runBootstrap: () => Promise<unknown>;
  waitForBuildPhase: () => Promise<void>;
}

function lazyAssertObject(harness: TestHarness): Map<string, AssertFn> {
  if (assertObj === undefined) {
    assertObj = getAssertionMap();
    harness.snapshotManager = new SnapshotManager(harness.config.updateSnapshots);

    if (!assertObj.has('snapshot')) {
      assertObj.set('snapshot', harness.snapshotManager.createAssert() as AssertFn);
    }

    if (!assertObj.has('fileSnapshot')) {
      assertObj.set('fileSnapshot', harness.snapshotManager.createFileAssert() as AssertFn);
    }
  }
  return assertObj;
}

type DisposablePromise = Promise<void> & { [Symbol.dispose]?: () => void };

function stopTest(timeout: number | null, signal: AbortSignal): DisposablePromise {
  const deferred = PromiseWithResolvers<void>();
  const abortListener = addAbortListener(signal, () => deferred.resolve());
  let timer: ReturnType<typeof setTimeout> | undefined;
  let disposeFunction: () => void;

  if (timeout === kDefaultTimeout) {
    disposeFunction = abortListener[Symbol.dispose];
  } else {
    timer = setTimeout(() => deferred.resolve(), timeout);
    timer.unref();
    const timedOutPromise = PromisePrototypeThen(deferred.promise, () => {
      throw new ERR_TEST_FAILURE(
        `test timed out after ${timeout}ms`,
        kTestTimeoutFailure,
      );
    });
    setOwnProperty(deferred, 'promise', timedOutPromise);

    disposeFunction = () => {
      abortListener[Symbol.dispose]();
      if (timer !== undefined) {
        clearTimeout(timer);
      }
    };
  }

  setOwnProperty(deferred.promise, SymbolDispose, disposeFunction);
  return deferred.promise as DisposablePromise;
}

function testMatchesPattern(test: Test, patterns: RegExp[]): boolean {
  const matchesByNameOrParent = ArrayPrototypeSome(patterns, (re: RegExp) =>
    RegExpPrototypeExec(re, test.name) !== null,
  ) || (test.parent !== null && testMatchesPattern(test.parent, patterns));
  if (matchesByNameOrParent) return true;

  const testNameWithAncestors = StringPrototypeTrim(test.getTestNameWithAncestors());

  return ArrayPrototypeSome(patterns, (re: RegExp) =>
    RegExpPrototypeExec(re, testNameWithAncestors) !== null,
  );
}

interface PlanOptions {
  wait?: boolean | number;
}

class TestPlan {
  #waitIndefinitely = false;
  #planPromise: {
    promise: Promise<void>;
    resolve: () => void;
    reject: (err: unknown) => void;
  } | null = null;
  #timeoutId: ReturnType<typeof setTimeout> | null = null;
  expected: number;
  actual: number;
  wait: boolean | number | undefined;

  constructor(count: number, options: PlanOptions = kEmptyObject as PlanOptions) {
    validateUint32(count, 'count');
    validateObject(options, 'options');
    this.expected = count;
    this.actual = 0;

    const { wait } = options;
    if (typeof wait === 'boolean') {
      this.wait = wait;
      this.#waitIndefinitely = wait;
    } else if (typeof wait === 'number') {
      validateNumber(wait, 'options.wait', 0, TIMEOUT_MAX);
      this.wait = wait;
    } else if (wait !== undefined) {
      throw new ERR_INVALID_ARG_TYPE('options.wait', ['boolean', 'number'], wait);
    }
  }

  #planMet(): boolean {
    return this.actual === this.expected;
  }

  #createTimeout(reject: (err: unknown) => void): ReturnType<typeof setTimeout> {
    return setTimeout(() => {
      const err = new ERR_TEST_FAILURE(
        `plan timed out after ${this.wait}ms with ${this.actual} assertions when expecting ${this.expected}`,
        kTestTimeoutFailure,
      );
      reject(err);
    }, this.wait as number);
  }

  check(): Promise<void> | undefined {
    if (this.#planMet()) {
      if (this.#timeoutId) {
        clearTimeout(this.#timeoutId);
        this.#timeoutId = null;
      }
      if (this.#planPromise) {
        const { resolve } = this.#planPromise;
        resolve();
        this.#planPromise = null;
      }
      return undefined;
    }

    if (!this.#shouldWait()) {
      throw new ERR_TEST_FAILURE(
        `plan expected ${this.expected} assertions but received ${this.actual}`,
        kTestCodeFailure,
      );
    }

    if (!this.#planPromise) {
      const { promise, resolve, reject } = PromiseWithResolvers<void>();
      this.#planPromise = { promise, resolve, reject };

      if (!this.#waitIndefinitely) {
        this.#timeoutId = this.#createTimeout(reject);
      }
    }

    return this.#planPromise!.promise;
  }

  count(): void {
    this.actual++;
    if (this.#planPromise) {
      this.check();
    }
  }

  #shouldWait(): boolean {
    return this.wait !== undefined && this.wait !== false;
  }
}

export interface WaitForOptions {
  interval?: number;
  timeout?: number;
}

class TestContext {
  #assert: Record<string, (...args: unknown[]) => unknown> | undefined;
  #test: Test;

  constructor(test: Test) {
    this.#test = test;
  }

  get signal(): AbortSignal {
    return this.#test.signal;
  }

  get name(): string {
    return this.#test.name;
  }

  get filePath(): string | undefined {
    return this.#test.entryFile;
  }

  get fullName(): string {
    return getFullName(this.#test);
  }

  get error(): unknown {
    return this.#test.error;
  }

  get passed(): boolean {
    return this.#test.passed;
  }

  get attempt(): number {
    return this.#test.attempt ?? 0;
  }

  get tags(): readonly string[] {
    return this.#test.tags;
  }

  get workerId(): number | undefined {
    const envWorkerId = process.env.NODE_TEST_WORKER_ID;
    return Number(envWorkerId) || undefined;
  }

  diagnostic(message: string): void {
    this.#test.diagnostic(message);
  }

  log(message: string, data?: unknown): void {
    this.#test.log(message, data);
  }

  plan(count: number, options: PlanOptions = kEmptyObject as PlanOptions): void {
    if (this.#test.plan !== null) {
      throw new ERR_TEST_FAILURE(
        'cannot set plan more than once',
        kTestCodeFailure,
      );
    }

    this.#test.plan = new TestPlan(count, options);
  }

  get assert(): Record<string, (...args: unknown[]) => unknown> {
    if (this.#assert === undefined) {
      const test = this.#test;
      const map = lazyAssertObject(test.root.harness!);
      const assertProxy: Record<string, (...args: unknown[]) => unknown> = ObjectCreate(null);

      this.#assert = assertProxy;
      map.forEach((method, name) => {
        assertProxy[name] = (...args: unknown[]) => {
          if (test.plan !== null) {
            test.plan.count();
          }
          return ReflectApply(method as (...a: unknown[]) => unknown, this, args);
        };
      });

      if (!map.has('ok')) {
        function ok(...args: unknown[]): void {
          if (test.plan !== null) {
            test.plan.count();
          }
          innerOk(ok, ...args);
        }

        assertProxy.ok = ok;
      }
    }
    return this.#assert;
  }

  get mock(): MockTracker {
    this.#test.mock ??= new MockTracker();
    return this.#test.mock;
  }

  runOnly(value: boolean): void {
    this.#test.runOnlySubtests = !!value;
  }

  skip(message?: string): void {
    this.#test.skip(message);
  }

  todo(message?: string): void {
    this.#test.todo(message);
  }

  test(name?: unknown, options?: unknown, fn?: unknown): Promise<void> {
    const overrides = {
      loc: getCallerLocation(),
    };

    const { plan } = this.#test;
    if (plan !== null) {
      plan.count();
    }

    const subtest = this.#test.createSubtest(
      Test, name, options, fn, overrides,
    );

    return subtest.start();
  }

  before(fn: (...args: unknown[]) => unknown, options?: HookOptions): void {
    this.#test.createHook('before', fn, {
      ...options,
      parent: this.#test,
      hookType: 'before',
      loc: getCallerLocation(),
    });
  }

  after(fn: (...args: unknown[]) => unknown, options?: HookOptions): void {
    this.#test.createHook('after', fn, {
      ...options,
      parent: this.#test,
      hookType: 'after',
      loc: getCallerLocation(),
    });
  }

  beforeEach(fn: (...args: unknown[]) => unknown, options?: HookOptions): void {
    this.#test.createHook('beforeEach', fn, {
      ...options,
      parent: this.#test,
      hookType: 'beforeEach',
      loc: getCallerLocation(),
    });
  }

  afterEach(fn: (...args: unknown[]) => unknown, options?: HookOptions): void {
    this.#test.createHook('afterEach', fn, {
      ...options,
      parent: this.#test,
      hookType: 'afterEach',
      loc: getCallerLocation(),
    });
  }

  waitFor<T>(condition: () => T | Promise<T>, options: WaitForOptions = kEmptyObject as WaitForOptions): Promise<T> {
    validateFunction(condition, 'condition');
    validateObject(options, 'options');

    const {
      interval = 50,
      timeout = 1000,
    } = options;

    validateNumber(interval, 'options.interval', 0, TIMEOUT_MAX);
    validateNumber(timeout, 'options.timeout', 0, TIMEOUT_MAX);

    const { promise, resolve, reject } = PromiseWithResolvers<T>();
    const noError = Symbol();
    let cause: unknown = noError;
    let pollerId: ReturnType<typeof setTimeout> | undefined;
    let timeoutId: ReturnType<typeof setTimeout> | undefined;

    const done = (err: unknown, result?: T): void => {
      if (pollerId !== undefined) clearTimeout(pollerId);
      if (timeoutId !== undefined) clearTimeout(timeoutId);

      if (err === noError) {
        resolve(result as T);
      } else {
        reject(err);
      }
    };

    timeoutId = setTimeout(() => {
      const err = new Error('waitFor() timed out') as Error & { cause?: unknown };

      if (cause !== noError) {
        err.cause = cause;
      }

      done(err);
    }, timeout);

    const poller = async (): Promise<void> => {
      try {
        const result = await condition();
        done(noError, result);
      } catch (err) {
        cause = err;
        pollerId = setTimeout(poller, interval);
      }
    };

    poller();
    return promise;
  }
}

class SuiteContext {
  #suite: Test;

  constructor(suite: Test) {
    this.#suite = suite;
  }

  get signal(): AbortSignal {
    return this.#suite.signal;
  }

  get name(): string {
    return this.#suite.name;
  }

  get filePath(): string | undefined {
    return this.#suite.entryFile;
  }

  get fullName(): string {
    return getFullName(this.#suite);
  }

  get passed(): boolean {
    return this.#suite.passed;
  }

  get attempt(): number {
    return this.#suite.attempt ?? 0;
  }

  diagnostic(message: string): void {
    this.#suite.diagnostic(message);
  }

  log(message: string, data?: unknown): void {
    this.#suite.log(message, data);
  }
}

interface ParsedExpectFailure {
  label: string | undefined;
  match: unknown;
}

function parseExpectFailure(expectFailure: unknown): false | ParsedExpectFailure {
  if (expectFailure === undefined || expectFailure === false) {
    return false;
  }

  if (typeof expectFailure === 'string') {
    return { label: expectFailure, match: undefined };
  }

  if (typeof expectFailure === 'function' || isRegExp(expectFailure)) {
    return { label: undefined, match: expectFailure };
  }

  if (typeof expectFailure !== 'object' || expectFailure === null) {
    return { label: undefined, match: undefined };
  }

  const obj = expectFailure as Record<string, unknown>;
  const keys = ObjectKeys(obj);
  if (keys.length === 0) {
    throw new ERR_INVALID_ARG_VALUE('options.expectFailure', expectFailure, 'must not be an empty object');
  }

  if (ArrayPrototypeEvery(keys, (k: string) => k === 'match' || k === 'label')) {
    return {
      label: obj.label as string | undefined,
      match: obj.match,
    };
  }

  return { label: undefined, match: expectFailure };
}

export interface TestOptions {
  fn?: (...args: unknown[]) => unknown;
  name?: string;
  parent?: Test | null;
  harness?: TestHarness;
  concurrency?: boolean | number;
  entryFile?: string;
  expectFailure?: unknown;
  loc?: [number, number, string];
  only?: boolean;
  timeout?: number | null;
  todo?: boolean | string;
  skip?: boolean | string;
  signal?: AbortSignal;
  plan?: number;
  tags?: unknown;
}

export interface HookOptions {
  parent?: Test;
  hookType?: HookName;
  loc?: [number, number, string];
  timeout?: number;
  signal?: AbortSignal;
}

interface DeferredSubtest {
  promise: Promise<void>;
  resolve: () => void;
  reject: (err: unknown) => void;
  test: Test;
}

interface RunArgs {
  ctx: TestContext | SuiteContext;
  args: (TestContext | SuiteContext)[];
}

class Test extends AsyncResource {
  reportedType = 'test';
  abortController: AbortController;
  outerSignal: AbortSignal | undefined;
  signal: AbortSignal;
  #reportedSubtest = false;
  #tagsArray: readonly string[] | null = null;
  #ctx: TestContext | undefined;

  name: string;
  parent: Test | null;
  root: Test;
  harness: TestHarness | null;
  config: TestConfig;
  concurrency: number;
  nesting: number;
  only: boolean | undefined;
  reporter: TestsStream;
  runOnlySubtests: boolean;
  childNumber: number;
  timeout: number | null;
  entryFile: string | undefined;
  testDisambiguator: Map<string, number> | undefined;
  nextTestId = 1;
  testId: number;
  testNumber: number;
  outputSubtestCount: number;
  diagnostics: string[];
  filtered: boolean;
  filteredByName: boolean;
  filteredByTag: boolean;
  hasOnlyTests: boolean;
  tagSet: Set<string>;

  fn: (...args: unknown[]) => unknown;
  mock: MockTracker | null;
  plan: TestPlan | null;
  expectedAssertions: number | undefined;
  cancelled: boolean;
  expectFailure: false | ParsedExpectFailure;
  skipped: boolean;
  isTodo: boolean;
  startTime: bigint | null;
  endTime: bigint | null;
  replayedDurationNs: bigint | undefined;
  passed: boolean;
  error: unknown;
  attempt: number | undefined;
  passedAttempt: number | undefined;
  message: string | null | undefined;
  activeSubtests: number;
  subtestQueueRandom: (() => number) | null;
  pendingSubtests: DeferredSubtest[];
  pendingSubtestsScheduled: boolean;
  readySubtests: Map<number, Test>;
  unfinishedSubtests: Set<Test>;
  subtestsPromise: { promise: Promise<void>; resolve: () => void; reject: (err: unknown) => void } | null;
  subtests: Test[];
  nextReportOrder: number;
  reportOrder: number;
  waitingOn: number;
  finished: boolean;
  reported = false;
  buildPhaseFinished = false;
  buildSuite?: Promise<void>;
  hookType?: HookName;
  loc: TestLocation | undefined;
  hooks: {
    before: TestHook[];
    after: TestHook[];
    beforeEach: TestHook[];
    afterEach: TestHook[];
    ownAfterEachCount: number;
  };

  constructor(options: TestOptions) {
    super('Test');

    let { fn, name, parent } = options;
    const { concurrency, entryFile, expectFailure, loc, only, timeout, todo, skip, signal, plan } = options;
    const rawTags = options.tags;

    if (typeof fn !== 'function') {
      fn = noop;
    }

    if (typeof name !== 'string' || name === '') {
      name = fn.name || '<anonymous>';
    }

    if (!(parent instanceof Test)) {
      parent = null;
    }

    this.name = name;
    this.parent = parent;
    this.testNumber = 0;
    this.outputSubtestCount = 0;
    this.diagnostics = [];
    this.filtered = false;
    this.filteredByName = false;
    this.filteredByTag = false;
    this.hasOnlyTests = false;

    const ownTags = rawTags !== undefined
      ? validateAndCanonicalizeTagValues(rawTags, 'options.tags')
      : kEmptyTagArray;

    const ownTagSet: Set<string> = new SafeSet(ownTags);
    this.tagSet = parent !== null && parent.tagSet.size > 0
      ? setUnion(parent.tagSet, ownTagSet)
      : ownTagSet;

    if (parent === null) {
      this.root = this;
      this.harness = options.harness!;
      this.config = this.harness.config;
      this.concurrency = 1;
      this.nesting = 0;
      this.only = this.config.only;
      this.reporter = new TestsStream();
      this.runOnlySubtests = this.only;
      this.childNumber = 0;
      this.timeout = kDefaultTimeout;
      this.entryFile = entryFile;
      this.testDisambiguator = new SafeMap();
      this.nextTestId = 1;
      this.testId = 0;
    } else {
      const nesting = parent.parent === null ? parent.nesting : parent.nesting + 1;
      const { config, isFilteringByName, isFilteringByOnly, isFilteringByTags } = parent.root.harness!;

      this.root = parent.root;
      this.harness = null;
      this.config = config;
      this.concurrency = parent.concurrency;
      this.nesting = nesting;
      this.only = only;
      this.reporter = parent.reporter;
      this.runOnlySubtests = false;
      this.childNumber = parent.subtests.length + 1;
      this.timeout = parent.timeout;
      this.entryFile = parent.entryFile;
      this.testId = this.root.nextTestId++;

      if (isFilteringByName) {
        this.filteredByName = this.willBeFilteredByName();
        if (!this.filteredByName) {
          for (let t: Test | null = this.parent; t !== null && t.filteredByName; t = t.parent) {
            t.filteredByName = false;
          }
        }
      }

      if (isFilteringByTags) {
        this.filteredByTag = this.willBeFilteredByTags();
        if (!this.filteredByTag) {
          for (let t: Test | null = this.parent; t !== null && t.filteredByTag; t = t.parent) {
            t.filteredByTag = false;
          }
        }
      }

      if (isFilteringByOnly) {
        if (this.only) {
          this.parent!.runOnlySubtests = true;

          if (this.parent === this.root || this.parent!.startTime === null) {
            for (let t: Test | null = this.parent; t !== null && !t.hasOnlyTests; t = t.parent) {
              t.hasOnlyTests = true;
            }
          }
        } else if (this.only === false) {
          fn = noop;
        }
      } else if (only || this.parent!.runOnlySubtests) {
        const warning =
          "'only' and 'runOnly' require the --test-only command-line option.";
        this.diagnostic(warning);
      }
    }

    switch (typeof concurrency) {
      case 'number':
        validateUint32(concurrency, 'options.concurrency', true);
        this.concurrency = concurrency;
        break;

      case 'boolean':
        if (concurrency) {
          this.concurrency = parent === null
            ? MathMax(availableParallelism() - 1, 1)
            : Infinity;
        } else {
          this.concurrency = 1;
        }
        break;

      default:
        if (concurrency != null) {
          throw new ERR_INVALID_ARG_TYPE('options.concurrency', ['boolean', 'number'], concurrency);
        }
    }

    if (timeout != null && timeout !== Infinity) {
      validateNumber(timeout, 'options.timeout', 0, TIMEOUT_MAX);
      this.timeout = timeout;
    } else if (timeout == null) {
      const cliTimeout = this.config.timeout;
      if (cliTimeout != null && cliTimeout !== Infinity) {
        validateNumber(cliTimeout, 'this.config.timeout', 0, TIMEOUT_MAX);
        this.timeout = cliTimeout;
      }
    }

    if (skip) {
      fn = noop;
    }

    this.abortController = new AbortController();
    this.outerSignal = signal;
    this.signal = this.abortController.signal;

    validateAbortSignal(signal, 'options.signal');

    this.outerSignal?.addEventListener(
      'abort',
      this.#abortHandler,
      { __proto__: null, [kResistStopPropagation]: true } as Record<string | symbol, unknown>,
    );

    this.fn = fn;
    this.mock = null;
    this.plan = null;
    this.expectedAssertions = plan;
    this.cancelled = false;
    this.expectFailure = parseExpectFailure(expectFailure) || (this.parent?.expectFailure ?? false);
    this.skipped = skip !== undefined && skip !== false;
    this.isTodo = (todo !== undefined && todo !== false) || Boolean(this.parent?.isTodo);
    this.startTime = null;
    this.endTime = null;
    this.passed = false;
    this.error = null;
    this.attempt = undefined;
    this.passedAttempt = undefined;
    this.message = typeof skip === 'string'
      ? skip
      : typeof todo === 'string'
        ? todo
        : null;
    this.activeSubtests = 0;
    this.subtestQueueRandom = this.config.randomize && this.config.randomSeed !== undefined
      ? createSeededGenerator(this.config.randomSeed)
      : null;
    this.pendingSubtests = [];
    this.pendingSubtestsScheduled = false;
    this.readySubtests = new SafeMap();
    this.unfinishedSubtests = new SafeSet();
    this.subtestsPromise = null;
    this.subtests = [];
    this.nextReportOrder = 1;
    this.reportOrder = 0;
    this.waitingOn = 0;
    this.finished = false;
    this.hooks = {
      before: [],
      after: [],
      beforeEach: [],
      afterEach: [],
      ownAfterEachCount: 0,
    };

    if (loc === undefined) {
      this.loc = undefined;
    } else {
      const resolvedLoc: TestLocation = {
        line: loc[0],
        column: loc[1],
        file: loc[2],
      };

      if (resolvedLoc.file && StringPrototypeStartsWith(resolvedLoc.file, 'file://')) {
        resolvedLoc.file = fileURLToPath(resolvedLoc.file);
      }
      this.loc = resolvedLoc;
    }

    if (this.loc != null && this.loc.file && this.root.harness?.previousRuns != null) {
      const baseIdentifier = `${relative(this.config.cwd, this.loc.file)}:${this.loc.line}:${this.loc.column}`;
      let testIdentifier = baseIdentifier;
      const disambiguator = this.root.testDisambiguator!.get(baseIdentifier);
      if (disambiguator !== undefined) {
        testIdentifier += `:(${disambiguator})`;
        this.root.testDisambiguator!.set(baseIdentifier, disambiguator + 1);
      } else {
        this.root.testDisambiguator!.set(baseIdentifier, 1);
      }
      this.attempt = this.root.harness.previousRuns.length;
      const previousAttempt = this.root.harness.previousRuns[this.attempt - 1]?.[testIdentifier];
      if (previousAttempt != null) {
        this.passedAttempt = previousAttempt.passed_on_attempt;
        if (previousAttempt.duration_ms !== undefined) {
          this.replayedDurationNs = BigInt(MathRound(previousAttempt.duration_ms * 1_000_000));
        }
        this.fn = () => {
          if (this.reportedType !== 'suite') {
            this.startTime = hrtime();
            this.endTime = this.startTime + (this.replayedDurationNs ?? 0n);
          }
          for (let i = 0; i < (previousAttempt.children?.length ?? 0); i++) {
            const child = previousAttempt.children![i];
            const t = this.createSubtest(Test, child.name, {}, noop, {
              loc: [child.line, child.column, child.file],
            });
            t.startTime = hrtime();
            t.endTime = t.startTime + (t.replayedDurationNs ?? 0n);
            if (this.reportedType !== 'suite') {
              t.start();
            }
          }
        };
      }
    }
  }

  get tags(): readonly string[] {
    if (this.#tagsArray !== null) {
      return this.#tagsArray;
    }
    this.#tagsArray = this.tagSet.size === 0
      ? kEmptyTagArray
      : ObjectFreeze(ArrayFrom(this.tagSet));
    return this.#tagsArray;
  }

  applyFilters(): void {
    if (this.error) {
      return;
    }

    if (this.filteredByName) {
      this.filtered = true;
      return;
    }

    if (this.root.harness!.isFilteringByOnly && !this.only && !this.hasOnlyTests) {
      if (this.parent!.runOnlySubtests ||
          this.parent!.hasOnlyTests ||
          this.only === false) {
        this.filtered = true;
        return;
      }
    }

    if (this.filteredByTag) {
      this.filtered = true;
    }
  }

  willBeFilteredByName(): boolean {
    const { testNamePatterns, testSkipPatterns } = this.config;

    if (testNamePatterns && !testMatchesPattern(this, testNamePatterns)) {
      return true;
    }
    if (testSkipPatterns && testMatchesPattern(this, testSkipPatterns)) {
      return true;
    }
    return false;
  }

  willBeFilteredByTags(): boolean {
    if (this.config.testTagFilters === null) {
      return false;
    }
    return !evaluateTagFilters(this.config.testTagFilters, this.tagSet);
  }

  getTestNameWithAncestors(): string {
    if (!this.parent) return '';
    return `${this.parent.getTestNameWithAncestors()} ${this.name}`;
  }

  hasConcurrency(): boolean {
    return this.concurrency > this.activeSubtests;
  }

  addPendingSubtest(deferred: DeferredSubtest): void {
    ArrayPrototypePush(this.pendingSubtests, deferred);
  }

  schedulePendingSubtests(): void {
    if (this.pendingSubtestsScheduled) {
      return;
    }

    this.pendingSubtestsScheduled = true;
    queueMicrotask(() => {
      this.pendingSubtestsScheduled = false;
      this.processPendingSubtests();
    });
  }

  assignReportOrder(subtest: Test): void {
    if (subtest.reportOrder === 0) {
      subtest.reportOrder = this.nextReportOrder++;
    }
  }

  dequeuePendingSubtest(): DeferredSubtest | undefined {
    if (!this.subtestQueueRandom || this.pendingSubtests.length < 2) {
      return ArrayPrototypeShift(this.pendingSubtests);
    }

    const index = MathFloor(this.subtestQueueRandom() * this.pendingSubtests.length);
    return ArrayPrototypeSplice(this.pendingSubtests, index, 1)[0];
  }

  async processPendingSubtests(): Promise<void> {
    while (this.pendingSubtests.length > 0 && this.hasConcurrency()) {
      const deferred = this.dequeuePendingSubtest();
      if (!deferred) break;
      const test = deferred.test;
      this.assignReportOrder(test);
      test.reporter.dequeue(
        test.nesting,
        test.loc,
        test.name,
        this.reportedType,
        test.testId,
        this.testId,
        test.tags,
      );
      await test.run();
      deferred.resolve();
    }
  }

  addReadySubtest(subtest: Test): void {
    this.assignReportOrder(subtest);
    this.readySubtests.set(subtest.reportOrder, subtest);

    if (this.unfinishedSubtests.delete(subtest) &&
        this.unfinishedSubtests.size === 0) {
      this.subtestsPromise?.resolve();
    }
  }

  processReadySubtestRange(canSend: boolean): void {
    const start = this.waitingOn;
    const end = start + this.readySubtests.size;

    for (let i = start; i < end; i++) {
      const subtest = this.readySubtests.get(i);
      if (subtest === undefined) {
        return;
      }

      canSend ||= this.isClearToSend();
      if (!canSend) {
        return;
      }

      subtest.finalize();
      this.readySubtests.delete(i);
    }
  }

  createSubtest<T extends Test>(
    Factory: new (options: TestOptions) => T,
    name: unknown,
    options: unknown,
    fn: unknown,
    overrides?: Partial<TestOptions>,
  ): T {
    if (typeof name === 'function') {
      fn = name;
    } else if (name !== null && typeof name === 'object') {
      fn = options;
      options = name;
    } else if (typeof options === 'function') {
      fn = options;
    }

    if (options === null || typeof options !== 'object') {
      options = kEmptyObject;
    }

    let parent: Test = this;

    const preventAddingSubtests = this.finished || this.buildPhaseFinished;
    if (preventAddingSubtests) {
      while (parent.parent !== null) {
        parent = parent.parent;
      }
    }

    const test = new Factory({
      fn: fn as ((...args: unknown[]) => unknown) | undefined,
      name: name as string | undefined,
      parent,
      ...(options as TestOptions),
      ...overrides,
    });

    if (parent.waitingOn === 0) {
      parent.waitingOn = test.childNumber;
      parent.subtestsPromise = PromiseWithResolvers<void>();
    }

    if (preventAddingSubtests) {
      test.fail(
        new ERR_TEST_FAILURE(
          'test could not be started because its parent finished',
          kParentAlreadyFinished,
        ),
      );
    }

    ArrayPrototypePush(parent.subtests, test);
    return test;
  }

  #abortHandler = (): void => {
    const error = (this.outerSignal?.reason || new AbortError('The test was aborted')) as Error & { failureType?: string };
    error.failureType = kAborted;
    this.#cancel(error);
  };

  #cancel(error?: unknown): void {
    if (this.endTime !== null || this.error !== null) {
      return;
    }

    this.fail(error ||
      new ERR_TEST_FAILURE(
        'test did not finish before its parent and was cancelled',
        kCancelledByParent,
      ),
    );
    this.cancelled = true;
    this.abortController.abort();
  }

  computeInheritedHooks(): void {
    if (this.parent!.hooks.beforeEach.length > 0) {
      ArrayPrototypeUnshiftApply(
        this.hooks.beforeEach,
        ArrayPrototypeSlice(this.parent!.hooks.beforeEach),
      );
    }

    if (this.parent!.hooks.afterEach.length > 0) {
      ArrayPrototypePushApply(
        this.hooks.afterEach,
        ArrayPrototypeSlice(this.parent!.hooks.afterEach),
      );
    }
  }

  createHook(name: HookName, fn: (...args: unknown[]) => unknown, options: HookOptions): void {
    validateOneOf(name, 'hook name', kHookNames);
    const hook = new TestHook(fn, options);
    if (name === 'before' || name === 'after') {
      hook.run = runOnce(hook.run, kRunOnceOptions) as (args?: RunArgs) => Promise<void>;
    }
    if (name === 'before' && this.startTime !== null) {
      PromisePrototypeThen(hook.run(this.getRunArgs()), () => {
        if (hook.error != null) {
          this.fail(hook.error);
        }
      });
    }
    if (name === 'afterEach') {
      ArrayPrototypeSplice(this.hooks[name], this.hooks.ownAfterEachCount, 0, hook);
      this.hooks.ownAfterEachCount++;
    } else {
      ArrayPrototypePush(this.hooks[name], hook);
    }
  }

  fail(err: unknown): void {
    if (this.error !== null) {
      return;
    }

    if (this.expectFailure) {
      if (typeof this.expectFailure === 'object' &&
          this.expectFailure.match !== undefined) {
        const { match: validation } = this.expectFailure;
        try {
          const errObj = err as { code?: unknown; failureType?: unknown; cause?: unknown } | null;
          const errorToCheck = (
            errObj?.code === 'ERR_TEST_FAILURE' &&
            errObj?.failureType === kTestCodeFailure &&
            errObj.cause
          )
            ? errObj.cause
            : err;
          assert.throws(() => { throw errorToCheck; }, validation as Parameters<typeof assert.throws>[1]);
        } catch (e) {
          this.passed = false;
          const wrapped = new ERR_TEST_FAILURE(
            'The test failed, but the error did not match the expected validation',
            kTestCodeFailure,
          ) as Error & { cause?: unknown };
          wrapped.cause = e;
          this.error = wrapped;
          return;
        }
      }
      this.passed = true;
    } else {
      this.passed = false;
    }

    this.error = err;
  }

  pass(): void {
    if (this.error == null && this.expectFailure && !this.skipped) {
      this.passed = false;
      this.error = new ERR_TEST_FAILURE(
        'test was expected to fail but passed',
        kExpectedFailure,
      );
      return;
    }
    if (this.error !== null) {
      return;
    }

    if (this.skipped || this.isTodo) {
      this.passed = true;
      return;
    }

    if (this.expectFailure) {
      this.passed = false;
      this.error = new ERR_TEST_FAILURE(
        'Test passed but was expected to fail',
        kTestCodeFailure,
      );
      return;
    }

    this.passed = true;
  }

  skip(message?: string): void {
    this.skipped = true;
    this.message = message;
  }

  todo(message?: string): void {
    this.isTodo = true;
    this.message = message;
  }

  diagnostic(message: string): void {
    ArrayPrototypePush(this.diagnostics, message);
  }

  log(message: string, data?: unknown): void {
    validateString(message, 'message');
    this.reporter.log(
      this.nesting,
      this.loc,
      message,
      data,
      this.name,
      this.testId,
      this.parent?.testId,
    );
  }

  start(): Promise<void> {
    this.applyFilters();

    if (this.filtered) {
      noopTestStream ??= new TestsStream();
      this.reporter = noopTestStream;
      this.run = this.filteredRun;
    } else {
      this.testNumber = ++this.parent!.outputSubtestCount;
    }

    this.parent!.unfinishedSubtests.add(this);
    this.reporter.enqueue(
      this.nesting,
      this.loc,
      this.name,
      this.reportedType,
      this.testId,
      this.parent?.testId,
      this.tags,
    );
    if (this.root.harness!.buildPromise || !this.parent!.hasConcurrency()) {
      const deferred = PromiseWithResolvers<void>();
      setOwnProperty(deferred, 'test', this);
      this.parent!.addPendingSubtest(deferred as DeferredSubtest);
      return deferred.promise;
    }

    if (this.parent!.subtestQueueRandom) {
      const deferred = PromiseWithResolvers<void>();
      setOwnProperty(deferred, 'test', this);
      this.parent!.addPendingSubtest(deferred as DeferredSubtest);
      this.parent!.schedulePendingSubtests();
      return deferred.promise;
    }

    this.parent!.assignReportOrder(this);
    this.reporter.dequeue(
      this.nesting,
      this.loc,
      this.name,
      this.reportedType,
      this.testId,
      this.parent?.testId,
      this.tags,
    );
    return this.run();
  }

  [kShouldAbort](): boolean {
    if (this.signal.aborted || this.outerSignal?.aborted) {
      this.#abortHandler();
      return true;
    }
    return false;
  }

  getCtx(): TestContext {
    this.#ctx ??= new TestContext(this);
    return this.#ctx;
  }

  getRunArgs(): RunArgs {
    const ctx = this.getCtx();
    return { ctx, args: [ctx] };
  }

  async runHook(hook: HookName, args: RunArgs): Promise<void> {
    validateOneOf(hook, 'hook name', kHookNames);
    try {
      const hooks = this.hooks[hook];
      for (let i = 0; i < hooks.length; ++i) {
        const h = hooks[i];
        await h.run(args);
        if (h.error) {
          throw h.error;
        }
      }
    } catch (err) {
      const error = new ERR_TEST_FAILURE(`failed running ${hook} hook`, kHookFailure) as Error & { cause?: unknown };
      error.cause = isTestFailureError(err) ? (err as { cause?: unknown }).cause : err;
      throw error;
    }
  }

  async filteredRun(): Promise<void> {
    this.pass();
    this.subtests = [];
    this.report = noop;
    queueMicrotask(() => this.postRun());
  }

  async run(): Promise<void> {
    if (this.parent !== null) {
      this.parent.activeSubtests++;
      this.computeInheritedHooks();
    }
    this.startTime ??= hrtime();

    const channelContext = this.hookType === undefined ? {
      __proto__: null,
      name: this.name,
      nesting: this.nesting,
      file: this.entryFile,
      type: this.reportedType,
    } : null;

    if (this[kShouldAbort]()) {
      this.postRun();
      return;
    }

    const hookArgs = this.getRunArgs();
    const { args, ctx } = hookArgs;

    if (this.plan === null && this.expectedAssertions) {
      (ctx as TestContext).plan(this.expectedAssertions);
    }

    const wasSkippedBeforeRun = this.skipped;

    const after = async (): Promise<void> => {
      if (this.hooks.after.length > 0) {
        await this.runHook('after', hookArgs);
      }
    };
    const afterEach = runOnce(async () => {
      if (this.parent && this.parent.hooks.afterEach.length > 0 && !wasSkippedBeforeRun) {
        await this.parent.runHook('afterEach', hookArgs);
      }
    }, kRunOnceOptions) as () => Promise<void>;

    let stopPromise: DisposablePromise | undefined;

    let publishEnd = (): void => { testChannel.end.publish(channelContext); };
    let publishError = (err: unknown): void => {
      testChannel.error.publish({ __proto__: null, ...channelContext, error: err });
    };

    try {
      if (this.parent && this.parent.hooks.before.length > 0) {
        await this.parent.runHook('before', this.parent.getRunArgs());
      }
      if (this.parent && this.parent.hooks.beforeEach.length > 0 && !this.skipped) {
        await this.parent.runHook('beforeEach', hookArgs);
      }
      stopPromise = stopTest(this.timeout, this.signal);
      const runArgs: unknown[] = ArrayPrototypeSlice(args);

      let testFn = this.fn;
      if (channelContext !== null && testChannel.start.hasSubscribers) {
        const baseFn = this.fn;
        testFn = (...fnArgs: unknown[]) => testChannel.start.runStores(channelContext, () => {
          publishEnd = AsyncResource.bind(publishEnd);
          publishError = AsyncResource.bind(publishError);
          return ReflectApply(baseFn, this, fnArgs);
        }, undefined);
      }

      const promises: Promise<unknown>[] = [];
      if (this.fn.length === runArgs.length + 1) {
        const { promise, cb } = createDeferredCallback();
        ArrayPrototypePush(runArgs, cb);

        const ret = this.runInAsyncScope(testFn, ctx, ...runArgs);

        if (isPromise(ret)) {
          this.fail(new ERR_TEST_FAILURE(
            'passed a callback but also returned a Promise',
            kCallbackAndPromisePresent,
          ));
          ArrayPrototypePush(promises, ret as Promise<unknown>);
        } else {
          ArrayPrototypePush(promises, PromiseResolve(promise));
        }
      } else {
        const promise = this.runInAsyncScope(testFn, ctx, ...runArgs);
        ArrayPrototypePush(promises, PromiseResolve(promise));
      }

      ArrayPrototypePush(promises, stopPromise);

      await SafePromiseRace(promises);

      this[kShouldAbort]();

      if (this.subtestsPromise !== null) {
        await SafePromiseRace([this.subtestsPromise.promise, stopPromise]);
      }

      if (this.plan !== null) {
        const planPromise = this.plan.check();
        if (planPromise) {
          await SafePromiseRace([planPromise, stopPromise]);
        }
      }

      this.pass();
      await afterEach();
      await after();
    } catch (err) {
      if (channelContext !== null && testChannel.error.hasSubscribers) {
        publishError(err);
      }
      if (isTestFailureError(err)) {
        if ((err as { failureType?: unknown }).failureType === kTestTimeoutFailure) {
          this.#cancel(err);
        } else {
          this.fail(err);
        }
      } else {
        this.fail(new ERR_TEST_FAILURE(err, kTestCodeFailure));
      }
      try { await afterEach(); } catch { /* ignore */ }
      try { await after(); } catch { /* ignore */ }
    } finally {
      stopPromise?.[Symbol.dispose]?.();

      if (this.parent !== null) {
        this.abortController.abort();
      }

      if (channelContext !== null && testChannel.end.hasSubscribers) {
        publishEnd();
      }
    }

    if (this.parent !== null || typeof this.hookType === 'string') {
      this.postRun();
    } else if (this.config.forceExit) {
      const promises: Promise<void>[] = [];
      const reporters = reporterScope.reporters ?? [];

      for (let i = 0; i < reporters.length; i++) {
        const { destination } = reporters[i];
        const dest = destination as { on?: (ev: string, cb: () => void) => void; closed?: boolean; close?: (cb: () => void) => void };

        ArrayPrototypePush(promises, new Promise<void>((resolve) => {
          if (typeof dest.on === 'function') {
            dest.on('unpipe', () => {
              if (!dest.closed && typeof dest.close === 'function') {
                dest.close(resolve);
              } else {
                resolve();
              }
            });
          } else {
            resolve();
          }
        }));
      }

      this.harness!.teardown();
      await SafePromiseAllReturnVoid(promises);
      process.exit();
    }
  }

  postRun(pendingSubtestsError?: unknown): void {
    this.endTime ??= hrtime();
    this.startTime ??= this.endTime;

    this.pendingSubtests = [];
    let failed = 0;
    for (let i = 0; i < this.subtests.length; i++) {
      const subtest = this.subtests[i];

      if (!subtest.finished) {
        subtest.#cancel(pendingSubtestsError);
        subtest.postRun(pendingSubtestsError);
      }
      if (!subtest.passed && !subtest.isTodo) {
        failed++;
      }
    }

    if ((this.passed || this.parent === null) && failed > 0) {
      const subtestString = `subtest${failed > 1 ? 's' : ''}`;
      const msg = `${failed} ${subtestString} failed`;

      this.fail(new ERR_TEST_FAILURE(msg, kSubtestsFailed));
    }

    this.outerSignal?.removeEventListener('abort', this.#abortHandler);
    this.mock?.reset();

    if (this.parent !== null) {
      if (!this.filtered) {
        const report = this.getReportDetails();
        report.details.passed = this.passed;
        this.testNumber ||= ++this.parent.outputSubtestCount;
        this.reporter.complete(
          this.nesting, this.loc, this.testNumber, this.name,
          report.details, report.directive, this.testId, this.parent.testId, this.tags,
        );
        this.parent.activeSubtests--;
      }

      this.parent.addReadySubtest(this);
      this.parent.processReadySubtestRange(false);
      this.parent.processPendingSubtests();
    } else if (!this.reported) {
      const {
        diagnostics,
        harness,
        loc,
        nesting,
        reporter,
      } = this;

      this.reported = true;
      reporter.plan(nesting, loc, harness!.counters.topLevel);

      const coverage = harness!.coverage();
      harness!.snapshotManager?.writeSnapshotFiles();
      for (let i = 0; i < diagnostics.length; i++) {
        reporter.diagnostic(nesting, loc, diagnostics[i]);
      }

      const duration = this.duration();
      reporter.diagnostic(nesting, loc, `tests ${harness!.counters.tests}`);
      reporter.diagnostic(nesting, loc, `suites ${harness!.counters.suites}`);
      reporter.diagnostic(nesting, loc, `pass ${harness!.counters.passed}`);
      reporter.diagnostic(nesting, loc, `fail ${harness!.counters.failed}`);
      reporter.diagnostic(nesting, loc, `cancelled ${harness!.counters.cancelled}`);
      reporter.diagnostic(nesting, loc, `skipped ${harness!.counters.skipped}`);
      reporter.diagnostic(nesting, loc, `todo ${harness!.counters.todo}`);
      reporter.diagnostic(nesting, loc, `duration_ms ${duration}`);

      if (coverage) {
        const coverages = [
          { __proto__: null, actual: coverage.totals.coveredLinePercent, threshold: this.config.lineCoverage ?? 0, name: 'line' },
          { __proto__: null, actual: coverage.totals.coveredBranchPercent, threshold: this.config.branchCoverage ?? 0, name: 'branch' },
          { __proto__: null, actual: coverage.totals.coveredFunctionPercent, threshold: this.config.functionCoverage ?? 0, name: 'function' },
        ];

        for (let i = 0; i < coverages.length; i++) {
          const { threshold, actual, name } = coverages[i];
          if (actual < threshold) {
            harness!.success = false;
            process.exitCode = kGenericUserError;
            reporter.diagnostic(nesting, loc, `Error: ${NumberPrototypeToFixed(actual, 2)}% ${name} coverage does not meet threshold of ${threshold}%.`, 'error');
          }
        }

        reporter.coverage(nesting, loc, coverage);
      }

      reporter.summary(
        nesting, loc?.file, harness!.success, { ...harness!.counters }, duration,
      );

      if (harness!.watching) {
        this.reported = false;
        harness!.resetCounters();
        assertObj = undefined;
      } else {
        reporter.end();
      }
    }
  }

  isClearToSend(): boolean {
    return this.parent === null || (
      this.parent.waitingOn === this.reportOrder && this.parent.isClearToSend()
    );
  }

  finalize(): void {
    this.processReadySubtestRange(true);

    this.report();
    this.parent!.waitingOn++;
    this.finished = true;

    if (this.parent === this.root &&
        this.root.waitingOn > this.root.subtests.length) {
      this.root.run();
    }
  }

  duration(): number {
    return Number((this.endTime ?? 0n) - (this.startTime ?? 0n)) / 1_000_000;
  }

  getReportDetails(): { details: TestDetails & { passed_on_attempt?: number }; directive: TestDirective | undefined } {
    let directive: TestDirective | undefined;
    const details: TestDetails & { passed_on_attempt?: number } = {
      duration_ms: this.duration(),
    };

    if (this.skipped) {
      directive = this.reporter.getSkip(this.message ?? undefined);
    } else if (this.isTodo) {
      directive = this.reporter.getTodo(this.message ?? undefined);
    } else if (this.expectFailure) {
      const message = typeof this.expectFailure === 'object'
        ? this.expectFailure.label
        : this.expectFailure;
      directive = this.reporter.getXFail(message);
    }

    if (this.reportedType) {
      details.type = this.reportedType;
    }
    if (!this.passed) {
      details.error = this.error;
    }
    if (this.attempt !== undefined) {
      details.attempt = this.attempt;
    }
    if (this.passedAttempt !== undefined) {
      details.passed_on_attempt = this.passedAttempt;
    }

    if (this.parent && this.parent !== this.root) {
      const parts: string[] = [];
      for (let t: Test | null = this.parent; t !== null && t !== t.root; t = t.parent) {
        ArrayPrototypeUnshift(parts, t.name);
      }
      if (parts.length > 0) {
        details.classname = ArrayPrototypeJoin(parts, '.');
      }
    }

    return { details, directive };
  }

  report(): void {
    countCompletedTest(this as {
      nesting: number;
      reportedType: string;
      passed: boolean;
      isTodo: boolean;
      skipped: boolean;
      cancelled: boolean;
      root: { harness: TestHarness };
    });
    if (this.outputSubtestCount > 0) {
      this.reporter.plan(this.subtests[0].nesting, this.loc, this.outputSubtestCount);
    } else {
      this.reportStarted();
    }
    const report = this.getReportDetails();

    if (this.passed) {
      this.reporter.ok(
        this.nesting, this.loc, this.testNumber, this.name,
        report.details, report.directive, this.testId,
        this.parent?.testId, this.tags,
      );
    } else {
      this.reporter.fail(
        this.nesting, this.loc, this.testNumber, this.name,
        report.details, report.directive, this.testId,
        this.parent?.testId, this.tags,
      );
    }

    for (let i = 0; i < this.diagnostics.length; i++) {
      this.reporter.diagnostic(this.nesting, this.loc, this.diagnostics[i]);
    }
  }

  reportStarted(): void {
    if (this.#reportedSubtest || this.parent === null) {
      return;
    }
    this.#reportedSubtest = true;
    this.parent.reportStarted();
    this.reporter.start(
      this.nesting,
      this.loc,
      this.name,
      this.testId,
      this.parent?.testId,
      this.tags,
    );
  }

  clearExecutionTime(): void {
    this.startTime = hrtime();
    this.endTime = null;
  }
}

class TestHook extends Test {
  reportedType = 'hook';
  #args: RunArgs | undefined;
  parentTest: Test;

  constructor(fn: (...args: unknown[]) => unknown, options: HookOptions) {
    const { hookType, loc, parent, timeout, signal } = options;
    super({
      fn,
      loc,
      timeout,
      signal,
      harness: parent!.root.harness!,
    });
    this.parentTest = parent!;
    this.hookType = hookType;
  }

  run(args?: RunArgs): Promise<void> {
    if (this.error && !this.outerSignal?.aborted) {
      this.passed = false;
      this.error = null;
      this.abortController.abort();
      this.abortController = new AbortController();
      this.signal = this.abortController.signal;
    }

    this.#args = args;
    return super.run();
  }

  getCtx(): TestContext {
    return this.parentTest.getCtx();
  }

  getRunArgs(): RunArgs {
    return this.#args ?? this.parentTest.getRunArgs();
  }

  willBeFilteredByName(): boolean {
    return false;
  }

  postRun(): void {
    const { error, loc, parentTest: parent } = this;

    if (error && parent === parent.root && this.hookType === 'after') {
      if (isTestFailureError(error)) {
        (error as { failureType?: string }).failureType = kHookFailure;
      }

      this.endTime ??= hrtime();
      parent.reporter.fail(0, loc, parent.subtests.length + 1, loc?.file ?? '', {
        duration_ms: this.duration(),
        error,
      }, undefined, undefined, undefined, parent.tags);
    }
  }
}

class Suite extends Test {
  reportedType = 'suite';
  #publishEnd: (() => void) | null = null;
  #suiteCtx: TestContext | undefined;

  constructor(options: TestOptions) {
    super(options);
    if (options.timeout == null) {
      this.timeout = null;
    }

    if (this.config.testNamePatterns !== null &&
        this.config.testSkipPatterns !== null &&
        !options.skip) {
      this.fn = options.fn || this.fn;
      this.skipped = false;
    }

    this.buildSuite = this.createBuild();
    this.fn = noop;
  }

  async createBuild(): Promise<void> {
    const channelContext = {
      __proto__: null,
      name: this.name,
      nesting: this.nesting,
      file: this.entryFile,
      type: this.reportedType,
    };
    let publishEnd = (): void => { testChannel.end.publish(channelContext); };
    let publishError = (err: unknown): void => {
      testChannel.error.publish({ ...channelContext, error: err });
    };

    try {
      const { ctx, args } = this.getRunArgs();

      let suiteFn = this.fn;
      if (testChannel.start.hasSubscribers) {
        const baseFn = this.fn;
        suiteFn = (...fnArgs: unknown[]) => testChannel.start.runStores(channelContext, () => {
          publishEnd = AsyncResource.bind(publishEnd);
          publishError = AsyncResource.bind(publishError);
          return ReflectApply(baseFn, this, fnArgs);
        }, undefined);
      }

      await this.runInAsyncScope(suiteFn, ctx, ...args);
    } catch (err) {
      if (testChannel.error.hasSubscribers) {
        publishError(err);
      }
      this.fail(new ERR_TEST_FAILURE(err, kTestCodeFailure));
    }

    this.#publishEnd = publishEnd;
    this.buildPhaseFinished = true;
  }

  #publishSuiteEnd(): void {
    const publishEnd = this.#publishEnd;
    this.#publishEnd = null;
    if (publishEnd !== null && testChannel.end.hasSubscribers) {
      publishEnd();
    }
  }

  getCtx(): TestContext {
    this.#suiteCtx ??= new TestContext(this);
    return this.#suiteCtx;
  }

  getRunArgs(): RunArgs {
    const ctx = new SuiteContext(this);
    return { ctx, args: [ctx] };
  }

  async filteredRun(): Promise<void> {
    await this.buildSuite;
    return super.filteredRun();
  }

  async run(): Promise<void> {
    this.computeInheritedHooks();
    const hookArgs = this.getRunArgs();

    let stopPromise: DisposablePromise | undefined;
    const after = runOnce(() => this.runHook('after', hookArgs), kRunOnceOptions) as () => Promise<void>;
    try {
      this.parent!.activeSubtests++;
      await this.buildSuite;
      this.startTime = hrtime();

      if (this[kShouldAbort]()) {
        this.subtests = [];
        this.postRun();
        return;
      }

      if (this.parent!.hooks.before.length > 0) {
        await this.parent!.runHook('before', this.parent!.getRunArgs());
      }

      await this.runHook('before', hookArgs);

      stopPromise = stopTest(this.timeout, this.signal);
      const subtests = this.skipped || this.error ? [] : this.subtests;
      const promise = SafePromiseAll(subtests, (sub: Test) => sub.start());

      await SafePromiseRace<unknown>([promise, stopPromise]);
      await after();

      this.pass();
    } catch (err) {
      try { await after(); } catch { /* suite is already failing */ }
      if (isTestFailureError(err)) {
        this.fail(err);
      } else {
        this.fail(new ERR_TEST_FAILURE(err, kTestCodeFailure));
      }
    } finally {
      stopPromise?.[Symbol.dispose]?.();
      this.#publishSuiteEnd();
    }

    this.postRun();
  }
}

function getFullName(test: Test): string {
  if (test === test.root) return test.name;

  let fullName = test.name;

  for (let t: Test | null = test.parent; t !== null && t !== t.root; t = t.parent) {
    fullName = `${t.name} > ${fullName}`;
  }

  return fullName;
}

export {
  kCancelledByParent,
  kSubtestsFailed,
  kTestCodeFailure,
  kTestTimeoutFailure,
  kAborted,
  kUnwrapErrors,
  Suite,
  Test,
  TestContext,
  SuiteContext,
};
