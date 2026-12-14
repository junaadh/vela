// Ported from Node.js v26.12.1, lib/internal/test_runner/reporter/spec.js
// (MIT: see crates/vela-node/LICENSE).

import assert from 'node:assert';
import { relative } from 'node:path';
import Transform from 'node:internal/streams/transform';
import colors from 'node:internal/util/colors';
import { kSubtestsFailed } from 'node:internal/test_runner/test';
import { getCoverageReport, type CoverageSummary } from 'node:internal/test_runner/utils';
import {
  formatTestReport,
  indent,
  reporterColorMap,
  reporterUnicodeSymbolMap,
  type ReportEventData,
} from 'node:internal/test_runner/reporter/utils';

const {
  ArrayPrototypeJoin,
  ArrayPrototypePop,
  ArrayPrototypePush,
  ArrayPrototypeShift,
  ArrayPrototypeUnshift,
  Date,
  DatePrototypeToLocaleString,
} = primordials;

interface SpecEvent {
  type: string;
  data: ReportEventData;
}

class SpecReporter extends Transform {
  #stack: SpecEvent[] = [];
  #reported: ReportEventData[] = [];
  #failedTests: ReportEventData[] = [];
  #cwd = process.cwd();

  constructor() {
    super({ writableObjectMode: true });
    colors.refresh();
  }

  #formatFailedTestResults(): string {
    if (this.#failedTests.length === 0) {
      return '';
    }

    const results: string[] = [
      `\n${reporterColorMap['test:fail']}${reporterUnicodeSymbolMap['test:fail']}failing tests:${colors.white}\n`,
    ];

    for (let i = 0; i < this.#failedTests.length; i++) {
      const test = this.#failedTests[i];
      const formattedErr = formatTestReport('test:fail', test);

      if (test.file) {
        const relPath = relative(this.#cwd, test.file);
        const location = `test at ${relPath}:${test.line}:${test.column}`;
        ArrayPrototypePush(results, location);
      }

      ArrayPrototypePush(results, formattedErr);
    }

    this.#failedTests = [];
    return ArrayPrototypeJoin(results, '\n');
  }

  #handleTestReportEvent(type: string, data: ReportEventData): string {
    const subtest = ArrayPrototypeShift(this.#stack);
    if (subtest) {
      assert(subtest.type === 'test:start');
      assert(subtest.data.nesting === data.nesting);
      assert(subtest.data.name === data.name);
    }
    let prefix = '';
    while (this.#stack.length) {
      const parent = ArrayPrototypePop(this.#stack)!;
      assert(parent.type === 'test:start');
      const msg = parent.data;
      ArrayPrototypeUnshift(this.#reported, msg);
      prefix += `${indent(msg.nesting ?? 0)}${reporterUnicodeSymbolMap['arrow:right']}${msg.name}\n`;
    }
    const indentation = indent(data.nesting ?? 0);
    return `${formatTestReport(type, data, false, prefix, indentation)}\n`;
  }

  #handleEvent({ type, data }: SpecEvent): string | undefined {
    switch (type) {
      case 'test:fail': {
        const err = data.details?.error as { failureType?: unknown } | undefined;
        if (err?.failureType !== kSubtestsFailed) {
          ArrayPrototypePush(this.#failedTests, data);
        }
        return this.#handleTestReportEvent(type, data);
      }
      case 'test:pass':
        return this.#handleTestReportEvent(type, data);
      case 'test:start':
        ArrayPrototypeUnshift(this.#stack, { data, type });
        break;
      case 'test:stderr':
      case 'test:stdout':
        return data.message;
      case 'test:diagnostic':
      case 'test:log': {
        const diagnosticColor = (data.level ? reporterColorMap[data.level] : undefined) || reporterColorMap[type];
        return `${diagnosticColor}${indent(data.nesting ?? 0)}${reporterUnicodeSymbolMap[type]}${data.message}${colors.white}\n`;
      }
      case 'test:coverage':
        return getCoverageReport(
          indent(data.nesting ?? 0),
          data.summary as CoverageSummary,
          reporterUnicodeSymbolMap['test:coverage'],
          colors.blue,
          true,
        );
      case 'test:summary':
        if (data.file === undefined) {
          return this.#formatFailedTestResults();
        }
        break;
      case 'test:watch:restarted':
        return `\nRestarted at ${DatePrototypeToLocaleString(new Date())}\n`;
      case 'test:interrupted':
        return this.#formatInterruptedTests(data.tests ?? []);
    }
    return undefined;
  }

  #formatInterruptedTests(tests: NonNullable<ReportEventData['tests']>): string {
    if (tests.length === 0) {
      return '';
    }

    const results: string[] = [
      `\n${colors.yellow}Interrupted while running:${colors.white}\n`,
    ];

    for (let i = 0; i < tests.length; i++) {
      const test = tests[i];
      let msg = `${indent(test.nesting)}${reporterUnicodeSymbolMap['warning:alert']}${test.name}`;
      if (test.file) {
        const relPath = relative(this.#cwd, test.file);
        msg += ` ${colors.gray}(${relPath}:${test.line}:${test.column})${colors.white}`;
      }
      ArrayPrototypePush(results, msg);
    }

    return ArrayPrototypeJoin(results, '\n') + '\n';
  }

  _transform(
    { type, data }: SpecEvent,
    _encoding: string,
    callback: (error?: Error | null, data?: string) => void,
  ): void {
    callback(null, this.#handleEvent({ type, data }));
  }

  _flush(callback: (error?: Error | null, data?: string) => void): void {
    callback(null, this.#formatFailedTestResults());
  }
}

export default SpecReporter;
