// Ported from Node.js v26.12.1, lib/internal/test_runner/utils.js
// (MIT: see crates/vela-node/LICENSE).

import { AsyncResource } from 'node:async_hooks';
import { tracingChannel } from 'node:diagnostics_channel';
import { createWriteStream, readFileSync } from 'node:fs';
import { relative, resolve, sep } from 'node:path';
import { compose } from 'node:stream';
import { codes, kIsNodeError } from 'node:internal/errors';
import { validatePath } from 'node:internal/fs/utils';
import { getOrInitializeCascadedLoader } from 'node:internal/modules/esm/loader';
import { getOptionValue } from 'node:internal/options';
import { pathToFileURL } from 'node:internal/url';
import { emitExperimentalWarning } from 'node:internal/util';
import colors from 'node:internal/util/colors';
import {
  validateFunction,
  validateInteger,
  validateUint32,
} from 'node:internal/validators';
import {
  parseTagFilterExpression,
  type TagFilterAst,
} from 'node:internal/test_runner/tag_filter';
import dotReporter from 'node:internal/test_runner/reporter/dot';
import junitReporter from 'node:internal/test_runner/reporter/junit';
import lcovReporter from 'node:internal/test_runner/reporter/lcov';
import specReporter from 'node:internal/test_runner/reporter/spec';
import tapReporter from 'node:internal/test_runner/reporter/tap';
import v8Reporter from 'node:internal/test_runner/reporter/v8-serializer';
import type { TestsStream } from 'node:internal/test_runner/tests_stream';

const {
  ArrayPrototypeFlatMap,
  ArrayPrototypeForEach,
  ArrayPrototypeJoin,
  ArrayPrototypeMap,
  ArrayPrototypePop,
  ArrayPrototypePush,
  ArrayPrototypeReduce,
  ArrayPrototypeSome,
  Error,
  JSONParse,
  MathFloor,
  MathImul,
  MathMax,
  MathMin,
  MathRandom,
  NumberParseInt,
  NumberPrototypeToFixed,
  ObjectGetOwnPropertyDescriptor,
  PromiseWithResolvers,
  RegExp,
  RegExpPrototypeExec,
  SafeMap,
  SafePromiseAllReturnArrayLike,
  StringPrototypeEndsWith,
  StringPrototypeIncludes,
  StringPrototypeLastIndexOf,
  StringPrototypePadEnd,
  StringPrototypePadStart,
  StringPrototypeRepeat,
  StringPrototypeSlice,
  StringPrototypeSplit,
  StringPrototypeStartsWith,
  StringPrototypeTrim,
  ArrayIsArray,
  Boolean,
  ObjectCreate,
  String,
} = primordials;

const { ERR_INVALID_ARG_VALUE, ERR_TEST_FAILURE } = codes;

const coverageColors = {
  get high() { return colors.green; },
  get medium() { return colors.yellow ?? ''; },
  get low() { return colors.red; },
};

const kMultipleCallbackInvocations = 'multipleCallbackInvocations';
const kRegExpPattern = /^\/(.*)\/([a-z]*)$/;
const kMaxRandomSeed = 0xFFFF_FFFF;

const kPatterns = ['test', 'test/**/*', 'test-*', '*[._-]test'];
const kFileExtensions = ['js', 'mjs', 'cjs'];
if (getOptionValue('--strip-types')) {
  ArrayPrototypePush(kFileExtensions, 'ts', 'mts', 'cts');
}
const kDefaultPattern = `**/{${ArrayPrototypeJoin(kPatterns, ',')}}.{${ArrayPrototypeJoin(kFileExtensions, ',')}}`;

/**
 * Node's internalBinding('util').getCallerLocation() replacement:
 * returns `[line, column, file]` of the first stack frame outside the test runner's and the benchmark runner's modules.
 */
