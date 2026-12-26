// Ported from Node.js v26.12.1, lib/internal/test_runner/reporter/rerun.js
// (MIT: see crates/vela-node/LICENSE).

import { writeFileSync } from 'node:fs';
import { relative } from 'node:path';
import type { ReportEventData } from 'node:internal/test_runner/reporter/utils';

const {
  ArrayPrototypeMap,
  ArrayPrototypePush,
  JSONStringify,
  ObjectCreate,
} = primordials;

interface SuiteNode {
  data: ReportEventData;
  parent: SuiteNode | null;
  children: SuiteNode[];
  hasFailedDescendant: boolean;
}

function reportReruns(
  previousRuns: unknown[],
  globalOptions: { cwd: string; rerunFailuresFilePath: string },
) {
  return async function reporter(source: AsyncIterable<{ type: string; data: ReportEventData }>): Promise<void> {
    const obj: Record<string, unknown> = ObjectCreate(null);
    const disambiguator: Record<string, number> = ObjectCreate(null);
    let currentSuite: SuiteNode | null = null;
    const roots: SuiteNode[] = [];

    function getCurrentSuite(): SuiteNode | null {
      return currentSuite;
    }

    function getTestId(data: ReportEventData): string {
      return `${relative(globalOptions.cwd, data.file ?? '')}:${data.line}:${data.column}`;
    }

    function startTest(data: ReportEventData): void {
      const originalSuite = currentSuite;
      currentSuite = {
        data,
        parent: currentSuite,
        children: [],
        hasFailedDescendant: false,
      };
      if (originalSuite?.children) {
        ArrayPrototypePush(originalSuite.children, currentSuite);
      }
      if (!currentSuite.parent) {
        ArrayPrototypePush(roots, currentSuite);
      }
    }

    for await (const { type, data } of source) {
      let currentTest: SuiteNode | null = null;
      if (type === 'test:start') {
        startTest(data);
      } else if (type === 'test:fail' || type === 'test:pass') {
        if (!getCurrentSuite()) {
          startTest({ name: 'root', nesting: 0 });
        }
        const activeSuite = getCurrentSuite()!;
        if (activeSuite.data.name !== data.name || activeSuite.data.nesting !== data.nesting) {
          startTest(data);
        }
        currentTest = getCurrentSuite();
        const afterStart = getCurrentSuite();
        if (afterStart && afterStart.data.nesting === data.nesting) {
          currentSuite = afterStart.parent;
        }
      }

      if ((type === 'test:pass' || type === 'test:fail') && currentTest !== null) {
        const baseIdentifier = getTestId(data);
        let identifier = baseIdentifier;
        if (disambiguator[baseIdentifier] !== undefined) {
          identifier += `:(${disambiguator[baseIdentifier]})`;
          disambiguator[baseIdentifier] += 1;
        } else {
          disambiguator[baseIdentifier] = 1;
        }
        if (type === 'test:fail') {
          for (let t = currentTest.parent; t !== null; t = t.parent) {
            t.hasFailedDescendant = true;
          }
        } else if (!currentTest.hasFailedDescendant) {
          const children = ArrayPrototypeMap(currentTest.children, (child: SuiteNode) => child.data);
          obj[identifier] = {
            __proto__: null,
            name: data.name,
            children,
            passed_on_attempt: data.details?.passed_on_attempt ?? data.details?.attempt,
            duration_ms: data.details?.duration_ms,
          };
        }
      }
    }

    ArrayPrototypePush(previousRuns, obj);
    writeFileSync(globalOptions.rerunFailuresFilePath, JSONStringify(previousRuns, null, 2), 'utf8');
  };
}

export { reportReruns };
