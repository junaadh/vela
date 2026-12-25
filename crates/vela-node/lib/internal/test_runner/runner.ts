// Ported from Node.js v26.12.1, lib/internal/test_runner/runner.js
// (MIT: see crates/vela-node/LICENSE).
// Not here: coverage.

import { Buffer } from 'node:buffer';
import { spawn, type ChildProcess } from 'node:child_process';
import { once } from 'node:events';
import { statSync } from 'node:fs';
import { createRequire } from 'node:module';
import { isAbsolute, resolve, sep } from 'node:path';
import { DefaultDeserializer, DefaultSerializer } from 'node:v8';
import console from 'node:internal/console/global';
import { deserializeError } from 'node:internal/error_serdes';
import { codes, exitCodes } from 'node:internal/errors';
import { kResistStopPropagation } from 'node:internal/event_target';
import { Glob } from 'node:internal/fs/glob';
import { validatePath } from 'node:internal/fs/utils';
import { getOrInitializeCascadedLoader } from 'node:internal/modules/esm/loader';
import { getOptionsAsFlagsFromBinding, getOptionValue } from 'node:internal/options';
import { Interface } from 'node:internal/readline/interface';
import { finished } from 'node:internal/streams/end-of-stream';
import { pathToFileURL } from 'node:internal/url';
import { emitExperimentalWarning, kEmptyObject } from 'node:internal/util';
import { debuglog, type DebugImpl } from 'node:internal/util/debuglog';
import { getInspectPort, isUsingInspector } from 'node:internal/util/inspector';
import { isRegExp } from 'node:internal/util/types';
import {
  validateArray,
  validateBoolean,
  validateFunction,
  validateInteger,
  validateObject,
  validateOneOf,
  validateString,
  validateStringArray,
  validateUint32,
} from 'node:internal/validators';
import { createTestTree, startSubtestAfterBootstrap, type GlobalRunOptions } from 'node:internal/test_runner/harness';
import { parseTagFilterExpression, type TagFilterAst } from 'node:internal/test_runner/tag_filter';
import {
  kAborted,
  kCancelledByParent,
  kSubtestsFailed,
  kTestCodeFailure,
  kTestTimeoutFailure,
  Test,
  type TestOptions,
} from 'node:internal/test_runner/test';
import { FilesWatcher, type FilesChange } from 'node:internal/watch_mode/files_watcher';
import { kEmitMessage, type TestDetails, type TestEvent, type TestsStream } from 'node:internal/test_runner/tests_stream';
import {
  convertStringToRegExp,
  countCompletedTest,
  createRandomSeed,
  kDefaultPattern,
  parseCommandLine,
} from 'node:internal/test_runner/utils';

const {
  ArrayIsArray,
  ArrayPrototypeEvery,
  ArrayPrototypeFilter,
  ArrayPrototypeFind,
  ArrayPrototypeForEach,
  ArrayPrototypeIncludes,
  ArrayPrototypeJoin,
  ArrayPrototypeMap,
  ArrayPrototypePush,
  ArrayPrototypePushApply,
  ArrayPrototypeShift,
  ArrayPrototypeSlice,
  ArrayPrototypeSome,
  ArrayPrototypeSort,
  ObjectAssign,
  PromisePrototypeThen,
  PromiseWithResolvers,
  RegExpPrototypeSymbolReplace,
  SafePromiseAll,
  SafePromiseAllReturnVoid,
  SafePromiseAllSettledReturnVoid,
  SafeMap,
  SafeSet,
  String,
  StringFromCharCode,
  StringPrototypeIndexOf,
  StringPrototypeSlice,
  StringPrototypeStartsWith,
  Symbol,
} = primordials;

const { triggerUncaughtException } = internalBinding('errors');

const kIsolatedProcessName: unique symbol = Symbol('kIsolatedProcessName') as typeof kIsolatedProcessName;
/** A test file, or all of them in one process: watching with `isolation: 'none'`. */
type TestPath = string | typeof kIsolatedProcessName;

const { ERR_INVALID_ARG_TYPE, ERR_INVALID_ARG_VALUE, ERR_TEST_FAILURE } = codes;
const { kGenericUserError } = exitCodes;
let debug: DebugImpl = debuglog('test_runner', (fn) => {
  debug = fn;
});

const kFilterArgs = [
  '--test',
  '--experimental-test-coverage',
  '--test-randomize',
  '--watch',
  '--experimental-default-config-file',
];
const kFilterArgValues = [
  '--experimental-test-tag-filter',
  '--test-reporter',
  '--test-reporter-destination',
  '--test-random-seed',
  '--config-file',
  '--experimental-config-file',
];
const kDiagnosticsFilterArgs = ['tests', 'suites', 'pass', 'fail', 'cancelled', 'skipped', 'todo', 'duration_ms'];

const kCanceledTests: Set<unknown> = new SafeSet<unknown>()
  .add(kCancelledByParent).add(kAborted).add(kTestTimeoutFailure);

// Execution-ordered events are forwarded immediately, bypassing the
// per-file declaration-order buffer.
const kExecutionOrderedEvents: Set<string> = new SafeSet<string>()
  .add('test:enqueue').add('test:dequeue').add('test:complete').add('test:log');

// Worker ID pool management for concurrent test execution
class WorkerIdPool {
  #acquiredIds: Set<number> = new SafeSet();

  acquire(): number {
    let id = 1;

    while (this.#acquiredIds.has(id)) {
      id++;
    }

    this.#acquiredIds.add(id);
    return id;
  }

  release(id: number): void {
    this.#acquiredIds.delete(id);
  }
}