function getCallerLocation(): [number, number, string] {
  const stack = new Error().stack;
  if (typeof stack !== 'string') {
    return [1, 1, ''];
  }
  const lines = StringPrototypeSplit(stack, '\n');
  for (let i = 1; i < lines.length; i++) {
    const trimmed = StringPrototypeTrim(lines[i]);
    if (!StringPrototypeStartsWith(trimmed, 'at ')) {
      continue;
    }
    let rest = StringPrototypeSlice(trimmed, 3);
    const open = StringPrototypeLastIndexOf(rest, ' (');
    if (open >= 0 && StringPrototypeEndsWith(rest, ')')) {
      rest = StringPrototypeSlice(rest, open + 2, -1);
    }
    if (
      StringPrototypeStartsWith(rest, 'node:internal/test_runner/') ||
      StringPrototypeStartsWith(rest, 'node:test') ||
      StringPrototypeIncludes(rest, 'node:internal/test_runner/') ||
      StringPrototypeIncludes(rest, 'node:internal/bench_runner/')
    ) {
      continue;
    }
    const colIdx = StringPrototypeLastIndexOf(rest, ':');
    const rowIdx = colIdx > 0 ? StringPrototypeLastIndexOf(rest, ':', colIdx - 1) : -1;
    if (rowIdx > 0 && colIdx > rowIdx) {
      const file = StringPrototypeSlice(rest, 0, rowIdx);
      const line = NumberParseInt(StringPrototypeSlice(rest, rowIdx + 1, colIdx), 10) || 1;
      const column = NumberParseInt(StringPrototypeSlice(rest, colIdx + 1), 10) || 1;
      return [line, column, file];
    }
    return [1, 1, rest];
  }
  return [1, 1, ''];
}

function createDeferredCallback(): {
  promise: Promise<void>;
  cb: (err?: unknown) => void;
} {
  let calledCount = 0;
  const { promise, resolve, reject } = PromiseWithResolvers<void>();
  const cb = (err?: unknown): void => {
    calledCount++;

    if (calledCount > 1) {
      if (calledCount === 2) {
        throw new ERR_TEST_FAILURE(
          'callback invoked multiple times',
          kMultipleCallbackInvocations,
        );
      }
      return;
    }

    if (err) {
      reject(err);
      return;
    }

    resolve();
  };

  return { promise, cb };
}

function isTestFailureError(err: unknown): boolean {
  return (
    err !== null &&
    typeof err === 'object' &&
    (err as { code?: unknown }).code === 'ERR_TEST_FAILURE' &&
    kIsNodeError in err
  );
}

function convertStringToRegExp(str: string, name: string): RegExp {
  const match = RegExpPrototypeExec(kRegExpPattern, str);
  const pattern = match?.[1] ?? str;
  const flags = match?.[2] || '';

  try {
    return new RegExp(pattern, flags);
  } catch (err) {
    const msg = (err !== null && typeof err === 'object' && 'message' in err)
      ? String((err as { message?: unknown }).message)
      : '';

    throw new ERR_INVALID_ARG_VALUE(
      name,
      str,
      `is an invalid regular expression.${msg ? ` ${msg}` : ''}`,
    );
  }
}

const kBuiltinDestinations: Map<string, VelaWriteStream> = new SafeMap([
  ['stdout', process.stdout],
  ['stderr', process.stderr],
]);

type ReporterFactory = unknown;

const kBuiltinReporters: Map<string, () => ReporterFactory> = new SafeMap<string, () => ReporterFactory>([
  ['spec', () => specReporter],
  ['dot', () => dotReporter],
  ['tap', () => tapReporter],
  ['junit', () => junitReporter],
  ['lcov', () => lcovReporter],
]);

const kDefaultReporter = 'spec';
const kDefaultDestination = 'stdout';

function createRandomSeed(): number {
  return MathFloor(MathRandom() * (kMaxRandomSeed + 1));
}

function createSeededGenerator(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6D2B79F5) | 0;
    let value = MathImul(state ^ state >>> 15, 1 | state);
    value ^= value + MathImul(value ^ value >>> 7, 61 | value);
    return ((value ^ value >>> 14) >>> 0) / 4_294_967_296;
  };
}

function tryBuiltinReporter(name: string): ReporterFactory | undefined {
  const loader = kBuiltinReporters.get(name);
  if (loader === undefined) {
    return undefined;
  }
  return loader();
}

