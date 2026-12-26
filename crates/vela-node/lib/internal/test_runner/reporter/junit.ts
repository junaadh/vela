// Ported from Node.js v26.12.1, lib/internal/test_runner/reporter/junit.js
// (MIT: see crates/vela-node/LICENSE).

import { hostname } from 'node:os';
import { inspectWithNoCustomRetry } from 'node:internal/errors';
import type { ReportEventData } from 'node:internal/test_runner/reporter/utils';

const {
  ArrayPrototypeFilter,
  ArrayPrototypeJoin,
  ArrayPrototypeMap,
  ArrayPrototypePush,
  ArrayPrototypeSome,
  Date,
  DateNow,
  DatePrototypeToISOString,
  NumberPrototypeToFixed,
  ObjectEntries,
  RegExpPrototypeSymbolReplace,
  String,
  StringPrototypeRepeat,
  Boolean,
} = primordials;

const inspectOptions = { __proto__: null, colors: false, breakLength: Infinity };
const HOSTNAME = hostname();

function escapeAttribute(s = ''): string {
  return RegExpPrototypeSymbolReplace(/"/g, RegExpPrototypeSymbolReplace(/\n/g, escapeContent(s), '&#10;'), '&quot;');
}

function escapeContent(s = ''): string {
  return RegExpPrototypeSymbolReplace(/</g, RegExpPrototypeSymbolReplace(/(&)(?!#\d{1,7};)/g, s, '&amp;'), '&lt;');
}

function escapeComment(s = ''): string {
  return RegExpPrototypeSymbolReplace(/--/g, s, '&#45;&#45;');
}

interface XmlNode {
  tag?: string;
  attrs?: Record<string, unknown>;
  nesting: number;
  parent?: XmlNode | null;
  children?: (XmlNode | string)[];
  comment?: string;
  failures?: number;
}

function treeToXML(tree: XmlNode | string): string {
  if (typeof tree === 'string') {
    return `${escapeContent(tree)}\n`;
  }
  const { tag, attrs, nesting, children, comment } = tree;
  const indent = StringPrototypeRepeat('\t', nesting + 1);
  if (comment != null) {
    return `${indent}<!-- ${escapeComment(comment)} -->\n`;
  }
  const attrsString = ArrayPrototypeJoin(
    ArrayPrototypeMap(
      ObjectEntries(attrs ?? {}),
      ({ 0: key, 1: value }: [string, unknown]) => `${key}="${escapeAttribute(String(value))}"`,
    ),
    ' ',
  );
  if (!children?.length) {
    return `${indent}<${tag} ${attrsString}/>\n`;
  }
  const childrenString = ArrayPrototypeJoin(ArrayPrototypeMap(children, treeToXML), '');
  return `${indent}<${tag} ${attrsString}>\n${childrenString}${indent}</${tag}>\n`;
}

function isFailure(node: XmlNode | string): boolean {
  if (typeof node === 'string') return false;
  return Boolean(
    (node.children && ArrayPrototypeSome(node.children, (c: XmlNode | string) => typeof c !== 'string' && c.tag === 'failure')) ||
    node.attrs?.failures,
  );
}

function isSkipped(node: XmlNode | string): boolean {
  if (typeof node === 'string') return false;
  return Boolean(
    (node.children && ArrayPrototypeSome(node.children, (c: XmlNode | string) => typeof c !== 'string' && c.tag === 'skipped')) ||
    node.attrs?.skipped,
  );
}

async function* junitReporter(
  source: AsyncIterable<{ type: string; data: ReportEventData }>,
): AsyncGenerator<string, void, unknown> {
  yield '<?xml version="1.0" encoding="utf-8"?>\n';
  yield '<testsuites>\n';
  let currentSuite: XmlNode | null = null;
  const roots: XmlNode[] = [];

  function startTest(event: { data: ReportEventData }): void {
    const originalSuite = currentSuite;
    currentSuite = {
      attrs: { name: event.data.name },
      nesting: event.data.nesting ?? 0,
      parent: currentSuite,
      children: [],
    };
    if (originalSuite?.children) {
      ArrayPrototypePush(originalSuite.children, currentSuite);
    }
    if (!currentSuite.parent) {
      ArrayPrototypePush(roots, currentSuite);
    }
  }

  for await (const event of source) {
    switch (event.type) {
      case 'test:start': {
        startTest(event);
        break;
      }
      case 'test:pass':
      case 'test:fail': {
        if (!currentSuite) {
          startTest({ data: { name: 'root', nesting: 0 } });
        }
        if (currentSuite!.attrs!.name !== event.data.name ||
          currentSuite!.nesting !== (event.data.nesting ?? 0)) {
          startTest(event);
        }
        const currentTest = currentSuite!;
        if (currentSuite!.nesting === (event.data.nesting ?? 0)) {
          currentSuite = currentSuite!.parent ?? null;
        }
        const durationMs = event.data.details?.duration_ms ?? 0;
        currentTest.attrs!.time = NumberPrototypeToFixed(durationMs / 1000, 6);
        const nonCommentChildren = ArrayPrototypeFilter(
          currentTest.children ?? [],
          (c: XmlNode | string) => typeof c === 'string' || c.comment == null,
        );
        if (nonCommentChildren.length > 0) {
          currentTest.tag = 'testsuite';
          currentTest.attrs!.disabled = 0;
          currentTest.attrs!.errors = 0;
          currentTest.attrs!.tests = nonCommentChildren.length;
          currentTest.attrs!.failures = ArrayPrototypeFilter(currentTest.children ?? [], isFailure).length;
          currentTest.attrs!.skipped = ArrayPrototypeFilter(currentTest.children ?? [], isSkipped).length;
          currentTest.attrs!.timestamp =
            DatePrototypeToISOString(new Date(DateNow() - durationMs));
          currentTest.attrs!.hostname = HOSTNAME;
        } else {
          currentTest.tag = 'testcase';
          currentTest.attrs!.classname = event.data.classname ?? 'test';
          if (event.data.file) {
            currentTest.attrs!.file = event.data.file;
          }
          if (event.data.skip) {
            ArrayPrototypePush(currentTest.children!, {
              nesting: (event.data.nesting ?? 0) + 1,
              tag: 'skipped',
              attrs: { type: 'skipped', message: event.data.skip },
            });
          }
          if (event.data.todo) {
            ArrayPrototypePush(currentTest.children!, {
              nesting: (event.data.nesting ?? 0) + 1,
              tag: 'skipped',
              attrs: { type: 'todo', message: event.data.todo },
            });
          }
          if (event.type === 'test:fail') {
            const error = event.data.details?.error as { failureType?: unknown; code?: unknown; message?: string } | undefined;
            ArrayPrototypePush(currentTest.children!, {
              nesting: (event.data.nesting ?? 0) + 1,
              tag: 'failure',
              attrs: {
                type: error?.failureType || error?.code,
                message: typeof error?.message === 'string' ? error.message.trim() : '',
              },
              children: [inspectWithNoCustomRetry(error, inspectOptions)],
            });
            currentTest.failures = 1;
            currentTest.attrs!.failure = error?.message ?? '';
          }
        }
        break;
      }
      case 'test:diagnostic':
      case 'test:log': {
        const parent = currentSuite?.children ?? roots;
        ArrayPrototypePush(parent, {
          nesting: event.data.nesting ?? 0,
          comment: event.data.message,
        });
        break;
      }
      default:
        break;
    }
  }
  for (const suite of roots) {
    yield treeToXML(suite);
  }
  yield '</testsuites>\n';
}

export default junitReporter;
