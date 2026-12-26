// Ported from Node.js v26.12.1, lib/internal/test_runner/harness.js
// (MIT: see crates/vela-node/LICENSE).

import { createHook, executionAsyncId } from 'node:async_hooks';
import { relative } from 'node:path';
import { PassThrough, compose } from 'node:stream';
import { clearInterval, setImmediate, setInterval } from 'node:timers';
import { codes, exitCodes } from 'node:internal/errors';
import { getOptionValue } from 'node:internal/options';
import { TIMEOUT_MAX } from 'node:internal/timers';
import { reportReruns } from 'node:internal/test_runner/reporter/rerun';
import {
  kCancelledByParent,
  Test,
  Suite,
  type HookOptions,
  type TestContext,
  type TestHarness,
  type TestOptions,
} from 'node:internal/test_runner/test';
import {
  getCallerLocation,
  parseCommandLine,
  reporterScope,
  shouldColorizeTestFiles,
  setupGlobalSetupTeardownFunctions,
  parsePreviousRuns,
  type GlobalTestOptions,
} from 'node:internal/test_runner/utils';

const {
  ArrayPrototypeForEach,
  ArrayPrototypePush,
  Promise,
  PromiseResolve,
  PromiseWithResolvers,
  SafeMap,
  SafePromiseAllReturnVoid,
  Boolean,
} = primordials;

const { ERR_TEST_FAILURE } = codes;
const { kGenericUserError } = exitCodes;
const { bigint: hrtime } = process.hrtime;

const testResources: Map<number, Test | typeof reporterScope> = new SafeMap();
let globalRoot: Test | undefined;
let globalSetupExecuted = false;

testResources.set(reporterScope.asyncId(), reporterScope);

export interface GlobalRunOptions extends GlobalTestOptions {
  cwd: string;
}

function createTestTree(
  rootTestOptions: Partial<TestOptions>,
  globalOptions: GlobalRunOptions,
): Test {
  const buildPhaseDeferred = PromiseWithResolvers<void>();
  const isFilteringByName = Boolean(
    globalOptions.testNamePatterns || globalOptions.testSkipPatterns,
  );
  const isFilteringByOnly = (globalOptions.isolation === 'process' || Boolean(process.env.NODE_TEST_CONTEXT))
    ? globalOptions.only
    : true;
  const isFilteringByTags = globalOptions.testTagFilters != null;

  const harness: TestHarness = {
    buildPromise: buildPhaseDeferred.promise,
    buildSuites: [],
    isWaitingForBuildPhase: false,
    watching: false,
    config: globalOptions,
    coverage: () => null,
    resetCounters() {
      harness.counters = {
        all: 0,
        tests: 0,
        failed: 0,
        passed: 0,
        cancelled: 0,
        skipped: 0,
        todo: 0,
        topLevel: 0,
        suites: 0,
      };
    },
    success: true,
    counters: {
      all: 0,
      tests: 0,
      failed: 0,
      passed: 0,
      cancelled: 0,
      skipped: 0,
      todo: 0,
      topLevel: 0,
      suites: 0,
    },
    shouldColorizeTestFiles: shouldColorizeTestFiles(globalOptions.destinations),
    teardown: async () => {},
    snapshotManager: null,
    previousRuns: null,
    isFilteringByName,
    isFilteringByOnly,
    isFilteringByTags,
    bootstrapPromise: null,
    async runBootstrap() {
      if (globalSetupExecuted) {
        return PromiseResolve();
      }
      globalSetupExecuted = true;
      const globalSetupFunctions = await setupGlobalSetupTeardownFunctions(
        globalOptions.globalSetupPath,
        globalOptions.cwd,
      );
      harness.globalTeardownFunction = globalSetupFunctions.globalTeardownFunction;
      if (typeof globalSetupFunctions.globalSetupFunction === 'function') {
        return globalSetupFunctions.globalSetupFunction();
      }
      return PromiseResolve();
    },
    async waitForBuildPhase() {
      if (harness.buildSuites.length > 0) {
        await SafePromiseAllReturnVoid(harness.buildSuites);
      }

      buildPhaseDeferred.resolve();
    },
  };

  harness.resetCounters();
  harness.bootstrapPromise = harness.runBootstrap() as Promise<void>;
  globalRoot = new Test({
    ...rootTestOptions,
    harness,
    name: '<root>',
  });
  setupProcessState(globalRoot, globalOptions);
  globalRoot.startTime = hrtime();
  return globalRoot;
}