function shouldColorizeTestFiles(destinations: string[]): boolean {
  return ArrayPrototypeSome(destinations, (_, index) => {
    const destination = kBuiltinDestinations.get(destinations[index]);
    return Boolean(destination && colors.shouldColorize(destination));
  });
}

function parsePreviousRuns(rerunFailuresFilePath: string): unknown {
  let data: string;
  try {
    data = readFileSync(rerunFailuresFilePath, 'utf8') as string;
  } catch (err) {
    if (err !== null && typeof err === 'object' && (err as { code?: unknown }).code === 'ENOENT') {
      data = '[]';
    } else {
      throw err;
    }
  }
  return JSONParse(data);
}

type PipeDest = Parameters<ReturnType<typeof compose>['pipe']>[0];
type ReporterDestination = VelaWriteStream & PipeDest;

interface ReporterMapping {
  reporter: unknown;
  destination: PipeDest;
}

async function getReportersMap(
  reporters: string[],
  destinations: string[],
): Promise<ReporterMapping[]> {
  return SafePromiseAllReturnArrayLike(reporters, async (name: string, i: number) => {
    const destination = (kBuiltinDestinations.get(destinations[i]) ??
      createWriteStream(destinations[i], { flush: true })) as PipeDest;

    let reporter: unknown = tryBuiltinReporter(name);

    if (reporter === undefined) {
      let parentURL: string;

      try {
        parentURL = pathToFileURL(process.cwd() + '/').href;
      } catch {
        parentURL = 'file:///';
      }

      reporter = await getOrInitializeCascadedLoader().import(name, parentURL, {});
    }

    if (reporter !== null && typeof reporter === 'object' && 'default' in reporter && (reporter as { default?: unknown }).default) {
      reporter = (reporter as { default: unknown }).default;
    }

    if (
      typeof reporter === 'function' &&
      reporter.prototype &&
      ObjectGetOwnPropertyDescriptor(reporter.prototype, 'constructor')
    ) {
      reporter = new (reporter as new () => unknown)();
    }

    if (!reporter) {
      throw new ERR_INVALID_ARG_VALUE('Reporter', name, 'is not a valid reporter');
    }

    return { reporter, destination };
  });
}

class ReporterScope extends AsyncResource {
  reporters?: ReporterMapping[];
}

const reporterScope = new ReporterScope('TestReporterScope');
const testChannel = tracingChannel('node.test');

export interface GlobalTestOptions {
  isTestRunner: boolean;
  concurrency: number | boolean;
  coverage: boolean;
  coverageIncludeAll: boolean;
  coverageExcludeGlobs: string[] | undefined;
  coverageIncludeGlobs: string[] | undefined;
  destinations: string[];
  forceExit: boolean;
  isolation: 'process' | 'none' | undefined;
  branchCoverage: number | undefined;
  functionCoverage: number | undefined;
  lineCoverage: number | undefined;
  only: boolean;
  reporters: string[];
  setup: (rootReporter: TestsStream) => Promise<void>;
  globalSetupPath: string | undefined;
  shard: { index: number; total: number } | undefined;
  sourceMaps: boolean;
  testNamePatterns: RegExp[] | null;
  testSkipPatterns: RegExp[] | null;
  testTagFilterExpressions: string[] | null;
  testTagFilters: TagFilterAst[] | null;
  timeout: number;
  updateSnapshots: boolean;
  watch: boolean;
  randomize: boolean;
  randomSeed: number | undefined;
  rerunFailuresFilePath: string;
}

let globalTestOptions: GlobalTestOptions | undefined;

function mapPatternFlagToRegExArray(flagName: string): RegExp[] | null {
  const patterns = getOptionValue(flagName) as string[] | undefined;

  if (patterns && patterns.length > 0) {
    return ArrayPrototypeMap(patterns, (re: string) => convertStringToRegExp(re, flagName));
  }

  return null;
}

