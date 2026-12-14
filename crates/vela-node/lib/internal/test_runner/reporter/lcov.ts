// Ported from Node.js v26.12.1, lib/internal/test_runner/reporter/lcov.js
// (MIT: see crates/vela-node/LICENSE).

import { relative } from 'node:path';
import Transform from 'node:internal/streams/transform';

const { ArrayPrototypeSlice, ArrayPrototypeSort } = primordials;

interface LcovCoverageEvent {
  type: string;
  data: {
    summary: {
      workingDirectory: string;
      files: {
        path: string;
        functions: { name?: string; line: number; count: number }[];
        totalFunctionCount: number;
        coveredFunctionCount: number;
        branches: { line: number; count: number }[];
        totalBranchCount: number;
        coveredBranchCount: number;
        lines: { line: number; count: number }[];
        coveredLineCount: number;
        totalLineCount: number;
      }[];
    };
  };
}

class LcovReporter extends Transform {
  constructor(options?: Record<string, unknown>) {
    super({ ...options, writableObjectMode: true });
  }

  _transform(
    event: LcovCoverageEvent,
    _encoding: string,
    callback: (error?: Error | null, data?: string) => void,
  ): void {
    if (event.type !== 'test:coverage') {
      callback(null);
      return;
    }
    let lcov = 'TN:\n';
    const {
      data: {
        summary: { workingDirectory },
      },
    } = event;
    try {
      for (let i = 0; i < event.data.summary.files.length; i++) {
        const file = event.data.summary.files[i];
        lcov += `SF:${relative(workingDirectory, file.path)}\n`;

        let fnda = '';
        for (let j = 0; j < file.functions.length; j++) {
          const func = file.functions[j];
          const name = func.name || `anonymous_${j}`;
          lcov += `FN:${func.line},${name}\n`;
          fnda += `FNDA:${func.count},${name}\n`;
        }
        lcov += fnda;
        lcov += `FNF:${file.totalFunctionCount}\n`;
        lcov += `FNH:${file.coveredFunctionCount}\n`;

        for (let j = 0; j < file.branches.length; j++) {
          lcov += `BRDA:${file.branches[j].line},${j},0,${file.branches[j].count}\n`;
        }
        lcov += `BRF:${file.totalBranchCount}\n`;
        lcov += `BRH:${file.coveredBranchCount}\n`;

        const sortedLines = ArrayPrototypeSort(
          ArrayPrototypeSlice(file.lines),
          (a: { line: number }, b: { line: number }) => a.line - b.line,
        );
        for (let j = 0; j < sortedLines.length; j++) {
          lcov += `DA:${sortedLines[j].line},${sortedLines[j].count}\n`;
        }
        lcov += `LH:${file.coveredLineCount}\n`;
        lcov += `LF:${file.totalLineCount}\n`;
        lcov += 'end_of_record\n';
      }
    } catch (error) {
      callback(error as Error);
      return;
    }
    callback(null, lcov);
  }
}

export default LcovReporter;