function createTestFileList(patterns: string[] | undefined, cwd: string): string[] {
  const hasUserSuppliedPattern = patterns != null;
  if (!patterns || patterns.length === 0) {
    patterns = [kDefaultPattern];
  } else {
    patterns = ArrayPrototypeMap(patterns, (pattern: string) => {
      // A directory argument is expanded to search for the default test files
      // within it, matching the behavior from before glob patterns were
      // supported. Glob patterns always use forward slashes, so a trailing
      // path separator (of either kind) is stripped before appending.
      const resolved = isAbsolute(pattern) ? pattern : resolve(cwd, pattern);
      try {
        if (statSync(resolved).isDirectory()) {
          return `${RegExpPrototypeSymbolReplace(/[\\/]+$/, pattern, '')}/${kDefaultPattern}`;
        }
      } catch {
        // Not a directory or not accessible; leave the pattern as-is so the
        // existing "Could not find" handling still applies.
      }
      return pattern;
    });
  }
  const glob = new Glob(patterns, {
    cwd,
    exclude: (name: string) => name === 'node_modules',
  });
  const results = glob.globSync() as string[];

  if (hasUserSuppliedPattern && results.length === 0 &&
      ArrayPrototypeEvery(glob.matchers, (matcher) => !matcher.hasMagic())) {
    console.error(`Could not find '${ArrayPrototypeJoin(patterns, ', ')}'`);
    process.exit(kGenericUserError);
  }

  return ArrayPrototypeSort(results);
}

function filterExecArgv(arg: string, i: number, arr: string[]): boolean {
  return !ArrayPrototypeIncludes(kFilterArgs, arg) &&
  !ArrayPrototypeSome(kFilterArgValues, (p: string) => {
    return arg === p ||
      StringPrototypeStartsWith(arg, `${p}=`) ||
      (p !== '--config-file' && p !== '--experimental-config-file' &&
       i > 0 && arr[i - 1] === p);
  });
}

/** What a run tells each of its files. */
interface FileRunOptions {
  root: Test;
  signal: TestOptions['signal'];
  inspectPort: RunOptions['inspectPort'];
  testNamePatterns: RegExp[] | null;
  testSkipPatterns: RegExp[] | null;
  testTagFilterExpressions: string[] | null;
  only: boolean | undefined;
  forceExit: boolean | undefined;
  cwd: string;
  argv: string[];
  execArgv: string[];
  rerunFailuresFilePath: string | undefined;
  env: Record<string, string | undefined> | undefined;
  workerIdPool: WorkerIdPool | null;
  randomize: boolean;
  randomSeed: number | undefined;
  hasFiles: boolean;
  globPatterns: string[] | undefined;
  testFiles: string[];
  isolation: 'process' | 'none';
}

function getRunArgs(path: TestPath, {
  forceExit,
  inspectPort,
  testNamePatterns,
  testSkipPatterns,
  testTagFilterExpressions,
  only,
  argv: suppliedArgs,
  execArgv,
  rerunFailuresFilePath,
  randomize,
  randomSeed,
  hasFiles,
  testFiles,
  globPatterns,
  root: { timeout },
}: FileRunOptions): string[] {
  const processNodeOptions = getOptionsAsFlagsFromBinding();
  const runArgs = ArrayPrototypeFilter(processNodeOptions, filterExecArgv);

  /**
   * Node supports V8 options passed via cli.
   * These options are being consumed by V8 and are not stored in nodeOptions.
   *
   * We need to propagate these options to the child processes manually.
   *
   * An example of such option are --allow-natives-syntax and --expose-gc
   */
  const nodeOptionsSet: Set<string> = new SafeSet(processNodeOptions);
  const unknownProcessExecArgv = ArrayPrototypeFilter(
    process.execArgv,
    (arg: string, i: number, arr: string[]) => !nodeOptionsSet.has(arg) && filterExecArgv(arg, i, arr),
  );
  ArrayPrototypePushApply(runArgs, unknownProcessExecArgv);

  if (forceExit === true) {
    ArrayPrototypePush(runArgs, '--test-force-exit');
  }
  if (isUsingInspector()) {
    ArrayPrototypePush(runArgs, `--inspect-port=${getInspectPort(inspectPort)}`);
  }
  if (testNamePatterns != null) {
    ArrayPrototypeForEach(testNamePatterns, (pattern: RegExp) => { ArrayPrototypePush(runArgs, `--test-name-pattern=${pattern}`); });
  }
  if (testSkipPatterns != null) {
    ArrayPrototypeForEach(testSkipPatterns, (pattern: RegExp) => { ArrayPrototypePush(runArgs, `--test-skip-pattern=${pattern}`); });
  }
  if (testTagFilterExpressions != null) {
    ArrayPrototypeForEach(testTagFilterExpressions, (expr: string) => { ArrayPrototypePush(runArgs, `--experimental-test-tag-filter=${expr}`); });
  }
  if (only === true) {
    ArrayPrototypePush(runArgs, '--test-only');
  }
  if (timeout != null) {
    ArrayPrototypePush(runArgs, `--test-timeout=${timeout}`);
  }
  if (rerunFailuresFilePath) {
    ArrayPrototypePush(runArgs, `--test-rerun-failures=${rerunFailuresFilePath}`);
  }
  if (randomize) {
    ArrayPrototypePush(runArgs, '--test-randomize');
  }
  if (randomSeed != null) {
    ArrayPrototypePush(runArgs, `--test-random-seed=${randomSeed}`);
  }

  ArrayPrototypePushApply(runArgs, execArgv);
  if (path === kIsolatedProcessName) {
    ArrayPrototypePush(runArgs, '--test');
    ArrayPrototypePush(runArgs, '--test-isolation=none');
    ArrayPrototypePushApply(runArgs, hasFiles ? testFiles : globPatterns ?? []);
  } else {
    ArrayPrototypePush(runArgs, path);
  }

  ArrayPrototypePushApply(runArgs, suppliedArgs);

  return runArgs;
}