function parseCommandLine(): GlobalTestOptions {
  if (globalTestOptions) {
    return globalTestOptions;
  }

  const isTestRunner = Boolean(getOptionValue('--test'));
  const coverage = Boolean(getOptionValue('--experimental-test-coverage'));
  const coverageIncludeAll = Boolean(getOptionValue('--test-coverage-include-all'));
  const forceExit = Boolean(getOptionValue('--test-force-exit'));
  const sourceMaps = Boolean(getOptionValue('--enable-source-maps'));
  const updateSnapshots = Boolean(getOptionValue('--test-update-snapshots'));
  const watch = Boolean(getOptionValue('--watch'));
  const timeout = (getOptionValue('--test-timeout') as number) || Infinity;
  let randomize = Boolean(getOptionValue('--test-randomize'));
  const hasRandomSeedOption = Boolean(getOptionValue('[has_test_random_seed]'));
  const randomSeedOption = getOptionValue('--test-random-seed') as number;
  let randomSeed: number | undefined;
  const rerunFailuresFilePath = (getOptionValue('--test-rerun-failures') as string) || '';
  const isChildProcess = process.env.NODE_TEST_CONTEXT === 'child';
  const isChildProcessV8 = process.env.NODE_TEST_CONTEXT === 'child-v8';
  let globalSetupPath: string | undefined;
  let concurrency: number | boolean;
  let coverageExcludeGlobs: string[] | undefined;
  let coverageIncludeGlobs: string[] | undefined;
  let lineCoverage: number | undefined;
  let branchCoverage: number | undefined;
  let functionCoverage: number | undefined;
  let destinations: string[];
  let isolation: 'process' | 'none' | undefined;
  let only = Boolean(getOptionValue('--test-only'));
  let reporters: string[];
  let shard: { index: number; total: number } | undefined;
  let testNamePatterns = mapPatternFlagToRegExArray('--test-name-pattern');
  let testSkipPatterns = mapPatternFlagToRegExArray('--test-skip-pattern');
  let testTagFilters: TagFilterAst[] | null = null;
  let testTagFilterExpressions: string[] | null = null;

  if (isChildProcessV8) {
    kBuiltinReporters.set('v8-serializer', () => v8Reporter);
    reporters = ['v8-serializer'];
    destinations = [kDefaultDestination];
  } else if (isChildProcess) {
    reporters = ['tap'];
    destinations = [kDefaultDestination];
  } else {
    destinations = [...((getOptionValue('--test-reporter-destination') as string[]) || [])];
    reporters = [...((getOptionValue('--test-reporter') as string[]) || [])];
    globalSetupPath = (getOptionValue('--test-global-setup') as string) || '';
    if (reporters.length === 0 && destinations.length === 0) {
      ArrayPrototypePush(reporters, kDefaultReporter);
    }

    if (reporters.length === 1 && destinations.length === 0) {
      ArrayPrototypePush(destinations, kDefaultDestination);
    }

    if (destinations.length !== reporters.length) {
      throw new ERR_INVALID_ARG_VALUE(
        '--test-reporter',
        reporters,
        "must match the number of specified '--test-reporter-destination'",
      );
    }
  }

  if (isTestRunner) {
    isolation = getOptionValue('--test-isolation') as 'process' | 'none';

    const tagFilterFlag = getOptionValue('--experimental-test-tag-filter') as string[] | string | undefined;
    if (ArrayIsArray(tagFilterFlag) && tagFilterFlag.length > 0) {
      emitExperimentalWarning('Test tags');
      testTagFilterExpressions = tagFilterFlag;
      testTagFilters = ArrayPrototypeMap(
        tagFilterFlag,
        (expr: string, i: number) => parseTagFilterExpression(expr, `--experimental-test-tag-filter[${i}]`),
      );
    }

    if (isolation === 'none') {
      concurrency = 1;
    } else {
      concurrency = (getOptionValue('--test-concurrency') as number) || true;
      only = false;
      testNamePatterns = null;
      testSkipPatterns = null;
    }

    const shardOption = getOptionValue('--test-shard') as string;
    if (shardOption) {
      if (!RegExpPrototypeExec(/^\d+\/\d+$/, shardOption)) {
        throw new ERR_INVALID_ARG_VALUE(
          '--test-shard',
          shardOption,
          'must be in the form of <index>/<total>',
        );
      }

      const indexAndTotal = StringPrototypeSplit(shardOption, '/', 2);
      shard = {
        index: NumberParseInt(indexAndTotal[0], 10),
        total: NumberParseInt(indexAndTotal[1], 10),
      };
    }
  } else {
    concurrency = 1;
    const testNamePatternFlag = getOptionValue('--test-name-pattern') as string[] | undefined;
    only = Boolean(getOptionValue('--test-only'));
    testNamePatterns = testNamePatternFlag && testNamePatternFlag.length > 0
      ? ArrayPrototypeMap(
        testNamePatternFlag,
        (re: string) => convertStringToRegExp(re, '--test-name-pattern'),
      )
      : null;
    const testSkipPatternFlag = getOptionValue('--test-skip-pattern') as string[] | undefined;
    testSkipPatterns = testSkipPatternFlag && testSkipPatternFlag.length > 0
      ? ArrayPrototypeMap(testSkipPatternFlag, (re: string) => convertStringToRegExp(re, '--test-skip-pattern'))
      : null;
    const tagFilterFlag = getOptionValue('--experimental-test-tag-filter') as string[] | string | undefined;
    if (ArrayIsArray(tagFilterFlag) && tagFilterFlag.length > 0) {
      emitExperimentalWarning('Test tags');
      testTagFilterExpressions = tagFilterFlag;
      testTagFilters = ArrayPrototypeMap(
        tagFilterFlag,
        (expr: string, i: number) => parseTagFilterExpression(expr, `--experimental-test-tag-filter[${i}]`),
      );
    }
  }

  if (coverage) {
    coverageExcludeGlobs = getOptionValue('--test-coverage-exclude') as string[] | undefined;
    if (!coverageExcludeGlobs || coverageExcludeGlobs.length === 0) {
      coverageExcludeGlobs = [kDefaultPattern];
    }
    coverageIncludeGlobs = getOptionValue('--test-coverage-include') as string[] | undefined;

    branchCoverage = getOptionValue('--test-coverage-branches') as number;
    lineCoverage = getOptionValue('--test-coverage-lines') as number;
    functionCoverage = getOptionValue('--test-coverage-functions') as number;

    validateInteger(branchCoverage, '--test-coverage-branches', 0, 100);
    validateInteger(lineCoverage, '--test-coverage-lines', 0, 100);
    validateInteger(functionCoverage, '--test-coverage-functions', 0, 100);
  }

  if (rerunFailuresFilePath) {
    validatePath(rerunFailuresFilePath, '--test-rerun-failures');
  }

  if (hasRandomSeedOption) {
    validateUint32(randomSeedOption, '--test-random-seed');
    randomSeed = randomSeedOption;
    randomize = true;
  }

  const setup = reporterScope.bind(async (rootReporter: TestsStream): Promise<void> => {
    const reportersMap = await getReportersMap(reporters, destinations);
    for (let i = 0; i < reportersMap.length; i++) {
      const { reporter, destination } = reportersMap[i];
      compose(rootReporter, reporter).pipe(destination);
    }

    reporterScope.reporters = reportersMap;
  });

  globalTestOptions = {
    isTestRunner,
    concurrency,
    coverage,
    coverageIncludeAll,
    coverageExcludeGlobs,
    coverageIncludeGlobs,
    destinations,
    forceExit,
    isolation,
    branchCoverage,
    functionCoverage,
    lineCoverage,
    only,
    reporters,
    setup,
    globalSetupPath,
    shard,
    sourceMaps,
    testNamePatterns,
    testSkipPatterns,
    testTagFilterExpressions,
    testTagFilters,
    timeout,
    updateSnapshots,
    watch,
    randomize,
    randomSeed,
    rerunFailuresFilePath,
  };

  return globalTestOptions;
}

