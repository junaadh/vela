// Ported from Node.js v26.12.1, lib/internal/test_runner/reporter/utils.js
// (MIT: see crates/vela-node/LICENSE).

import { inspectWithNoCustomRetry } from 'node:internal/errors';
import colors from 'node:internal/util/colors';

const {
  ArrayPrototypeJoin,
  RegExpPrototypeSymbolSplit,
  SafeMap,
  StringPrototypeRepeat,
} = primordials;

const indentMemo: Map<number, string> = new SafeMap();

const inspectOptions = {
  colors: colors.shouldColorize(process.stdout),
  breakLength: Infinity,
};

const reporterUnicodeSymbolMap: Record<string, string> = {
  'test:fail': '\u2716 ',
  'test:pass': '\u2714 ',
  'test:diagnostic': '\u2139 ',
  'test:log': '\u2139 ',
  'test:coverage': '\u2139 ',
  'arrow:right': '\u25B6 ',
  'hyphen:minus': '\uFE63 ',
  'warning:alert': '\u26A0 ',
};

const reporterColorMap: Record<string, string> = {
  get 'test:fail'() {
    return colors.red;
  },
  get 'test:pass'() {
    return colors.green;
  },
  get 'test:diagnostic'() {
    return colors.blue;
  },
  get 'test:log'() {
    return colors.blue;
  },
  get 'info'() {
    return colors.blue;
  },
  get 'warn'() {
    return colors.yellow ?? '';
  },
  get 'error'() {
    return colors.red;
  },
};

function indent(nesting: number): string {
  let value = indentMemo.get(nesting);
  if (value === undefined) {
    value = StringPrototypeRepeat('  ', nesting);
    indentMemo.set(nesting, value);
  }
  return value;
}

function formatError(error: unknown, indentStr: string): string {
  const errObj = error as { code?: unknown; cause?: unknown } | null;
  const err = errObj?.code === 'ERR_TEST_FAILURE' ? errObj.cause : error;
  const message = ArrayPrototypeJoin(
    RegExpPrototypeSymbolSplit(
      /\r?\n/,
      inspectWithNoCustomRetry(err, inspectOptions),
    ),
    `\n${indentStr}  `,
  );
  return `\n${indentStr}  ${message}\n`;
}

export interface ReportEventData {
  name?: string;
  nesting?: number;
  skip?: string | boolean;
  todo?: string | boolean;
  expectFailure?: string | boolean;
  file?: string;
  line?: number;
  column?: number;
  message?: string;
  level?: string;
  summary?: unknown;
  tests?: { name: string; nesting: number; file?: string; line?: number; column?: number }[];
  details?: {
    duration_ms?: number;
    passed_on_attempt?: number;
    error?: unknown;
    type?: string;
    attempt?: number;
    classname?: string;
  };
  classname?: string;
  testNumber?: number;
}

function formatTestReport(
  type: string,
  data: ReportEventData,
  showErrorDetails = true,
  prefix = '',
  indentStr = '',
): string {
  let color = reporterColorMap[type] ?? colors.white;
  let symbol = reporterUnicodeSymbolMap[type] ?? ' ';
  const { skip, todo, expectFailure } = data;
  const duration_ms = data.details?.duration_ms
    ? ` ${colors.gray}(${data.details.duration_ms}ms)${colors.white}`
    : '';
  const replayed = data.details?.passed_on_attempt !== undefined
    ? ` ${colors.gray}(passed on attempt ${data.details.passed_on_attempt})${colors.white}`
    : '';
  let title = `${data.name}${duration_ms}${replayed}`;

  if (skip !== undefined) {
    title += ` # ${typeof skip === 'string' && skip.length ? skip : 'SKIP'}`;
    color = colors.gray;
    symbol = reporterUnicodeSymbolMap['hyphen:minus'];
  } else if (todo !== undefined) {
    title += ` # ${typeof todo === 'string' && todo.length ? todo : 'TODO'}`;
    if (type === 'test:fail') {
      color = colors.yellow ?? '';
      symbol = reporterUnicodeSymbolMap['warning:alert'];
    }
  } else if (expectFailure !== undefined) {
    title += ' # EXPECTED FAILURE';
  }

  const err = showErrorDetails && data.details?.error ? formatError(data.details.error, indentStr) : '';

  return `${prefix}${indentStr}${color}${symbol}${title}${colors.white}${err}`;
}

export {
  reporterUnicodeSymbolMap,
  reporterColorMap,
  formatTestReport,
  indent,
};
