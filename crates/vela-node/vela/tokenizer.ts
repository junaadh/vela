// What Node's error_source.js takes from acorn's tokenizer (deps/acorn, MIT), which Node
// loads lazily: a line of JavaScript, possibly incomplete, as tokens with acorn's labels.
// Vela's own code: the token kinds that file looks at (names, strings, numbers,
// punctuators, keywords), with acorn's labels and acorn's error for what it cannot read.

const {
  ArrayPrototypeIncludes,
  ArrayPrototypePush,
  RegExpPrototypeExec,
  StringPrototypeCharAt,
  StringPrototypeIndexOf,
  StringPrototypeSlice,
  StringPrototypeStartsWith,
  SyntaxError,
} = primordials;

/** A token as acorn's tokenizer gives it (`token.type.label`, `token.start`, `token.end`). */
interface SourceToken {
  /**
   * acorn's label: 'name' for an identifier (contextual keywords such as `of` too),
   * 'string', 'num' (BigInts too), 'regexp', 'template', 'privateId', a reserved word itself
   * ('true', 'this', 'typeof', ...), a punctuator itself ('.', '?.', '[', ']', '(', ')', ';').
   */
  readonly label: string;
  /** UTF-16 offsets into the code. */
  readonly start: number;
  readonly end: number;
}

/** The tokens up to the first that cannot be read, and the SyntaxError acorn throws there. */
interface SourceTokens {
  readonly tokens: readonly SourceToken[];
  readonly error: SyntaxError | undefined;
}

const keywords = [
  'break', 'case', 'catch', 'class', 'const', 'continue', 'debugger', 'default', 'delete',
  'do', 'else', 'export', 'extends', 'false', 'finally', 'for', 'function', 'if', 'import',
  'in', 'instanceof', 'new', 'null', 'return', 'super', 'switch', 'this', 'throw', 'true',
  'try', 'typeof', 'var', 'void', 'while', 'with',
];

// Longest first, so that `>>>=` is not read as `>>` and `>=`.
const punctuators = [
  '>>>=', '...', '===', '!==', '**=', '<<=', '>>=', '>>>', '&&=', '||=', '??=',
  '=>', '==', '!=', '<=', '>=', '&&', '||', '??', '?.', '++', '--', '+=', '-=', '*=', '/=',
  '%=', '&=', '|=', '^=', '<<', '>>', '**',
  '{', '}', '(', ')', '[', ']', ';', ',', '<', '>', '+', '-', '*', '/', '%', '&', '|', '^',
  '!', '~', '?', ':', '=', '.', '@', '#',
];

const identifierStart = /^[\p{ID_Start}$_\\]/u;
const identifierPart = /^[\p{ID_Continue}$\u{200c}\u{200d}\\]+/u;
const numberLiteral = /^(?:0[xX][\da-fA-F_]+|0[oO][0-7_]+|0[bB][01_]+|(?:\d[\d_]*\.?[\d_]*|\.\d[\d_]*)(?:[eE][+-]?\d+)?)n?/;
const whitespace = /^[\s\xa0\u{feff}]+/u;

/** Where acorn says a position is: `(line:column)`, both from the code's start. */
function syntaxError(message: string, code: string, at: number): SyntaxError {
  let line = 1;
  let column = 0;
  for (let i = 0; i < at; i++) {
    if (StringPrototypeCharAt(code, i) === '\n') {
      line++;
      column = 0;
    } else {
      column++;
    }
  }
  return new SyntaxError(`${message} (${line}:${column})`);
}

// Whether a `/` after `previous` starts a regular expression, not a division.
function regexpAllowed(previous: SourceToken | undefined): boolean {
  if (previous === undefined) return true;
  const { label } = previous;
  return !(label === 'name' || label === 'num' || label === 'string' || label === 'regexp' ||
    label === 'template' || label === ')' || label === ']' || label === '}' ||
    label === 'this' || label === 'super' || label === 'true' || label === 'false' ||
    label === 'null');
}

