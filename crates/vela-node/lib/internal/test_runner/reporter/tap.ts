// Ported from Node.js v26.12.1, lib/internal/test_runner/reporter/tap.js
// (MIT: see crates/vela-node/LICENSE).

import { inspectWithNoCustomRetry } from 'node:internal/errors';
import { isError, kEmptyObject } from 'node:internal/util';
import { isDate } from 'node:internal/util/types';
import { kUnwrapErrors } from 'node:internal/test_runner/test';
import { getCoverageReport, type CoverageSummary } from 'node:internal/test_runner/utils';
import type { ReportEventData } from 'node:internal/test_runner/reporter/utils';

const {
  ArrayPrototypeForEach,
  ArrayPrototypeJoin,
  ArrayPrototypePush,
  DatePrototypeToISOString,
  ObjectEntries,
  RegExpPrototypeSymbolReplace,
  RegExpPrototypeSymbolSplit,
  SafeMap,
  SafeSet,
  StringPrototypeRepeat,
  StringPrototypeReplaceAll,
  Boolean,
} = primordials;

const kDefaultIndent = '    ';
const kFrameStartRegExp = /^ {4}at /;
const kLineBreakRegExp = /\n|\r\n/;
const kDefaultTAPVersion = 13;
const inspectOptions = { __proto__: null, colors: false, breakLength: Infinity };

async function* tapReporter(
  source: AsyncIterable<{ type: string; data: ReportEventData & { count?: number } }>,
): AsyncGenerator<string, void, unknown> {
  yield `TAP version ${kDefaultTAPVersion}\n`;
  for await (const { type, data } of source) {
    switch (type) {
      case 'test:fail': {
        yield reportTest(
          data.nesting ?? 0,
          data.testNumber ?? 0,
          'not ok',
          data.name,
          data.skip,
          data.todo,
          data.expectFailure,
        );
        const location = data.file ? `${data.file}:${data.line}:${data.column}` : null;
        yield reportDetails(data.nesting ?? 0, data.details, location);
        break;
      }
      case 'test:pass':
        yield reportTest(
          data.nesting ?? 0,
          data.testNumber ?? 0,
          'ok',
          data.name,
          data.skip,
          data.todo,
          data.expectFailure,
        );
        yield reportDetails(data.nesting ?? 0, data.details, null);
        break;
      case 'test:plan':
        yield `${indent(data.nesting ?? 0)}1..${data.count}\n`;
        break;
      case 'test:start':
        yield `${indent(data.nesting ?? 0)}# Subtest: ${tapEscape(data.name ?? '')}\n`;
        break;
      case 'test:stderr':
      case 'test:stdout': {
        const lines = RegExpPrototypeSymbolSplit(kLineBreakRegExp, data.message ?? '');
        for (let i = 0; i < lines.length; i++) {
          if (lines[i].length === 0) continue;
          yield `# ${tapEscape(lines[i])}\n`;
        }
        break;
      }
      case 'test:diagnostic':
      case 'test:log':
        yield `${indent(data.nesting ?? 0)}# ${tapEscape(data.message ?? '')}\n`;
        break;
      case 'test:coverage':
        yield getCoverageReport(indent(data.nesting ?? 0), data.summary as CoverageSummary, '# ', '', true);
        break;
      case 'test:interrupted': {
        const tests = data.tests ?? [];
        for (let i = 0; i < tests.length; i++) {
          const test = tests[i];
          let msg = `Interrupted while running: ${test.name}`;
          if (test.file) {
            msg += ` at ${test.file}:${test.line}:${test.column}`;
          }
          yield `# ${tapEscape(msg)}\n`;
        }
        break;
      }
    }
  }
}

function reportTest(
  nesting: number,
  testNumber: number,
  status: string,
  name: string | undefined,
  skip: string | boolean | undefined,
  todo: string | boolean | undefined,
  expectFailure: string | boolean | undefined,
): string {
  let line = `${indent(nesting)}${status} ${testNumber}`;

  if (name) {
    line += ` ${tapEscape(`- ${name}`)}`;
  }

  if (skip !== undefined) {
    line += ` # SKIP${typeof skip === 'string' && skip.length ? ` ${tapEscape(skip)}` : ''}`;
  } else if (todo !== undefined) {
    line += ` # TODO${typeof todo === 'string' && todo.length ? ` ${tapEscape(todo)}` : ''}`;
  } else if (expectFailure !== undefined) {
    line += ` # EXPECTED FAILURE${typeof expectFailure === 'string' ? ` ${tapEscape(expectFailure)}` : ''}`;
  }

  line += '\n';
  return line;
}

function reportDetails(
  nesting: number,
  data: ReportEventData['details'] = kEmptyObject as ReportEventData['details'],
  location: string | null,
): string {
  const { error, duration_ms } = data ?? {};
  const _indent = indent(nesting);
  let details = `${_indent}  ---\n`;

  details += jsToYaml(_indent, 'duration_ms', duration_ms, new SafeSet());
  details += jsToYaml(_indent, 'type', data?.type, new SafeSet());

  if (location) {
    details += jsToYaml(_indent, 'location', location, new SafeSet());
  }

  details += jsToYaml(_indent, null, error, new SafeSet());
  details += `${_indent}  ...\n`;
  return details;
}

