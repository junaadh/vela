// Ported from Node.js v26.12.1, lib/internal/test_runner/assert.js
// (MIT: see crates/vela-node/LICENSE).

import assert, { AssertionError } from 'node:assert';
import { codes } from 'node:internal/errors';
import { isDeepStrictEqual } from 'node:internal/util/comparisons';
import {
  validateFunction,
  validateInteger,
  validateString,
} from 'node:internal/validators';
import { MockFunctionContext } from 'node:internal/test_runner/mock/mock';

const { ReflectGet, SafeMap } = primordials;
const { ERR_INVALID_ARG_TYPE } = codes;

type AssertFn = (...args: never[]) => unknown;

const methodsToCopy = [
  'deepEqual',
  'deepStrictEqual',
  'doesNotMatch',
  'doesNotReject',
  'doesNotThrow',
  'equal',
  'fail',
  'ifError',
  'match',
  'notDeepEqual',
  'notDeepStrictEqual',
  'notEqual',
  'notStrictEqual',
  'partialDeepStrictEqual',
  'rejects',
  'strictEqual',
  'throws',
] as const;

let assertMap: Map<string, AssertFn> | undefined;

function getMockContext(fn: unknown): MockFunctionContext {
  const ctx = (fn !== null && (typeof fn === 'function' || typeof fn === 'object'))
    ? (fn as { mock?: unknown }).mock
    : undefined;

  if (!(ctx instanceof MockFunctionContext)) {
    throw new ERR_INVALID_ARG_TYPE('fn', 'mock function', fn);
  }

  return ctx;
}

function called(fn: unknown, message?: string | Error): void {
  const count = getMockContext(fn).callCount();

  if (count === 0) {
    throw new AssertionError({
      message: message ?? 'Expected mock function to have been called',
      actual: count,
      operator: 'called',
      stackStartFn: called,
    });
  }
}

function callCount(fn: unknown, times: number, message?: string | Error): void {
  validateInteger(times, 'times', 0);
  const count = getMockContext(fn).callCount();

  if (count !== times) {
    throw new AssertionError({
      message: message ??
        `Expected mock function to have been called ${times} times, but it was called ${count} times`,
      actual: count,
      expected: times,
      operator: 'callCount',
      stackStartFn: callCount,
    });
  }
}

function assertCalledWithAt(
  fn: unknown,
  n: number,
  args: unknown[],
  stackStartFn: (...a: never[]) => unknown,
): void {
  const calls = getMockContext(fn).calls;

  if (n > calls.length) {
    throw new AssertionError({
      message: `Expected mock function to have been called at least ${n} times, ` +
        `but it was called ${calls.length} times`,
      actual: calls.length,
      expected: n,
      operator: stackStartFn.name,
      stackStartFn,
    });
  }

  const actual = calls[n - 1].arguments;

  if (!isDeepStrictEqual(actual, args)) {
    throw new AssertionError({
      message: `Expected call ${n} of mock function to have been called with:`,
      actual,
      expected: args,
      operator: 'deepStrictEqual',
      stackStartFn,
    });
  }
}

function nthCalledWith(fn: unknown, n: number, ...args: unknown[]): void {
  validateInteger(n, 'n', 1);
  assertCalledWithAt(fn, n, args, nthCalledWith as AssertFn);
}

function lastCalledWith(fn: unknown, ...args: unknown[]): void {
  const count = getMockContext(fn).callCount();

  if (count === 0) {
    throw new AssertionError({
      message: 'Expected mock function to have been called',
      actual: count,
      operator: 'lastCalledWith',
      stackStartFn: lastCalledWith as AssertFn,
    });
  }

  assertCalledWithAt(fn, count, args, lastCalledWith as AssertFn);
}

function getAssertionMap(): Map<string, AssertFn> {
  if (assertMap === undefined) {
    assertMap = new SafeMap();
    for (let i = 0; i < methodsToCopy.length; i++) {
      const name = methodsToCopy[i];
      const method = ReflectGet(assert, name);
      if (typeof method === 'function') {
        assertMap.set(name, method as AssertFn);
      }
    }

    assertMap.set('called', called as AssertFn);
    assertMap.set('callCount', callCount as AssertFn);
    assertMap.set('lastCalledWith', lastCalledWith as AssertFn);
    assertMap.set('nthCalledWith', nthCalledWith as AssertFn);
  }

  return assertMap;
}

function register(name: string, fn: AssertFn): void {
  validateString(name, 'name');
  validateFunction(fn, 'fn');
  const map = getAssertionMap();
  map.set(name, fn);
}

export { getAssertionMap, register };
export type { AssertFn };