export interface HarnessCounters {
  all: number;
  failed: number;
  passed: number;
  cancelled: number;
  skipped: number;
  todo: number;
  topLevel: number;
  suites: number;
  tests: number;
}

export interface TestHarnessState {
  counters: HarnessCounters;
  success: boolean;
  bootstrapComplete?: boolean;
  bootstrapPromise?: Promise<void> | null;
  watching?: boolean;
  previousRuns?: unknown;
  shouldColorizeTestFiles?: boolean;
  teardown?: () => void;
}

export interface CountableTest {
  nesting: number;
  reportedType: string;
  passed: boolean;
  isTodo: boolean;
  skipped: boolean;
  cancelled: boolean;
  /** For the default harness only. */
  root?: { harness: TestHarnessState };
}

function countCompletedTest(test: CountableTest, harness: TestHarnessState = test.root!.harness): void {
  if (test.nesting === 0) {
    harness.counters.topLevel++;
  }
  if (test.reportedType === 'suite') {
    harness.counters.suites++;
    if (!test.passed && !test.isTodo) {
      harness.success = false;
    }
    return;
  }
  if (test.skipped) {
    harness.counters.skipped++;
  } else if (test.isTodo) {
    harness.counters.todo++;
  } else if (test.cancelled) {
    harness.counters.cancelled++;
    harness.success = false;
  } else if (!test.passed) {
    harness.counters.failed++;
    harness.success = false;
  } else {
    harness.counters.passed++;
  }
  harness.counters.tests++;
}