const memo: Map<number, string> = new SafeMap();
function indent(nesting: number): string {
  let value = memo.get(nesting);
  if (value === undefined) {
    value = StringPrototypeRepeat(kDefaultIndent, nesting);
    memo.set(nesting, value);
  }
  return value;
}

function tapEscape(input: string): string {
  let result = StringPrototypeReplaceAll(input, '\b', '\\b');
  result = StringPrototypeReplaceAll(result, '\f', '\\f');
  result = StringPrototypeReplaceAll(result, '\t', '\\t');
  result = StringPrototypeReplaceAll(result, '\n', '\\n');
  result = StringPrototypeReplaceAll(result, '\r', '\\r');
  result = StringPrototypeReplaceAll(result, '\v', '\\v');
  result = StringPrototypeReplaceAll(result, '\\', '\\\\');
  result = StringPrototypeReplaceAll(result, '#', '\\#');
  return result;
}

interface ErrorDetails {
  cause?: ErrorDetails;
  code?: string;
  failureType?: string;
  message?: string;
  expected?: unknown;
  actual?: unknown;
  operator?: string;
  stack?: string;
  name?: string;
}

function isAssertionLike(value: unknown): value is { expected: unknown; actual: unknown; operator?: string } {
  return Boolean(value && typeof value === 'object' && 'expected' in value && 'actual' in value);
}

function jsToYaml(indentStr: string, name: string | null, value: unknown, seen: Set<unknown>): string {
  if (value === undefined) {
    return '';
  }

  const prefix = `${indentStr}  ${name}:`;

  if (value === null) {
    return `${prefix} ~\n`;
  }

  if (typeof value !== 'object') {
    if (typeof value !== 'string') {
      return `${prefix} ${inspectWithNoCustomRetry(value, inspectOptions)}\n`;
    }

    const lines = RegExpPrototypeSymbolSplit(kLineBreakRegExp, value);

    if (lines.length === 1) {
      return `${prefix} ${inspectWithNoCustomRetry(value, inspectOptions)}\n`;
    }

    let str = `${prefix} |-\n`;
    for (let i = 0; i < lines.length; i++) {
      str += `${indentStr}    ${lines[i]}\n`;
    }
    return str;
  }

  seen.add(value);
  const entries = ObjectEntries(value as Record<string, unknown>);
  const isErrorObj = isError(value);
  let propsIndent = indentStr;
  let result = '';

  if (name != null) {
    result += prefix;
    if (isDate(value)) {
      result += ' ' + DatePrototypeToISOString(value);
    }
    result += '\n';
    propsIndent += '  ';
  }

  for (let i = 0; i < entries.length; i++) {
    const { 0: key, 1: val } = entries[i];

    if (isErrorObj && (key === 'cause' || key === 'code')) {
      continue;
    }
    if (seen.has(val)) {
      result += `${propsIndent}  ${key}: <Circular>\n`;
      continue;
    }

    result += jsToYaml(propsIndent, key, val, seen);
  }

  if (isErrorObj) {
    const errVal = value as ErrorDetails;
    const {
      cause,
      code,
      failureType,
      message,
      expected,
      actual,
      operator,
      stack,
      name: errorName,
    } = errVal;
    let errMsg = message ?? '<unknown error>';
    let errName = errorName;
    let errStack = stack;
    let errCode = code;
    let errExpected = expected;
    let errActual = actual;
    let errOperator = operator;
    let errIsAssertion = isAssertionLike(value);

    if (code === 'ERR_TEST_FAILURE' && failureType && kUnwrapErrors.has(failureType)) {
      errStack = cause?.stack ?? errStack;
      errCode = cause?.code ?? errCode;
      errName = cause?.name ?? errName;
      errMsg = cause?.message ?? errMsg;

      if (isAssertionLike(cause)) {
        errExpected = cause.expected;
        errActual = cause.actual;
        errOperator = cause.operator ?? errOperator;
        errIsAssertion = true;
      }
    }

    result += jsToYaml(indentStr, 'error', errMsg, seen);

    if (errCode) {
      result += jsToYaml(indentStr, 'code', errCode, seen);
    }
    if (errName && errName !== 'Error') {
      result += jsToYaml(indentStr, 'name', errName, seen);
    }

    if (errIsAssertion) {
      result += jsToYaml(indentStr, 'expected', errExpected, new SafeSet(seen));
      result += jsToYaml(indentStr, 'actual', errActual, new SafeSet(seen));
      if (errOperator) {
        result += jsToYaml(indentStr, 'operator', errOperator, seen);
      }
    }

    if (typeof errStack === 'string') {
      const frames: string[] = [];

      ArrayPrototypeForEach(
        RegExpPrototypeSymbolSplit(kLineBreakRegExp, errStack),
        (frame: string) => {
          const processed = RegExpPrototypeSymbolReplace(kFrameStartRegExp, frame, '');
          if (processed.length > 0 && processed.length !== frame.length) {
            ArrayPrototypePush(frames, processed);
          }
        },
      );

      if (frames.length > 0) {
        const frameDelimiter = `\n${indentStr}    `;
        result += `${indentStr}  stack: |-${frameDelimiter}`;
        result += `${ArrayPrototypeJoin(frames, frameDelimiter)}\n`;
      }
    }
  }

  return result;
}

export default tapReporter;