function tokenize(code: string): SourceTokens {
  const tokens: SourceToken[] = [];
  let at = 0;
  const push = (label: string, start: number, end: number): void => {
    ArrayPrototypePush(tokens, { label, start, end });
    at = end;
  };
  while (at < code.length) {
    const rest = StringPrototypeSlice(code, at);
    const space = RegExpPrototypeExec(whitespace, rest);
    if (space !== null) {
      at += space[0].length;
      continue;
    }
    if (StringPrototypeStartsWith(rest, '//')) break;
    if (StringPrototypeStartsWith(rest, '/*')) {
      const close = StringPrototypeIndexOf(code, '*/', at + 2);
      if (close < 0) {
        return { tokens, error: syntaxError('Unterminated comment', code, at) };
      }
      at = close + 2;
      continue;
    }
    const char = StringPrototypeCharAt(code, at);
    if (char === '"' || char === "'") {
      let end = at + 1;
      while (end < code.length && StringPrototypeCharAt(code, end) !== char) {
        if (StringPrototypeCharAt(code, end) === '\\') end++;
        if (StringPrototypeCharAt(code, end) === '\n') end = code.length;
        end++;
      }
      if (end >= code.length) {
        return { tokens, error: syntaxError('Unterminated string constant', code, at) };
      }
      push('string', at, end + 1);
      continue;
    }
    if (char === '`') {
      // acorn gives a backquote, the text as 'template', and a backquote again.
      let end = at + 1;
      while (end < code.length && StringPrototypeCharAt(code, end) !== '`') {
        if (StringPrototypeCharAt(code, end) === '\\') end++;
        end++;
      }
      if (end >= code.length) {
        return { tokens, error: syntaxError('Unterminated template', code, at) };
      }
      push('`', at, at + 1);
      push('template', at + 1, end);
      push('`', end, end + 1);
      continue;
    }
    const number = RegExpPrototypeExec(numberLiteral, rest);
    if (number !== null && number[0].length > 0 && number[0] !== '.') {
      push('num', at, at + number[0].length);
      continue;
    }
    if (char === '#' && RegExpPrototypeExec(identifierStart, StringPrototypeSlice(code, at + 1)) !== null) {
      const part = RegExpPrototypeExec(identifierPart, StringPrototypeSlice(code, at + 1));
      push('privateId', at, at + 1 + (part === null ? 0 : part[0].length));
      continue;
    }
    if (RegExpPrototypeExec(identifierStart, rest) !== null) {
      const part = RegExpPrototypeExec(identifierPart, rest);
      const end = at + (part === null ? 1 : part[0].length);
      const word = StringPrototypeSlice(code, at, end);
      push(ArrayPrototypeIncludes(keywords, word) ? word : 'name', at, end);
      continue;
    }
    if (char === '/' && regexpAllowed(tokens[tokens.length - 1])) {
      let end = at + 1;
      let inClass = false;
      while (end < code.length) {
        const c = StringPrototypeCharAt(code, end);
        if (c === '\\') {
          end += 2;
          continue;
        }
        if (c === '\n') break;
        if (c === '[') inClass = true;
        else if (c === ']') inClass = false;
        else if (c === '/' && !inClass) break;
        end++;
      }
      if (end >= code.length || StringPrototypeCharAt(code, end) !== '/') {
        return { tokens, error: syntaxError('Unterminated regular expression', code, at) };
      }
      end++;
      const flags = RegExpPrototypeExec(identifierPart, StringPrototypeSlice(code, end));
      push('regexp', at, end + (flags === null ? 0 : flags[0].length));
      continue;
    }
    let matched = false;
    for (let i = 0; i < punctuators.length; i++) {
      const punctuator = punctuators[i];
      if (StringPrototypeStartsWith(rest, punctuator)) {
        // acorn reads `?.` before a digit as `?` then a number.
        if (punctuator === '?.' && RegExpPrototypeExec(/^\d/, StringPrototypeSlice(code, at + 2)) !== null) {
          continue;
        }
        push(punctuator, at, at + punctuator.length);
        matched = true;
        break;
      }
    }
    if (!matched) {
      return { tokens, error: syntaxError(`Unexpected character '${char}'`, code, at) };
    }
  }
  return { tokens, error: undefined };
}

export { tokenize };
export type { SourceToken, SourceTokens };