const memo: Map<string, string> = new SafeMap();
function addTableLine(prefix: string, width: number): string {
  const key = `${prefix}-${width}`;
  let value = memo.get(key);
  if (value === undefined) {
    value = `${prefix}${StringPrototypeRepeat('-', width)}\n`;
    memo.set(key, value);
  }

  return value;
}

const kHorizontalEllipsis = '\u2026';
function truncateStart(str: string, width: number): string {
  return str.length > width ? `${kHorizontalEllipsis}${StringPrototypeSlice(str, str.length - width + 1)}` : str;
}

function truncateEnd(str: string, width: number): string {
  return str.length > width ? `${StringPrototypeSlice(str, 0, width - 1)}${kHorizontalEllipsis}` : str;
}

function formatLinesToRanges(values: number[]): string[] {
  const ranges = ArrayPrototypeReduce(values, (prev: number[][], current: number, index: number, array: number[]) => {
    if ((index > 0) && ((current - array[index - 1]) === 1)) {
      prev[prev.length - 1][1] = current;
    } else {
      ArrayPrototypePush(prev, [current]);
    }
    return prev;
  }, [] as number[][]);
  return ArrayPrototypeMap(ranges, (range: number[]) => ArrayPrototypeJoin(range, '-'));
}

interface CoverageLine {
  line: number;
  count: number;
}

interface CoverageFile {
  path: string;
  coveredLinePercent: number;
  coveredBranchPercent: number;
  coveredFunctionPercent: number;
  lines: CoverageLine[];
}

export interface CoverageSummary {
  workingDirectory: string;
  files: CoverageFile[];
  totals: {
    coveredLinePercent: number;
    coveredBranchPercent: number;
    coveredFunctionPercent: number;
  };
}

function getUncoveredLines(lines: CoverageLine[]): number[] {
  const result: number[] = [];
  for (let i = 0; i < lines.length; i++) {
    if (lines[i].count === 0) {
      ArrayPrototypePush(result, lines[i].line);
    }
  }
  return result;
}

function formatUncoveredLines(lines: number[], table: boolean): string {
  if (table) return ArrayPrototypeJoin(formatLinesToRanges(lines), ' ');
  return ArrayPrototypeJoin(lines, ', ');
}

const kColumns = ['line %', 'branch %', 'funcs %'] as const;
const kColumnsKeys = ['coveredLinePercent', 'coveredBranchPercent', 'coveredFunctionPercent'] as const;
const kSeparator = ' | ';

interface FileTreeNode {
  file?: CoverageFile;
  [key: string]: FileTreeNode | CoverageFile | undefined;
}

