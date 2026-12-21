// Ported from Node.js v26.12.1, lib/internal/repl/highlight.js (MIT: see crates/vela-node/LICENSE).

const {
  FunctionPrototypeBind,
  StringPrototypeSlice,
} = primordials;

import { stylizeWithColor } from 'node:internal/util/inspect';
import { Parser } from 'node:internal/deps/acorn/acorn/dist/acorn';

interface HighlightToken {
  type: { label: string; keyword?: string };
  value?: unknown;
  start: number;
  end: number;
}

interface HighlightParser {
  tokenizer(code: string, options: object): Iterable<HighlightToken>;
}

const parser: HighlightParser = Parser;
const tokenizer = FunctionPrototypeBind(parser.tokenizer, parser);

function tokenStyle(token: HighlightToken): string | undefined {
  const { label, keyword } = token.type;

  if (keyword !== undefined) {
    if (label === 'true' || label === 'false') return 'boolean';
    if (label === 'null') return 'null';
    if (label === 'import' || label === 'export') return 'module';
    return 'special';
  }

  switch (label) {
    case 'name':
      switch (token.value) {
        case 'undefined':
          return 'undefined';
        case 'NaN':
        case 'Infinity':
          return 'number';
        case 'Symbol':
          return 'symbol';
        case 'Date':
          return 'date';
        default:
          return undefined;
      }
    case 'num':
      return 'number';
    case 'bigint':
      return 'bigint';
    case 'string':
    case 'template':
    case '`':
      return 'string';
    case 'regexp':
      return 'regexp';
    default:
      return undefined;
  }
}

export function highlight(code: string): string {
  if (code.length === 0) return code;

  let result = '';
  let offset = 0;
  function write(start: number, end: number, style: string): void {
    result +=
      StringPrototypeSlice(code, offset, start) +
      stylizeWithColor(StringPrototypeSlice(code, start, end), style);
    offset = end;
  }

  try {
    const iterator = tokenizer(code, {
      __proto__: null,
      allowHashBang: true,
      ecmaVersion: 'latest',
      onComment(_block: boolean, _text: string, start: number, end: number) {
        write(start, end, 'undefined');
      },
    });

    for (const token of iterator) {
      const style = tokenStyle(token);
      if (style !== undefined) {
        write(token.start, token.end, style);
      }
    }
  } catch {
    // Acorn throws for unfinished strings, templates, and comments. Tokens and
    // comments reported before that point are still useful while typing.
  }

  return result + StringPrototypeSlice(code, offset);
}