function createProcessEventHandler(eventName: string, rootTest: Test): (err: unknown) => void {
  return (err: unknown) => {
    if (rootTest.harness!.bootstrapPromise) {
      throw err;
    }

    const test = testResources.get(executionAsyncId());

    if (test === reporterScope) {
      throw err;
    }

    if (!test || !(test instanceof Test) || test.finished || test.hookType) {
      let msg: string;

      if (test instanceof Test) {
        const name = test.hookType ? `Test hook "${test.hookType}"` : `Test "${test.name}"`;
        let locInfo = '';
        if (test.loc && test.loc.file) {
          const relPath = relative(rootTest.config.cwd, test.loc.file);
          locInfo = ` at ${relPath}:${test.loc.line}:${test.loc.column}`;
        }

        msg = `Error: ${name}${locInfo} generated asynchronous ` +
          'activity after the test ended. This activity created the error ' +
          `"${err}" and would have caused the test to fail, but instead ` +
          `triggered an ${eventName} event.`;
      } else {
        msg = 'Error: A resource generated asynchronous activity after ' +
          `the test ended. This activity created the error "${err}" which ` +
          `triggered an ${eventName} event, caught by the test runner.`;
      }

      rootTest.diagnostic(msg);
      rootTest.harness!.success = false;
      process.exitCode = kGenericUserError;
      return;
    }

    test.fail(new ERR_TEST_FAILURE(err, eventName));
    test.abortController.abort();
  };
}

function setupFailureStateFile(rootTest: Test, globalOptions: GlobalRunOptions): void {
  if (!globalOptions.rerunFailuresFilePath) {
    return;
  }
  const previousRuns = parsePreviousRuns(globalOptions.rerunFailuresFilePath);
  rootTest.harness!.previousRuns = previousRuns as TestHarness['previousRuns'];
  if (rootTest.harness!.previousRuns === null) {
    rootTest.diagnostic('Warning: The rerun failures file at ' +
      `${globalOptions.rerunFailuresFilePath} is not a valid rerun file. ` +
      'The test runner will not be able to rerun failed tests.');
    rootTest.harness!.success = false;
    process.exitCode = kGenericUserError;
    return;
  }
  if (!process.env.NODE_TEST_CONTEXT) {
    const reporter = reportReruns(rootTest.harness!.previousRuns, globalOptions);
    compose(rootTest.reporter, reporter).pipe(new PassThrough());
  }
}

function setupProcessState(root: Test, globalOptions: GlobalRunOptions): void {
  const hook = createHook({
    init(asyncId, _type, triggerAsyncId, resource) {
      if (resource instanceof Test) {
        testResources.set(asyncId, resource);
        return;
      }

      const parent = testResources.get(triggerAsyncId);

      if (parent !== undefined) {
        testResources.set(asyncId, parent);
      }
    },
    destroy(asyncId) {
      testResources.delete(asyncId);
    },
  });

  hook.enable();

  const exceptionHandler = createProcessEventHandler('uncaughtException', root);
  const rejectionHandler = createProcessEventHandler('unhandledRejection', root);

  if (globalOptions.coverage) {
    root.diagnostic('Warning: Code coverage could not be enabled. Vela does not support it.');
    // As Node when coverage cannot be set up, if the command line is what asked for it:
    // thresholds that nothing checked must not look met.
    if (getOptionValue('--experimental-test-coverage') === true) {
      root.harness!.success = false;
      process.exitCode = kGenericUserError;
    }
  }

  setupFailureStateFile(root, globalOptions);

  const exitHandler = async (kill?: boolean): Promise<void> => {
    if (root.subtests.length === 0 && (root.hooks.before.length > 0 || root.hooks.after.length > 0)) {
      await root.run();
    }

    if (kill !== true && root.subtestsPromise !== null) {
      const keepAlive = setInterval(() => {}, TIMEOUT_MAX);
      await root.subtestsPromise.promise;
      clearInterval(keepAlive);
    }

    root.postRun(new ERR_TEST_FAILURE(
      'Promise resolution is still pending but the event loop has already resolved',
      kCancelledByParent,
    ));

    if (root.harness!.globalTeardownFunction) {
      await root.harness!.globalTeardownFunction();
      root.harness!.globalTeardownFunction = null;
    }

    hook.disable();
    process.removeListener('uncaughtException', exceptionHandler);
    process.removeListener('unhandledRejection', rejectionHandler);
    process.removeListener('beforeExit', exitHandler);
    if (globalOptions.isTestRunner) {
      process.removeListener('SIGINT', terminationHandler);
      process.removeListener('SIGTERM', terminationHandler);
    }
  };

  interface RunningTestInfo {
    name: string;
    nesting: number;
    file: string | undefined;
    line: number | undefined;
    column: number | undefined;
  }

  const findRunningTests = (test: Test, running: RunningTestInfo[] = []): RunningTestInfo[] => {
    if (test.startTime !== null && !test.finished) {
      for (let i = 0; i < test.subtests.length; i++) {
        findRunningTests(test.subtests[i], running);
      }
      if (test.activeSubtests === 0 && test.name !== '<root>') {
        ArrayPrototypePush(running, {
          __proto__: null,
          name: test.name,
          nesting: test.nesting,
          file: test.loc?.file,
          line: test.loc?.line,
          column: test.loc?.column,
        });
      }
    }
    return running;
  };

  const terminationHandler = async (): Promise<void> => {
    const runningTests = findRunningTests(root);
    if (runningTests.length > 0) {
      root.reporter.interrupted(runningTests);
      await new Promise<void>((resolve) => setImmediate(resolve));
    }
    await exitHandler(true);
    process.exit();
  };

  process.on('uncaughtException', exceptionHandler);
  process.on('unhandledRejection', rejectionHandler);
  process.on('beforeExit', exitHandler);
  if (globalOptions.isTestRunner) {
    process.on('SIGINT', terminationHandler);
    process.on('SIGTERM', terminationHandler);
  }

  root.harness!.coverage = () => null;
  root.harness!.teardown = exitHandler;
}

