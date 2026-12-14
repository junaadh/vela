// Ported from Node.js v26.12.1, lib/internal/test_runner/reporter/dot.js
// (MIT: see crates/vela-node/LICENSE).

import colors from 'node:internal/util/colors';
import { getCoverageReport, type CoverageSummary } from 'node:internal/test_runner/utils';
import {
  formatTestReport,
  reporterColorMap,
  reporterUnicodeSymbolMap,
  type ReportEventData,
} from 'node:internal/test_runner/reporter/utils';

const {
  ArrayPrototypePush,
  MathMax,
} = primordials;

function getLineLength(): number {
  return MathMax(process.stdout.columns ?? 20, 20);
}

async function* dot(
  source: AsyncIterable<{ type: string; data: ReportEventData }>,
): AsyncGenerator<string, void, unknown> {
  let count = 0;
  let columns = getLineLength();
  const failedTests: ReportEventData[] = [];
  const diagnostics: ReportEventData[] = [];
  let coverage: ReportEventData | undefined;
  for await (const { type, data } of source) {
    if (type === 'test:pass') {
      yield `${colors.green}.${colors.reset}`;
    }
    if (type === 'test:fail') {
      yield `${colors.red}X${colors.reset}`;
      ArrayPrototypePush(failedTests, data);
    }
    if ((type === 'test:fail' || type === 'test:pass') && ++count === columns) {
      yield '\n';
      columns = getLineLength();
      count = 0;
    }
    if (type === 'test:diagnostic' && data.level === 'error') {
      ArrayPrototypePush(diagnostics, data);
    }
    if (type === 'test:coverage') {
      coverage = data;
    }
  }
  yield '\n';
  if (diagnostics.length > 0) {
    for (const diagnostic of diagnostics) {
      const color = (diagnostic.level ? reporterColorMap[diagnostic.level] : undefined) ||
        reporterColorMap['test:diagnostic'];
      yield `${color}${reporterUnicodeSymbolMap['test:diagnostic']}${diagnostic.message}${colors.white}\n`;
    }
    if (coverage && coverage.summary) {
      yield getCoverageReport(
        '',
        coverage.summary as CoverageSummary,
        reporterUnicodeSymbolMap['test:coverage'],
        colors.blue,
        true,
      );
    }
  }
  if (failedTests.length > 0) {
    yield `\n${colors.red}Failed tests:${colors.white}\n\n`;
    for (const test of failedTests) {
      yield formatTestReport('test:fail', test);
    }
  }
}

export default dot;