function buildFileTree(summary: CoverageSummary): {
  tree: FileTreeNode;
  treeDepth: number;
  longestFile: number;
} {
  const tree: FileTreeNode = ObjectCreate(null);
  let treeDepth = 1;
  let longestFile = 0;

  ArrayPrototypeForEach(summary.files, (file: CoverageFile) => {
    let longestPart = 0;
    const parts = StringPrototypeSplit(relative(summary.workingDirectory, file.path), sep);
    let current = tree;

    ArrayPrototypeForEach(parts, (part: string, index: number) => {
      if (!current[part]) {
        current[part] = ObjectCreate(null);
      }
      current = current[part] as FileTreeNode;
      if (index === parts.length - 1) {
        current.file = file;
      }
      longestPart = MathMax(longestPart, part.length);
    });

    treeDepth = MathMax(treeDepth, parts.length);
    longestFile = MathMax(longestPart, longestFile);
  });

  return { tree, treeDepth, longestFile };
}

function getCoverageReport(
  pad: string,
  summary: CoverageSummary,
  symbol: string,
  color: string,
  table: boolean,
): string {
  const prefix = `${pad}${symbol}`;
  let report = `${color}${prefix}start of coverage report\n`;

  let filePadLength = 0;
  let columnPadLengths: number[] = [];
  let uncoveredLinesPadLength = Infinity;
  let tableWidth = 0;

  const { tree, treeDepth, longestFile } = buildFileTree(summary);
  if (table) {
    filePadLength = longestFile + (treeDepth - 1);
    if (color) {
      filePadLength += 2;
    }
    filePadLength = MathMax(filePadLength, 'all files'.length);
    const cols = process.stdout.columns || Infinity;
    if (filePadLength > (cols / 2)) {
      filePadLength = MathFloor(cols / 2);
    }
    const fileWidth = filePadLength + 2;

    columnPadLengths = ArrayPrototypeMap(kColumns, (column: string) => MathMax(column.length, 6));
    const columnsWidth = ArrayPrototypeReduce(columnPadLengths, (acc: number, len: number) => acc + len + 3, 0);

    uncoveredLinesPadLength = ArrayPrototypeReduce(
      summary.files,
      (acc: number, file: CoverageFile) =>
        MathMax(acc, formatUncoveredLines(getUncoveredLines(file.lines), table).length),
      0,
    );
    uncoveredLinesPadLength = MathMax(uncoveredLinesPadLength, 'uncovered lines'.length);
    const uncoveredLinesWidth = uncoveredLinesPadLength + 2;

    tableWidth = fileWidth + columnsWidth + uncoveredLinesWidth;

    const availableWidth = cols - prefix.length;
    const columnsExtras = tableWidth - availableWidth;
    if (columnsExtras > 0) {
      filePadLength = MathMin(availableWidth * 0.5, filePadLength);
      uncoveredLinesPadLength = MathMax(availableWidth - columnsWidth - (filePadLength + 2) - 2, 1);
      tableWidth = availableWidth;
    } else {
      uncoveredLinesPadLength = Infinity;
    }
  }

  function getCell(
    str: string,
    width: number,
    padFn: ((s: string, w: number) => string) | false,
    truncateFn: ((s: string, w: number) => string) | false,
    coverage?: number | string,
  ): string {
    if (!table) return str;

    let result = str;
    if (padFn) result = padFn(result, width);
    if (truncateFn) result = truncateFn(result, width);
    if (color && typeof coverage === 'number') {
      if (coverage > 90) return `${coverageColors.high}${result}${color}`;
      if (coverage > 50) return `${coverageColors.medium}${result}${color}`;
      return `${coverageColors.low}${result}${color}`;
    }
    return result;
  }

  function writeReportLine(line: {
    file: string;
    depth?: number;
    coveragesColumns: readonly (number | string)[];
    fileCoverage: number | undefined;
    uncoveredLines: string;
  }): string {
    const depth = line.depth ?? 0;
    const fileColumn = `${prefix}${StringPrototypeRepeat(' ', depth)}${getCell(line.file, filePadLength - depth, StringPrototypePadEnd, truncateStart, line.fileCoverage)}`;
    const coverageColumns = ArrayPrototypeJoin(ArrayPrototypeMap(line.coveragesColumns, (coverage: number | string, j: number) => {
      const coverageText = typeof coverage === 'number' ? NumberPrototypeToFixed(coverage, 2) : coverage;
      return getCell(coverageText, columnPadLengths[j] ?? 0, StringPrototypePadStart, false, coverage);
    }), kSeparator);

    const uncoveredLinesColumn = getCell(line.uncoveredLines, uncoveredLinesPadLength, false, truncateEnd);

    return `${fileColumn}${kSeparator}${coverageColumns}${kSeparator}${uncoveredLinesColumn}\n`;
  }

  function printCoverageBodyTree(node: FileTreeNode, depth = 0): void {
    for (const key in node) {
      const child = node[key] as FileTreeNode | undefined;
      if (!child) continue;
      if (child.file?.path) {
        const file = child.file;
        const fileName = ArrayPrototypePop(StringPrototypeSplit(file.path, sep)) ?? '';

        let fileCoverage = 0;
        const coverages = ArrayPrototypeMap(kColumnsKeys, (columnKey: typeof kColumnsKeys[number]) => {
          const percent = file[columnKey];
          fileCoverage += percent;
          return percent;
        });
        fileCoverage /= kColumnsKeys.length;

        const uncoveredLines = formatUncoveredLines(getUncoveredLines(file.lines), table);

        report += writeReportLine({
          file: fileName,
          depth,
          coveragesColumns: coverages,
          fileCoverage,
          uncoveredLines,
        });
      } else {
        report += writeReportLine({
          file: key,
          depth,
          coveragesColumns: ArrayPrototypeMap(columnPadLengths, () => ''),
          fileCoverage: undefined,
          uncoveredLines: '',
        });
        printCoverageBodyTree(child, depth + 1);
      }
    }
  }

  if (table) report += addTableLine(prefix, tableWidth);

  report += writeReportLine({
    file: 'file',
    coveragesColumns: kColumns,
    fileCoverage: undefined,
    uncoveredLines: 'uncovered lines',
  });

  if (table) report += addTableLine(prefix, tableWidth);

  printCoverageBodyTree(tree);

  if (table) report += addTableLine(prefix, tableWidth);

  const allFilesCoverages = ArrayPrototypeMap(kColumnsKeys, (columnKey: typeof kColumnsKeys[number]) => summary.totals[columnKey]);
  report += writeReportLine({
    file: 'all files',
    coveragesColumns: allFilesCoverages,
    fileCoverage: undefined,
    uncoveredLines: '',
  });

  if (table) report += addTableLine(prefix, tableWidth);

  report += `${prefix}end of coverage report\n`;
  if (color) {
    report += colors.white;
  }
  return report;
}

