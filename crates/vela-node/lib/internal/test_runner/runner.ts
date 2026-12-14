// Ported from Node.js v26.12.1, lib/internal/test_runner/runner.js
// (MIT: see crates/vela-node/LICENSE).
// Full option validation and test tree setup; spawning child processes or dynamic
// module loading for file-based runs is not yet available in Vela.

import { codes } from 'node:internal/errors';
import { validatePath } from 'node:internal/fs/utils';
import { emitExperimentalWarning, kEmptyObject } from 'node:internal/util';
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
import { createTestTree, type GlobalRunOptions } from 'node:internal/test_runner/harness';
import { parseTagFilterExpression, type TagFilterAst } from 'node:internal/test_runner/tag_filter';
import { kTestCodeFailure, type TestOptions } from 'node:internal/test_runner/test';
import type { TestsStream } from 'node:internal/test_runner/tests_stream';
import {
  convertStringToRegExp,
  createRandomSeed,
  kDefaultPattern,
  parseCommandLine,
} from 'node:internal/test_runner/utils';

const {
  ArrayIsArray,
  ArrayPrototypeFilter,
  ArrayPrototypeMap,
  ArrayPrototypeSlice,
} = primordials;

const { ERR_INVALID_ARG_TYPE, ERR_INVALID_ARG_VALUE, ERR_TEST_FAILURE } = codes;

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
  testNamePatterns?: string | RegExp | (string | RegExp)[];
  testSkipPatterns?: string | RegExp | (string | RegExp)[];
  testTagFilters?: string | string[] | TagFilterAst[];
  testTagFilterExpressions?: string[];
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
  const baseOptions = parseCommandLine();
  const globalOptions: GlobalRunOptions = {
    ...baseOptions,
    setup: setup
      ? async (reporter: TestsStream) => { await setup(reporter); }
      : baseOptions.setup,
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
    testTagFilterExpressions,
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
  let testFiles = files ?? [];

  if (randomize) {
    root.diagnostic(`Randomized test order seed: ${randomSeed}`);
  }

  if (shard) {
    testFiles = ArrayPrototypeFilter(testFiles, (_: string, index: number) => index % shard.total === shard.index - 1);
  }

  (async () => {
    try {
      await root.harness!.bootstrapPromise;
      root.harness!.bootstrapPromise = null;
      if (typeof setup === 'function') {
        await setup(root.reporter);
      }
      if (testFiles.length > 0) {
        root.fail(new ERR_TEST_FAILURE(
          'run() with external test files requires child_process or dynamic module loading, which is not yet supported in Vela',
          kTestCodeFailure,
        ));
      }
    } catch (err) {
      root.fail(new ERR_TEST_FAILURE(err, kTestCodeFailure));
    } finally {
      root.postRun();
    }
  })();

  return root.reporter;
}

export { run };
