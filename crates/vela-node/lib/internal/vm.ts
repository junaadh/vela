// Ported from Node.js v26.12.1, lib/internal/vm.js (MIT: see crates/vela-node/LICENSE).
// Node's `makeContextifyScript` compiles with the contextify binding. Vela compiles with
// acorn for the syntax check, then runs the source through `node:vm`.

import { Parser } from 'node:internal/deps/acorn/acorn/dist/acorn';
import {
  attachSyntaxDecoration,
  runInContext,
  runInThisContext,
  type RunningScriptOptions,
} from 'node:vm';

/** Acorn's syntax error: a SyntaxError with the position it stopped at. */
interface AcornSyntaxError extends SyntaxError {
  pos?: number;
  raisedAt?: number;
  loc?: { line: number; column: number };
}

/**
 * V8's message for the token acorn calls "Unexpected token" at `pos`: what kind of
 * token it is (`Unexpected identifier 'y'`, `Unexpected number`, `Unexpected end of
 * input`), or the token itself.
 */
function unexpectedToken(code: string, pos: number): string {
  let token: { type: { label: string; keyword?: string }; value?: unknown; start: number; end: number };
  try {
    token = Parser.tokenizer(code.slice(pos), { ecmaVersion: 'latest' }).getToken();
  } catch {
    return 'Invalid or unexpected token';
  }
  const { label, keyword } = token.type;
  if (label === 'eof') return 'Unexpected end of input';
  if (label === 'name') return `Unexpected identifier '${String(token.value)}'`;
  if (label === 'num' || label === 'bigint') return 'Unexpected number';
  if (label === 'string') return 'Unexpected string';
  if (label === '`' || label === 'template') return 'Unexpected template string';
  if (label === 'privateId') return `Unexpected identifier '#${String(token.value)}'`;
  const text = keyword ?? code.slice(pos + token.start, pos + token.end);
  return `Unexpected token '${text}'`;
}

/** A compiled REPL script: syntax-checked, then run in this context or a vm context. */
export class ContextifyScript {
  readonly code: string;
  readonly filename: string;

  constructor(code: string, filename: string) {
    try {
      Parser.parse(code, {
        ecmaVersion: 'latest',
        allowAwaitOutsideFunction: true,
        allowReturnOutsideFunction: false,
      });
    } catch (err) {
      if (err instanceof SyntaxError) {
        const syntax = err as AcornSyntaxError;
        const line = syntax.loc?.line ?? 1;
        const column = syntax.loc?.column ?? 0;
        // `raisedAt` is an offset in the whole script. The caret is drawn on one line.
        let lineStart = 0;
        for (let n = 1; n < line; n++) {
          const next = code.indexOf('\n', lineStart);
          if (next === -1) break;
          lineStart = next + 1;
        }
        const end = typeof syntax.raisedAt === 'number'
          ? Math.max(column + 1, syntax.raisedAt - lineStart)
          : column + 1;
        // Acorn hangs `pos`, `loc`, and `raisedAt` on the error. Node's compiler
        // throws a plain SyntaxError, and the REPL prints that error with inspect.
        // Enumerable extras would stay visible after the source and caret.
        let message = err.message.replace(/ \(\d+:\d+\)$/, '');
        // Acorn says "Unexpected token". Node's message is long enough that the
        // REPL prints `Uncaught:` on its own line, which test-repl.js checks.
        const at = code.slice(lineStart + column, lineStart + column + 8);
        if (message === 'Unexpected token' && at.startsWith('function')) {
          message = 'In strict mode code, functions can only be declared at top level or inside a block.';
        } else if (message === 'Unexpected token' && typeof syntax.pos === 'number') {
          message = unexpectedToken(code, syntax.pos);
        } else if (message.startsWith('Unexpected character') || message === 'Identifier directly after number') {
          // What acorn's tokenizer cannot read, V8's scanner calls so.
          message = 'Invalid or unexpected token';
        }
        // Acorn names its `sourceType` option. Node's script compiler says this instead,
        // and the REPL rewrites that sentence into the dynamic-import hint.
        if (message.includes('sourceType: module')) {
          message = at.startsWith('export')
            ? "Unexpected token 'export'"
            : 'Cannot use import statement outside a module';
        }
        const clean = new SyntaxError(message);
        attachSyntaxDecoration(clean, code, filename, line, column, end);
        throw clean;
      }
      throw err;
    }
    this.code = code;
    this.filename = filename;
  }

  runInThisContext(options?: RunningScriptOptions): unknown {
    return runInThisContext(this.code, { ...options, filename: options?.filename ?? this.filename });
  }

  runInContext(context: Record<string, unknown>, options?: RunningScriptOptions): unknown {
    return runInContext(this.code, context, { ...options, filename: options?.filename ?? this.filename });
  }
}

/** Node's `makeContextifyScript`. Extra arguments are the contextify compile options. */
export function makeContextifyScript(
  code: string,
  filename: string,
  _lineOffset?: number,
  _columnOffset?: number,
  _cachedData?: unknown,
  _produceCachedData?: boolean,
  _parsingContext?: unknown,
  _hostDefinedOptionId?: unknown,
  _importModuleDynamically?: unknown,
): ContextifyScript {
  return new ContextifyScript(String(code), filename === undefined ? 'evalmachine.<anonymous>' : String(filename));
}