function lazyBootstrapRoot(): Test {
  if (!globalRoot) {
    const entryFile = process.argv?.[1];
    const rootTestOptions: Partial<TestOptions> = {
      entryFile,
      loc: entryFile ? [1, 1, entryFile] : undefined,
    };
    const globalOptions: GlobalRunOptions = {
      ...parseCommandLine(),
      cwd: process.cwd(),
    };
    createTestTree(rootTestOptions, globalOptions);
    globalRoot!.reporter.on('test:summary', (data: { success?: boolean }) => {
      if (!data.success) {
        process.exitCode = kGenericUserError;
      }
    });
    globalRoot!.harness!.bootstrapPromise = SafePromiseAllReturnVoid([
      globalRoot!.harness!.bootstrapPromise,
      globalOptions.setup(globalRoot!.reporter),
    ]);
  }
  return globalRoot!;
}

async function startSubtestAfterBootstrap(subtest: Test): Promise<void> {
  if (subtest.root.harness!.buildPromise) {
    if (subtest.root.harness!.bootstrapPromise) {
      await subtest.root.harness!.bootstrapPromise;
      subtest.root.harness!.bootstrapPromise = null;
    }

    if (subtest.buildSuite) {
      ArrayPrototypePush(subtest.root.harness!.buildSuites, subtest.buildSuite);
    }

    if (!subtest.root.harness!.isWaitingForBuildPhase) {
      subtest.root.harness!.isWaitingForBuildPhase = true;
      queueMicrotask(() => {
        subtest.root.harness!.waitForBuildPhase();
      });
    }

    await subtest.root.harness!.buildPromise;
    subtest.root.harness!.buildPromise = null;
  }

  await subtest.start();
}

export interface TestFn {
  (name?: unknown, options?: unknown, fn?: unknown): Promise<void>;
  expectFailure: (name?: unknown, options?: unknown, fn?: unknown) => Promise<void>;
  skip: (name?: unknown, options?: unknown, fn?: unknown) => Promise<void>;
  todo: (name?: unknown, options?: unknown, fn?: unknown) => Promise<void>;
  only: (name?: unknown, options?: unknown, fn?: unknown) => Promise<void>;
}

function runInParentContext(Factory: new (options: TestOptions) => Test): TestFn {
  function run(
    name: unknown,
    options: unknown,
    fn: unknown,
    overrides: Partial<TestOptions>,
  ): Promise<void> {
    const resource = testResources.get(executionAsyncId());
    const parent = (resource instanceof Test ? resource : undefined) ?? lazyBootstrapRoot();
    const subtest = parent.createSubtest(Factory, name, options, fn, overrides);
    if (parent instanceof Suite) {
      return PromiseResolve();
    }

    return startSubtestAfterBootstrap(subtest);
  }

  const testFn = ((name?: unknown, options?: unknown, fn?: unknown): Promise<void> => {
    const overrides: Partial<TestOptions> = {
      loc: getCallerLocation(),
    };

    return run(name, options, fn, overrides);
  }) as TestFn;

  const keywords: readonly ('expectFailure' | 'skip' | 'todo' | 'only')[] = ['expectFailure', 'skip', 'todo', 'only'];
  ArrayPrototypeForEach(keywords, (keyword: 'expectFailure' | 'skip' | 'todo' | 'only') => {
    testFn[keyword] = (name?: unknown, options?: unknown, fn?: unknown): Promise<void> => {
      const overrides: Partial<TestOptions> = {
        [keyword]: true,
        loc: getCallerLocation(),
      };

      return run(name, options, fn, overrides);
    };
  });
  return testFn;
}

function makeHook(hookName: 'before' | 'after' | 'beforeEach' | 'afterEach') {
  return (fn: (...args: unknown[]) => unknown, options?: HookOptions): void => {
    const resource = testResources.get(executionAsyncId());
    const parent = (resource instanceof Test ? resource : undefined) ?? lazyBootstrapRoot();
    parent.createHook(hookName, fn, {
      ...options,
      parent,
      hookType: hookName,
      loc: getCallerLocation(),
    });
  };
}

function getTestContext(): TestContext | undefined {
  const test = testResources.get(executionAsyncId());
  if (test === undefined || test === reporterScope || !(test instanceof Test)) {
    return undefined;
  }
  return test.getCtx();
}

const test = runInParentContext(Test);
const suite = runInParentContext(Suite);
const before = makeHook('before');
const after = makeHook('after');
const beforeEach = makeHook('beforeEach');
const afterEach = makeHook('afterEach');

export {
  createTestTree,
  getTestContext,
  test,
  suite,
  before,
  after,
  beforeEach,
  afterEach,
  startSubtestAfterBootstrap,
};