async function setupGlobalSetupTeardownFunctions(
  globalSetupPath: string | undefined,
  cwd: string,
): Promise<{
  globalSetupFunction: (() => unknown) | undefined;
  globalTeardownFunction: (() => unknown) | undefined;
}> {
  let globalSetupFunction: (() => unknown) | undefined;
  let globalTeardownFunction: (() => unknown) | undefined;
  if (globalSetupPath) {
    validatePath(globalSetupPath, 'options.globalSetupPath');
    const fileURL = pathToFileURL(resolve(cwd, globalSetupPath));
    const globalSetupModule = await getOrInitializeCascadedLoader()
      .import(fileURL, pathToFileURL(cwd + sep).href, {});
    if (globalSetupModule.globalSetup) {
      validateFunction(globalSetupModule.globalSetup, 'globalSetupModule.globalSetup');
      globalSetupFunction = globalSetupModule.globalSetup as () => unknown;
    }
    if (globalSetupModule.globalTeardown) {
      validateFunction(globalSetupModule.globalTeardown, 'globalSetupModule.globalTeardown');
      globalTeardownFunction = globalSetupModule.globalTeardown as () => unknown;
    }
  }
  return { globalSetupFunction, globalTeardownFunction };
}

export {
  convertStringToRegExp,
  countCompletedTest,
  createRandomSeed,
  createSeededGenerator,
  createDeferredCallback,
  getCallerLocation,
  isTestFailureError,
  kDefaultPattern,
  kMaxRandomSeed,
  parseCommandLine,
  reporterScope,
  shouldColorizeTestFiles,
  getCoverageReport,
  setupGlobalSetupTeardownFunctions,
  parsePreviousRuns,
  testChannel,
};