const serializer = new DefaultSerializer();
serializer.writeHeader();
const v8Header = serializer.releaseBuffer();
const kV8HeaderLength = v8Header.length;
const kSerializedSizeHeader = 4 + kV8HeaderLength;

class FileTest extends Test {
  // This class maintains two buffers:
  #reportBuffer: TestEvent[] = []; // Parsed items waiting for this.isClearToSend()
  #rawBuffer: Buffer[] = []; // Raw data waiting to be parsed
  #rawBufferSize = 0;
  #reportedChildren = 0;
  #pendingPartialV8Header = false;
  failedSubtests = false;

  constructor(options: TestOptions) {
    super(options);
    this.loc ??= {
      line: 1,
      column: 1,
      file: resolve(this.name),
    };
    this.timeout = null;
  }

  override willBeFilteredByTags(): boolean {
    // File wrappers have no tags of their own. Tag filtering applies to the
    // tests inside the file, which run in a child process (or in-process
    // import); filtering the wrapper would prevent the file from running at
    // all.
    return false;
  }

  #skipReporting(): boolean {
    const error = this.error as { failureType?: unknown } | null | undefined;
    return this.#reportedChildren > 0 && (!error || error.failureType === kSubtestsFailed);
  }
  #checkNestedComment(comment: string): boolean {
    const firstSpaceIndex = StringPrototypeIndexOf(comment, ' ');
    if (firstSpaceIndex === -1) return false;
    const secondSpaceIndex = StringPrototypeIndexOf(comment, ' ', firstSpaceIndex + 1);
    return secondSpaceIndex === -1 &&
          ArrayPrototypeIncludes(kDiagnosticsFilterArgs, StringPrototypeSlice(comment, 0, firstSpaceIndex));
  }
  #handleReportItem(item: TestEvent): void {
    const { data } = item;
    // The name is empty when a single child process runs all test files.
    if (this.name !== '') {
      data.entryFile = this.loc?.file;
    }
    const isTopLevel = data.nesting === 0;
    if (isTopLevel) {
      if (item.type === 'test:plan' && this.#skipReporting()) {
        return;
      }
      if (item.type === 'test:diagnostic' && this.#checkNestedComment(data.message as string)) {
        return;
      }
    }
    const details = data.details as TestDetails | undefined;
    if (details?.error) {
      details.error = deserializeError(details.error as Uint8Array);
    }
    if (item.type === 'test:pass' || item.type === 'test:fail') {
      const harness = this.root.harness!;
      data.testNumber = isTopLevel ? (harness.counters.topLevel + 1) : data.testNumber;
      const error = details?.error as { failureType?: unknown } | null | undefined;
      countCompletedTest({
        skipped: data.skip !== undefined,
        isTodo: data.todo !== undefined,
        passed: item.type === 'test:pass',
        cancelled: kCanceledTests.has(error?.failureType),
        nesting: data.nesting as number,
        reportedType: details?.type as string,
      }, harness);
    }
    this.reporter[kEmitMessage](item.type, data);
  }
  #accumulateReportItem(item: TestEvent): void {
    if (item.type !== 'test:pass' && item.type !== 'test:fail') {
      return;
    }
    this.#reportedChildren++;
    if (item.data.nesting === 0 && item.type === 'test:fail') {
      this.failedSubtests = true;
    }
  }
  #drainReportBuffer(): void {
    if (this.#reportBuffer.length > 0) {
      ArrayPrototypeForEach(this.#reportBuffer, (ast: TestEvent) => this.#handleReportItem(ast));
      this.#reportBuffer = [];
    }
  }
  addToReport(item: TestEvent): void {
    if (kExecutionOrderedEvents.has(item.type)) {
      this.#handleReportItem(item);
      return;
    }
    this.#accumulateReportItem(item);
    if (!this.isClearToSend()) {
      ArrayPrototypePush(this.#reportBuffer, item);
      return;
    }
    this.#drainReportBuffer();
    this.#handleReportItem(item);
  }
  #addStdout(message: string): void {
    this.addToReport({
      type: 'test:stdout',
      data: { __proto__: null, file: this.name, message },
    });
  }
  override reportStarted(): void {}
  drain(): void {
    this.#drainRawBuffer();
    this.#drainReportBuffer();
  }
  override report(): void {
    this.drain();
    const skipReporting = this.#skipReporting();
    if (!skipReporting) {
      super.reportStarted();
      super.report();
    }
  }
  parseMessage(readData: Buffer): void {
    let dataLength = readData.length;
    if (this.#pendingPartialV8Header) {
      readData = Buffer.concat([v8Header.subarray(0, 1), readData]);
      dataLength = readData.length;
      this.#pendingPartialV8Header = false;
    }

    if (dataLength === 0) return;
    const partialV8Header = readData[dataLength - 1] === v8Header[0];

    if (partialV8Header) {
      // This will break if v8Header length (2 bytes) is changed.
      // However it is covered by tests.
      readData = readData.subarray(0, dataLength - 1);
      dataLength--;
    }

    if (dataLength > 0) {
      if (this.#rawBuffer[0] && this.#rawBuffer[0].length < kSerializedSizeHeader) {
        this.#rawBuffer[0] = Buffer.concat([this.#rawBuffer[0], readData]);
      } else {
        ArrayPrototypePush(this.#rawBuffer, readData);
      }
      this.#rawBufferSize += dataLength;
      this.#processRawBuffer();
    }

    if (partialV8Header) {
      this.#pendingPartialV8Header = true;
    }
  }
  /** Reports the first byte of the raw buffer as output, and goes on after it. */
  #skipByte(bufferHead: Buffer): void {
    this.#addStdout(StringFromCharCode(bufferHead[0]));
    if (bufferHead.length === 1) {
      ArrayPrototypeShift(this.#rawBuffer);
    } else {
      this.#rawBuffer[0] = bufferHead.subarray(1);
    }
    this.#rawBufferSize--;
  }
  #drainRawBuffer(): void {
    if (this.#pendingPartialV8Header) {
      ArrayPrototypePush(this.#rawBuffer, v8Header.subarray(0, 1));
      this.#rawBufferSize++;
      this.#pendingPartialV8Header = false;
    }

    while (this.#rawBuffer.length > 0) {
      const prevBufferLength = this.#rawBuffer.length;
      const prevBufferSize = this.#rawBufferSize;
      this.#processRawBuffer();

      if (this.#rawBuffer.length === prevBufferLength &&
          this.#rawBufferSize === prevBufferSize) {
        this.#skipByte(this.#rawBuffer[0]);
      }
    }
  }
  #processRawBuffer(): void {
    // This method is called when it is known that there is at least one message.
    // Each pass looks at the head of the buffer and handles exactly one of four
    // cases, then re-checks the new head. Recovery from stray stdout that only
    // mimics a frame happens inline here, so no separate resync pass is needed.
    while (this.#rawBuffer.length > 0) {
      const bufferHead = this.#rawBuffer[0];
      const headerIndex = bufferHead.indexOf(v8Header);

      // 1. The head does not start with a frame header. Emit the bytes before
      //    the next header, or the whole head when there is none, as stdout and
      //    advance to the next header.
      if (headerIndex !== 0) {
        const nonSerialized = headerIndex === -1 ?
          bufferHead : bufferHead.subarray(0, headerIndex);
        this.#addStdout(nonSerialized.toString('utf-8'));
        this.#rawBufferSize -= nonSerialized.length;
        if (headerIndex === -1) {
          ArrayPrototypeShift(this.#rawBuffer);
        } else {
          this.#rawBuffer[0] = bufferHead.subarray(headerIndex);
        }
        continue;
      }

      // 2. The head starts with a header but the whole frame has not arrived
      //    yet. Stop and wait for more data.
      if (bufferHead.length < kSerializedSizeHeader) {
        break;
      }
      // We call `readUInt32BE` manually here, because this is faster than first
      // converting it to a buffer and using `readUInt32BE` on that.
      const fullMessageSize = ((
        bufferHead[kV8HeaderLength] << 24 |
        bufferHead[kV8HeaderLength + 1] << 16 |
        bufferHead[kV8HeaderLength + 2] << 8 |
        bufferHead[kV8HeaderLength + 3]
      ) >>> 0) + kSerializedSizeHeader;
      if (this.#rawBufferSize < fullMessageSize) {
        break;
      }

      const concatenatedBuffer = this.#rawBuffer.length === 1 ?
        bufferHead : Buffer.concat(this.#rawBuffer, this.#rawBufferSize);

      // 3. The head only mimics a frame. A real frame repeats the v8 header at
      //    the start of its payload, right before the serialized value, so a
      //    payload too short for that header, or one that does not start with
      //    it, is stray stdout. Emit one byte and let the next pass resync on
      //    the following header. A genuine frame that fails to deserialize is
      //    left to throw, so real report-protocol regressions are not hidden.
      if (fullMessageSize - kSerializedSizeHeader < kV8HeaderLength ||
          concatenatedBuffer.indexOf(v8Header, kSerializedSizeHeader) !== kSerializedSizeHeader) {
        this.#skipByte(bufferHead);
        continue;
      }

      // 4. A real frame. Deserialize it and continue from the remaining bytes.
      const deserializer = new DefaultDeserializer(
        concatenatedBuffer.subarray(kSerializedSizeHeader, fullMessageSize),
      );
      deserializer.readHeader();
      const item = deserializer.readValue() as TestEvent;

      const remaining = concatenatedBuffer.subarray(fullMessageSize);
      this.#rawBufferSize = remaining.length;
      this.#rawBuffer = this.#rawBufferSize !== 0 ? [remaining] : [];

      this.addToReport(item);
    }
  }
}

function runTestFile(path: TestPath, filesWatcher: RunWatcher | undefined, opts: FileRunOptions): Promise<void> {
  const testPath = path === kIsolatedProcessName ? '' : path;
  const testOpts = { __proto__: null, signal: opts.signal };
  const subtest = opts.root.createSubtest(FileTest, testPath, testOpts, async (t: { signal: TestOptions['signal'] }) => {
    const args = getRunArgs(path, opts);
    const env: Record<string, string | undefined> = { NODE_TEST_CONTEXT: 'child-v8', ...(opts.env || process.env) };

    // Acquire a worker ID from the pool for process isolation mode
    let workerId: number | undefined;
    if (opts.workerIdPool) {
      workerId = opts.workerIdPool.acquire();
      env.NODE_TEST_WORKER_ID = String(workerId);
      debug('Assigned worker ID %d to test file: %s', workerId, path);
    }
    const stdio = ['pipe', 'pipe', 'pipe'];

    try {
      if (filesWatcher) {
        ArrayPrototypePush(stdio, 'ipc');
        env.WATCH_REPORT_DEPENDENCIES = '1';
      }
      if (opts.root.harness!.shouldColorizeTestFiles) {
        env.FORCE_COLOR = '1';
      }

      const child = spawn(
        process.execPath, args,
        {
          signal: t.signal,
          env,
          stdio,
          cwd: opts.cwd,
        },
      );

      if (filesWatcher) {
        filesWatcher.runningProcesses.set(path, child);
        filesWatcher.watcher.watchChildProcessModules(child, path);
      }

      let err: unknown;

      child.on('error', (error: unknown) => {
        err = error;
      });

      child.stdout!.on('data', (data: Buffer) => {
        subtest.parseMessage(data);
      });

      const rl = new Interface({ input: child.stderr! });
      rl.on('line', (line: string) => {
        // stderr cannot be treated as TAP, per the spec. However, we want to
        // surface stderr lines to improve the DX. Inject each line into the
        // test output as an unknown token as if it came from the TAP parser.
        subtest.addToReport({
          type: 'test:stderr',
          data: { __proto__: null, file: testPath, message: line + '\n' },
        });
      });

      const { 0: exited } = await SafePromiseAll<Promise<unknown>, unknown>([
        once(child, 'exit', { signal: t.signal }),
        finished(child.stdout, { signal: t.signal }),
      ]);
      const { 0: code, 1: signal } = exited as [number | null, string | null];

      // Close readline interface to prevent memory leak
      rl.close();

      if (filesWatcher) {
        filesWatcher.runningProcesses.delete(path);
        filesWatcher.runningSubtests.delete(path);
        (async () => {
          try {
            await subTestEnded;
          } finally {
            if (filesWatcher.runningSubtests.size === 0) {
              opts.root.reporter[kEmitMessage]('test:watch:drained');
              opts.root.postRun();
            }
          }
        })();
      }

      if (code !== 0 || signal !== null) {
        if (!err) {
          const failureType = subtest.failedSubtests ? kSubtestsFailed : kTestCodeFailure;
          err = ObjectAssign(new ERR_TEST_FAILURE('test failed', failureType), {
            __proto__: null,
            exitCode: code,
            signal: signal,
            // The stack will not be useful since the failures came from tests
            // in a child process.
            stack: undefined,
          });
        }

        throw err;
      }
    } finally {
      // Every exit path must return the ID, including abort and spawn failure.
      if (opts.workerIdPool && workerId !== undefined) {
        opts.workerIdPool.release(workerId);
        debug('Released worker ID %d from test file: %s', workerId, path);
      }
    }
  });
  const subTestEnded = subtest.start();
  return subTestEnded;
}

/** The files of a watched run, and what of them is running. */
interface RunWatcher {
  watcher: FilesWatcher;
  runningProcesses: Map<TestPath, ChildProcess>;
  runningSubtests: Map<TestPath, Promise<void>>;
}

function watchFiles(testFiles: string[], opts: FileRunOptions): RunWatcher {
  const runningProcesses: Map<TestPath, ChildProcess> = new SafeMap();
  const runningSubtests: Map<TestPath, Promise<void>> = new SafeMap();
  const watcherMode = opts.hasFiles ? 'filter' : 'all';
  const watcher = new FilesWatcher({ debounce: 200, mode: watcherMode, signal: opts.signal });
  if (!opts.hasFiles) {
    watcher.watchPath(opts.cwd);
  }
  const filesWatcher: RunWatcher = { watcher, runningProcesses, runningSubtests };
  opts.root.harness!.watching = true;

  async function restartTestFile(file: TestPath): Promise<void> {
    const runningProcess = runningProcesses.get(file);
    if (runningProcess) {
      runningProcess.kill();
      await once(runningProcess, 'exit');
    }
    if (!runningSubtests.size) {
      // Reset the topLevel counter
      opts.root.harness!.counters.topLevel = 0;
    }

    await runningSubtests.get(file);
    runningSubtests.set(file, runTestFile(file, filesWatcher, opts));
  }

  // Watch for changes in current filtered files
  const onChanged = ({ owners, eventType }: FilesChange): void => {
    if (!opts.hasFiles && (eventType === 'rename' || eventType === 'change')) {
      const updatedTestFiles = createTestFileList(opts.globPatterns, opts.cwd);
      const newFileName = ArrayPrototypeFind(updatedTestFiles, (x: string) => !ArrayPrototypeIncludes(testFiles, x));
      const previousFileName = ArrayPrototypeFind(testFiles, (x: string) => !ArrayPrototypeIncludes(updatedTestFiles, x));

      testFiles = updatedTestFiles;

      // When file renamed (created / deleted) we need to update the watcher
      if (newFileName) {
        owners = new SafeSet<PropertyKey>().add(newFileName);
        const resolveFileName = isAbsolute(newFileName) ? newFileName : resolve(opts.cwd, newFileName);
        // Node gives the set itself as the owner, which owns nothing: the file's child
        // process reports its path again, with the file's name.
        watcher.filterFile(resolveFileName, newFileName);
      }

      if (!newFileName && previousFileName) {
        return; // Avoid rerunning files when file deleted
      }
    }
    // Reset the root start time to recalculate the duration
    // of the run
    opts.root.clearExecutionTime();
    opts.root.reporter[kEmitMessage]('test:watch:restarted');

    // Restart test files
    if (opts.isolation === 'none') {
      PromisePrototypeThen(restartTestFile(kIsolatedProcessName), undefined, (error: unknown) => {
        triggerUncaughtException(error, true /* fromPromise */);
      });
    } else {
      watcher.unfilterFilesOwnedBy(owners);
      PromisePrototypeThen(SafePromiseAllReturnVoid(testFiles, async (file: string) => {
        if (!owners.has(file)) {
          return;
        }

        await restartTestFile(file);
      }), undefined, (error: unknown) => {
        triggerUncaughtException(error, true /* fromPromise */);
      });
    }
  };

  watcher.on('changed', onChanged);

  // Cleanup function to remove event listener and prevent memory leak
  const cleanup = (): void => {
    watcher.removeListener('changed', onChanged);
    opts.root.harness!.watching = false;
    opts.root.postRun();
  };

  if (opts.signal) {
    opts.signal.addEventListener(
      'abort',
      cleanup,
      { __proto__: null, once: true, [kResistStopPropagation]: true },
    );
  }

  return filesWatcher;
}

/** Node's `loadPreloadModules` (internal/process/pre_execution). */
function loadPreloadModules(): void {
  const requireFrom = createRequire(resolve(process.cwd(), '[preload].cjs'));
  const preloadModules = getOptionValue('--require') as string[];
  for (let i = 0; i < preloadModules.length; i++) {
    requireFrom(preloadModules[i]);
  }
}

/** Loads the files into this process, then runs what they declared: `isolation: 'none'`. */
async function runInProcess(root: Test, testFiles: string[], cwd: string, isTestRunner: boolean): Promise<void> {
  const harness = root.harness!;
  const { promise, resolve: finishBootstrap } = PromiseWithResolvers<void>();

  await root.runInAsyncScope(async () => {
    const parentURL = pathToFileURL(cwd + sep).href;
    const cascadedLoader = getOrInitializeCascadedLoader();
    let topLevelTestCount = 0;

    harness.bootstrapPromise = harness.bootstrapPromise ?
      SafePromiseAllReturnVoid([harness.bootstrapPromise, promise]) :
      promise;

    // We need to setup the user modules in the test runner if we are running with
    // --test-isolation=none and --test in order to avoid loading the user modules
    // BEFORE the creation of the root test (that would cause them to get lost).
    if (isTestRunner) {
      // If we are not coming from the test runner entry point, the user-required and imported
      // modules have already been loaded.
      // Since it's possible to delete modules from require.cache, a CommonJS module
      // could otherwise be executed twice.
      loadPreloadModules();
    }
    const userImports = getOptionValue('--import') as string[];
    for (let i = 0; i < userImports.length; i++) {
      await cascadedLoader.import(userImports[i], parentURL, {});
    }

    for (let i = 0; i < testFiles.length; ++i) {
      const testFile = testFiles[i];
      const fileURL = pathToFileURL(resolve(cwd, testFile));
      const parent = i === 0 ? undefined : parentURL;
      let threw = false;
      let importError: unknown;

      root.entryFile = resolve(testFile);
      debug('loading test file:', fileURL.href);
      try {
        await cascadedLoader.import(fileURL.href, parent, {});
      } catch (err) {
        threw = true;
        importError = err;
      }

      debug(
        'loaded "%s": top level test count before = %d and after = %d',
        testFile,
        topLevelTestCount,
        root.subtests.length,
      );
      if (threw || topLevelTestCount === root.subtests.length) {
        // This file failed to load or had no tests in it. Add the placeholder test.
        const subtest = root.createSubtest(Test, testFile, kEmptyObject, undefined, {
          loc: [1, 1, resolve(testFile)],
        });
        if (threw) {
          subtest.fail(importError);
        }
        startSubtestAfterBootstrap(subtest);
      }

      topLevelTestCount = root.subtests.length;
    }
  });

  debug('beginning test execution');
  root.entryFile = undefined;
  finishBootstrap();
  await root.processPendingSubtests();
}

export interface RunOptions {
  concurrency?: boolean | number;
  timeout?: number;
  signal?: TestOptions['signal'];
  files?: string[];
  forceExit?: boolean;
  inspectPort?: number | (() => number);
  isolation?: 'process' | 'none';
  watch?: boolean;
  setup?: (reporter: TestsStream) => Promise<void> | void;
  globalSetupPath?: string;
  only?: boolean;
  globPatterns?: string[];
  coverage?: boolean;
  coverageIncludeAll?: boolean;
  coverageExcludeGlobs?: string | string[];
  coverageIncludeGlobs?: string | string[];
  lineCoverage?: number;
  branchCoverage?: number;
  functionCoverage?: number;
  randomize?: boolean;
  randomSeed?: number;
  execArgv?: string[];
  argv?: string[];
  cwd?: string;
  rerunFailuresFilePath?: string;
  env?: Record<string, string | undefined>;
  shard?: { index: number; total: number };
  testNamePatterns?: string | RegExp | (string | RegExp)[] | null;
  testSkipPatterns?: string | RegExp | (string | RegExp)[] | null;
  testTagFilters?: string | string[] | TagFilterAst[] | null;
  testTagFilterExpressions?: string[] | null;
}

function run(options: RunOptions = kEmptyObject as RunOptions): TestsStream {
  validateObject(options, 'options');

  let {
    testNamePatterns,
    testSkipPatterns,
    testTagFilters,
    shard,
    coverageExcludeGlobs,
    coverageIncludeGlobs,
  } = options;
  const {
    concurrency,
    timeout,
    signal,
    files,
    forceExit,
    inspectPort,
    isolation = 'process',
    watch,
    setup,
    globalSetupPath,
    only,
    globPatterns,
    coverage = false,
    coverageIncludeAll = false,
    lineCoverage = 0,
    branchCoverage = 0,
    functionCoverage = 0,
    randomize: suppliedRandomize,
    randomSeed: suppliedRandomSeed,
    execArgv = [],
    argv = [],
    cwd = process.cwd(),
    rerunFailuresFilePath,
    env,
  } = options;

  if (files != null) {
    validateArray(files, 'options.files');
  }
  if (watch != null) {
    validateBoolean(watch, 'options.watch');
  }
  if (forceExit != null) {
    validateBoolean(forceExit, 'options.forceExit');

    if (forceExit && watch) {
      throw new ERR_INVALID_ARG_VALUE(
        'options.forceExit', watch, 'is not supported with watch mode',
      );
    }
  }
  if (only != null) {
    validateBoolean(only, 'options.only');
  }
  if (globPatterns != null) {
    validateArray(globPatterns, 'options.globPatterns');
  }
  if (suppliedRandomize != null) {
    validateBoolean(suppliedRandomize, 'options.randomize');
  }
  if (suppliedRandomSeed != null) {
    validateUint32(suppliedRandomSeed, 'options.randomSeed');
  }
  let randomize = suppliedRandomize ?? false;
  let randomSeed = suppliedRandomSeed;

  if (randomSeed != null) {
    randomize = true;
  }
  if (watch) {
    if (randomSeed != null) {
      throw new ERR_INVALID_ARG_VALUE(
        'options.randomSeed',
        randomSeed,
        'is not supported with watch mode',
      );
    }
    if (randomize) {
      throw new ERR_INVALID_ARG_VALUE(
        'options.randomize',
        randomize,
        'is not supported with watch mode',
      );
    }
  }
  if (rerunFailuresFilePath) {
    validatePath(rerunFailuresFilePath, 'options.rerunFailuresFilePath');
    if (randomSeed != null) {
      throw new ERR_INVALID_ARG_VALUE(
        'options.randomSeed',
        randomSeed,
        'is not supported with rerun failures mode',
      );
    }
    if (randomize) {
      throw new ERR_INVALID_ARG_VALUE(
        'options.randomize',
        randomize,
        'is not supported with rerun failures mode',
      );
    }
  }
  if (randomize) {
    randomSeed ??= createRandomSeed();
  }

  validateString(cwd, 'options.cwd');

  if (globPatterns && globPatterns.length > 0 && files && files.length > 0) {
    throw new ERR_INVALID_ARG_VALUE(
      'options.globPatterns', globPatterns, "is not supported when specifying 'options.files'",
    );
  }

  if (shard != null) {
    validateObject(shard, 'options.shard');
    const resolvedShard = { index: shard.index, total: shard.total };
    shard = resolvedShard;

    validateInteger(resolvedShard.total, 'options.shard.total', 1);
    validateInteger(resolvedShard.index, 'options.shard.index', 1, resolvedShard.total);

    if (watch) {
      throw new ERR_INVALID_ARG_VALUE('options.shard', watch, 'shards not supported with watch mode');
    }
  }
  if (setup != null) {
    validateFunction(setup, 'options.setup');
  }

  let parsedNamePatterns: RegExp[] | null = null;
  if (testNamePatterns != null) {
    const arr = ArrayIsArray(testNamePatterns) ? testNamePatterns : [testNamePatterns];
    parsedNamePatterns = ArrayPrototypeMap(arr, (value: unknown, i: number) => {
      if (isRegExp(value)) {
        return value;
      }
      const name = `options.testNamePatterns[${i}]`;
      if (typeof value === 'string') {
        return convertStringToRegExp(value, name);
      }
      throw new ERR_INVALID_ARG_TYPE(name, ['string', 'RegExp'], value);
    });
  }

  let parsedSkipPatterns: RegExp[] | null = null;
  if (testSkipPatterns != null) {
    const arr = ArrayIsArray(testSkipPatterns) ? testSkipPatterns : [testSkipPatterns];
    parsedSkipPatterns = ArrayPrototypeMap(arr, (value: unknown, i: number) => {
      if (isRegExp(value)) {
        return value;
      }
      const name = `options.testSkipPatterns[${i}]`;
      if (typeof value === 'string') {
        return convertStringToRegExp(value, name);
      }
      throw new ERR_INVALID_ARG_TYPE(name, ['string', 'RegExp'], value);
    });
  }

  let parsedTagFilters: TagFilterAst[] | null = null;
  let testTagFilterExpressions: string[] | null = null;
  if (testTagFilters != null) {
    const arr = ArrayIsArray(testTagFilters) ? testTagFilters : [testTagFilters];
    if (arr.length === 0) {
      parsedTagFilters = null;
    } else if (options.testTagFilterExpressions != null && typeof arr[0] !== 'string') {
      parsedTagFilters = arr as TagFilterAst[];
    } else {
      emitExperimentalWarning('Test tags');
      testTagFilterExpressions = ArrayPrototypeSlice(arr) as string[];
      parsedTagFilters = ArrayPrototypeMap(arr, (value: unknown, i: number) => {
        const name = `options.testTagFilters[${i}]`;
        if (typeof value !== 'string') {
          throw new ERR_INVALID_ARG_TYPE(name, 'string', value);
        }
        return parseTagFilterExpression(value, name);
      });
    }
  }
  testTagFilterExpressions ??= options.testTagFilterExpressions ?? null;

  validateOneOf(isolation, 'options.isolation', ['process', 'none']);
  validateBoolean(coverage, 'options.coverage');
  validateBoolean(coverageIncludeAll, 'options.coverageIncludeAll');

  let excludeGlobs: string[] | undefined;
  if (coverageExcludeGlobs != null) {
    excludeGlobs = ArrayIsArray(coverageExcludeGlobs) ? coverageExcludeGlobs : [coverageExcludeGlobs];
    validateStringArray(excludeGlobs, 'options.coverageExcludeGlobs');
  } else if (coverage) {
    excludeGlobs = [kDefaultPattern];
  }

  let includeGlobs: string[] | undefined;
  if (coverageIncludeGlobs != null) {
    includeGlobs = ArrayIsArray(coverageIncludeGlobs) ? coverageIncludeGlobs : [coverageIncludeGlobs];
    validateStringArray(includeGlobs, 'options.coverageIncludeGlobs');
  }

  validateInteger(lineCoverage, 'options.lineCoverage', 0, 100);
  validateInteger(branchCoverage, 'options.branchCoverage', 0, 100);
  validateInteger(functionCoverage, 'options.functionCoverage', 0, 100);

  validateStringArray(argv, 'options.argv');
  validateStringArray(execArgv, 'options.execArgv');

  if (globalSetupPath != null) {
    validatePath(globalSetupPath, 'options.globalSetupPath');
  }

  if (env != null) {
    validateObject(env, 'options.env');

    if (isolation === 'none') {
      throw new ERR_INVALID_ARG_VALUE('options.env', env, "is not supported with isolation='none'");
    }
  }

  const rootTestOptions: Partial<TestOptions> = { concurrency, timeout, signal };
  const globalOptions: GlobalRunOptions = {
    // parseCommandLine() should not be used here. However, The existing run()
    // behavior has relied on it, so removing it must be done in a semver major.
    ...parseCommandLine(),
    coverage,
    coverageIncludeAll,
    coverageExcludeGlobs: excludeGlobs,
    coverageIncludeGlobs: includeGlobs,
    rerunFailuresFilePath: rerunFailuresFilePath ?? '',
    lineCoverage,
    branchCoverage,
    functionCoverage,
    cwd,
    globalSetupPath,
    randomize,
    randomSeed,
    testTagFilters: parsedTagFilters,
  };

  if (isolation === 'none') {
    if (parsedNamePatterns != null) {
      globalOptions.testNamePatterns = parsedNamePatterns;
    }
    if (parsedSkipPatterns != null) {
      globalOptions.testSkipPatterns = parsedSkipPatterns;
    }
    if (only != null) {
      globalOptions.only = only;
    }
  }

  const root = createTestTree(rootTestOptions, globalOptions);
  let testFiles = files ?? createTestFileList(globPatterns, cwd);
  const { isTestRunner } = globalOptions;

  if (randomize) {
    root.diagnostic(`Randomized test order seed: ${randomSeed}`);
  }

  if (shard) {
    const { index: shardIndex, total } = shard;
    testFiles = ArrayPrototypeFilter(testFiles, (_: string, index: number) => index % total === shardIndex - 1);
  }

  let teardown: (() => void) | undefined;
  let postRun: (() => void) | undefined;
  let runFiles: () => Promise<void>;

  // The pool tracks the IDs actually in use, so they stay exclusive and never
  // exceed the number of files running concurrently.
  const workerIdPool = new WorkerIdPool();
  debug('Created worker ID pool, testFiles: %d', testFiles.length);

  const opts: FileRunOptions = {
    root,
    signal,
    inspectPort,
    testNamePatterns: parsedNamePatterns,
    testSkipPatterns: parsedSkipPatterns,
    testTagFilterExpressions,
    hasFiles: files != null,
    globPatterns,
    only,
    forceExit,
    cwd,
    isolation,
    argv,
    execArgv,
    rerunFailuresFilePath,
    env,
    workerIdPool: isolation === 'process' ? workerIdPool : null,
    randomize,
    randomSeed,
    testFiles,
  };
  let filesWatcher: RunWatcher | undefined;

  if (isolation === 'process') {
    if (process.env.NODE_TEST_CONTEXT !== undefined) {
      process.emitWarning('node:test run() is being called recursively within a test file. skipping running files.');
      root.postRun();
      return root.reporter;
    }

    if (watch) {
      filesWatcher = watchFiles(testFiles, opts);
    } else {
      postRun = () => root.postRun();
      teardown = () => { root.harness!.teardown(); };
    }

    runFiles = () => {
      root.harness!.bootstrapPromise = null;
      root.harness!.buildPromise = null;
      return SafePromiseAllSettledReturnVoid(testFiles, (path: string) => {
        const subtest = runTestFile(path, filesWatcher, opts);
        filesWatcher?.runningSubtests.set(path, subtest);
        return subtest;
      });
    };
  } else {
    // For isolation=none, set worker ID to 1 in the current process
    process.env.NODE_TEST_WORKER_ID = '1';
    debug('Set NODE_TEST_WORKER_ID=1 for isolation=none');

    if (watch) {
      const absoluteTestFiles = ArrayPrototypeMap(testFiles, (file: string) => (isAbsolute(file) ? file : resolve(cwd, file)));
      filesWatcher = watchFiles(absoluteTestFiles, opts);
      runFiles = async () => {
        root.harness!.bootstrapPromise = null;
        root.harness!.buildPromise = null;
        const subtest = runTestFile(kIsolatedProcessName, filesWatcher, opts);
        filesWatcher?.runningSubtests.set(kIsolatedProcessName, subtest);
        return subtest;
      };
    } else {
      runFiles = () => runInProcess(root, testFiles, cwd, isTestRunner);
    }
  }

  const runChain = async (): Promise<void> => {
    if (root.harness?.bootstrapPromise) {
      await root.harness.bootstrapPromise;
    }
    if (typeof setup === 'function') {
      await setup(root.reporter);
    }

    await runFiles();
    postRun?.();
    teardown?.();
  };

  runChain();
  return root.reporter;
}

export default { FileTest, run };
export {
  FileTest, // Exported for tests only
  run,
};
