// Ported from Node.js v26.12.1, lib/internal/test_runner/tag_filter.js
// (MIT: see crates/vela-node/LICENSE).

import { codes } from 'node:internal/errors';
import { emitExperimentalWarning } from 'node:internal/util';
import { validateArray, validateString } from 'node:internal/validators';

const {
  ArrayPrototypePush,
  ObjectFreeze,
  RegExp,
  RegExpPrototypeExec,
  SafeSet,
  StringPrototypeCharCodeAt,
  StringPrototypeSlice,
  StringPrototypeSplit,
  StringPrototypeToLowerCase,
  StringPrototypeTrim,
} = primordials;

const { ERR_INVALID_ARG_VALUE } = codes;

const kCharAmpersand = 0x26;
const kCharBackslash = 0x5C;
const kCharCarriageReturn = 0x0D;
const kCharCaret = 0x5E;
const kCharDollar = 0x24;
const kCharDot = 0x2E;
const kCharExclaim = 0x21;
const kCharFormFeed = 0x0C;
const kCharLBrace = 0x7B;
const kCharLBracket = 0x5B;
const kCharLineFeed = 0x0A;
const kCharLParen = 0x28;
const kCharPipe = 0x7C;
const kCharPlus = 0x2B;
const kCharQuestion = 0x3F;
const kCharRBrace = 0x7D;
const kCharRBracket = 0x5D;
const kCharRParen = 0x29;
const kCharSpace = 0x20;
const kCharStar = 0x2A;
const kCharTab = 0x09;
const kCharVerticalTab = 0x0B;

const kTagForbiddenChars: Set<number> = new SafeSet([
  kCharTab, kCharLineFeed, kCharVerticalTab, kCharFormFeed, kCharCarriageReturn, kCharSpace,
  kCharAmpersand, kCharExclaim, kCharLParen, kCharPipe, kCharRParen, kCharStar,
]);

const kReservedWords: Set<string> = new SafeSet(['and', 'or', 'not']);

const kEmptyTagArray: readonly string[] = ObjectFreeze([]);

function isWhitespace(ch: number): boolean {
  return ch === kCharTab || ch === kCharLineFeed || ch === kCharVerticalTab ||
         ch === kCharFormFeed || ch === kCharCarriageReturn || ch === kCharSpace;
}

function isIdentBreak(ch: number): boolean {
  return isWhitespace(ch) ||
         ch === kCharAmpersand || ch === kCharPipe ||
         ch === kCharExclaim || ch === kCharLParen || ch === kCharRParen;
}

function validateAndCanonicalizeTagValues(tags: unknown, optName: string): readonly string[] {
  validateArray(tags, optName);
  const tagArr = tags as unknown[];

  if (tagArr.length === 0) {
    return kEmptyTagArray;
  }

  emitExperimentalWarning('Test tags');

  const seen: Set<string> = new SafeSet();
  const result: string[] = [];

  for (let i = 0; i < tagArr.length; i++) {
    const tag = tagArr[i];
    const elemName = `${optName}[${i}]`;

    validateString(tag, elemName);
    const tagStr = tag as string;

    if (tagStr.length === 0) {
      throw new ERR_INVALID_ARG_VALUE(elemName, tagStr, 'must not be empty');
    }

    for (let j = 0; j < tagStr.length; j++) {
      const ch = StringPrototypeCharCodeAt(tagStr, j);
      if (kTagForbiddenChars.has(ch)) {
        throw new ERR_INVALID_ARG_VALUE(
          elemName,
          tagStr,
          'contains a forbidden character. Tags must not contain whitespace, ' +
          'operator characters (&, |, !, (, ), *), or be the reserved words ' +
          "'and', 'or', or 'not'",
        );
      }
    }

    const lower = StringPrototypeToLowerCase(tagStr);

    if (kReservedWords.has(lower)) {
      throw new ERR_INVALID_ARG_VALUE(
        elemName,
        tagStr,
        "must not be the reserved word 'and', 'or', or 'not'",
      );
    }

    if (!seen.has(lower)) {
      seen.add(lower);
      ArrayPrototypePush(result, lower);
    }
  }

  return ObjectFreeze(result);
}

const T_AND = 'AND';
const T_OR = 'OR';
const T_NOT = 'NOT';
const T_LPAREN = 'LPAREN';
const T_RPAREN = 'RPAREN';
const T_IDENT = 'IDENT';
const T_EOF = 'EOF';

interface Token {
  type: string;
  pos: number;
  value?: string;
}

function lex(expr: string, name: string): Token[] {
  const tokens: Token[] = [];
  let i = 0;
  const len = expr.length;

  while (i < len) {
    const ch = StringPrototypeCharCodeAt(expr, i);

    if (isWhitespace(ch)) {
      i++;
      continue;
    }

    if (ch === kCharAmpersand) {
      if (i + 1 < len && StringPrototypeCharCodeAt(expr, i + 1) === kCharAmpersand) {
        ArrayPrototypePush(tokens, { __proto__: null, type: T_AND, pos: i });
        i += 2;
      } else {
        throw new ERR_INVALID_ARG_VALUE(
          name, expr,
          `unexpected '&' at position ${i}; use '&&' or 'and'`,
        );
      }
      continue;
    }

    if (ch === kCharPipe) {
      if (i + 1 < len && StringPrototypeCharCodeAt(expr, i + 1) === kCharPipe) {
        ArrayPrototypePush(tokens, { __proto__: null, type: T_OR, pos: i });
        i += 2;
      } else {
        throw new ERR_INVALID_ARG_VALUE(
          name, expr,
          `unexpected '|' at position ${i}; use '||' or 'or'`,
        );
      }
      continue;
    }

    if (ch === kCharExclaim) {
      ArrayPrototypePush(tokens, { __proto__: null, type: T_NOT, pos: i });
      i++;
      continue;
    }

    if (ch === kCharLParen) {
      ArrayPrototypePush(tokens, { __proto__: null, type: T_LPAREN, pos: i });
      i++;
      continue;
    }

    if (ch === kCharRParen) {
      ArrayPrototypePush(tokens, { __proto__: null, type: T_RPAREN, pos: i });
      i++;
      continue;
    }

    const start = i;
    while (i < len && !isIdentBreak(StringPrototypeCharCodeAt(expr, i))) {
      i++;
    }
    const ident = StringPrototypeSlice(expr, start, i);
    const lower = StringPrototypeToLowerCase(ident);

    if (lower === 'and') {
      ArrayPrototypePush(tokens, { __proto__: null, type: T_AND, pos: start });
    } else if (lower === 'or') {
      ArrayPrototypePush(tokens, { __proto__: null, type: T_OR, pos: start });
    } else if (lower === 'not') {
      ArrayPrototypePush(tokens, { __proto__: null, type: T_NOT, pos: start });
    } else {
      ArrayPrototypePush(tokens, { __proto__: null, type: T_IDENT, value: ident, pos: start });
    }
  }

  ArrayPrototypePush(tokens, { __proto__: null, type: T_EOF, pos: len });
  return tokens;
}

function escapeForRegExp(str: string): string {
  let result = '';
  for (let i = 0; i < str.length; i++) {
    const ch = StringPrototypeCharCodeAt(str, i);
    if (
      ch === kCharLBracket || ch === kCharRBracket ||
      ch === kCharLParen || ch === kCharRParen ||
      ch === kCharLBrace || ch === kCharRBrace ||
      ch === kCharCaret || ch === kCharDollar ||
      ch === kCharDot || ch === kCharPlus ||
      ch === kCharQuestion || ch === kCharBackslash ||
      ch === kCharPipe
    ) {
      result += '\\';
    }
    result += StringPrototypeSlice(str, i, i + 1);
  }
  return result;
}

function buildWildcardRegex(ident: string): RegExp {
  const parts = StringPrototypeSplit(StringPrototypeToLowerCase(ident), '*');
  let pattern = '^';
  for (let i = 0; i < parts.length; i++) {
    if (i > 0) {
      pattern += '.*';
    }
    pattern += escapeForRegExp(parts[i]);
  }
  pattern += '$';
  return new RegExp(pattern);
}

export type TagFilterAst =
  | { type: 'or'; left: TagFilterAst; right: TagFilterAst }
  | { type: 'and'; left: TagFilterAst; right: TagFilterAst }
  | { type: 'not'; operand: TagFilterAst }
  | { type: 'tag'; value: string }
  | { type: 'wildcard'; re: RegExp };

function makeTagNode(ident: string): TagFilterAst {
  for (let i = 0; i < ident.length; i++) {
    if (StringPrototypeCharCodeAt(ident, i) === kCharStar) {
      return { __proto__: null, type: 'wildcard', re: buildWildcardRegex(ident) } as TagFilterAst;
    }
  }
  return { __proto__: null, type: 'tag', value: StringPrototypeToLowerCase(ident) } as TagFilterAst;
}

function parseTagFilterExpression(expr: string, name: string): TagFilterAst {
  validateString(expr, name);

  if (StringPrototypeTrim(expr).length === 0) {
    throw new ERR_INVALID_ARG_VALUE(name, expr, 'must not be empty');
  }

  const tokens = lex(expr, name);
  let pos = 0;

  function peek(): Token {
    return tokens[pos];
  }

  function consume(): Token {
    return tokens[pos++];
  }

  function parseExpr(): TagFilterAst {
    return parseOr();
  }

  function parseOr(): TagFilterAst {
    let left = parseAnd();
    while (peek().type === T_OR) {
      consume();
      const right = parseAnd();
      left = { __proto__: null, type: 'or', left, right } as TagFilterAst;
    }
    return left;
  }

  function parseAnd(): TagFilterAst {
    let left = parseNot();
    while (peek().type === T_AND) {
      consume();
      const right = parseNot();
      left = { __proto__: null, type: 'and', left, right } as TagFilterAst;
    }
    return left;
  }

  function parseNot(): TagFilterAst {
    if (peek().type === T_NOT) {
      const { pos: notPos } = consume();
      if (peek().type === T_EOF) {
        throw new ERR_INVALID_ARG_VALUE(
          name, expr,
          `expected operand after 'not' at position ${notPos}`,
        );
      }
      const operand = parseNot();
      return { __proto__: null, type: 'not', operand } as TagFilterAst;
    }

    if (peek().type === T_LPAREN) {
      const { pos: lPos } = consume();
      if (peek().type === T_EOF) {
        throw new ERR_INVALID_ARG_VALUE(
          name, expr,
          `unmatched '(' at position ${lPos}`,
        );
      }
      const inner = parseExpr();
      if (peek().type !== T_RPAREN) {
        throw new ERR_INVALID_ARG_VALUE(
          name, expr,
          `expected ')' at position ${peek().pos}`,
        );
      }
      consume();
      return inner;
    }

    if (peek().type === T_IDENT) {
      const { value } = consume();
      return makeTagNode(value ?? '');
    }

    const tok = peek();
    throw new ERR_INVALID_ARG_VALUE(
      name, expr,
      `unexpected token '${tok.type}' at position ${tok.pos}`,
    );
  }

  const ast = parseExpr();

  if (peek().type !== T_EOF) {
    const tok = peek();
    throw new ERR_INVALID_ARG_VALUE(
      name, expr,
      `unexpected token at position ${tok.pos}`,
    );
  }

  return ast;
}

function evaluateTagFilter(ast: TagFilterAst, tags: Set<string>): boolean {
  if (ast.type === 'or') {
    return evaluateTagFilter(ast.left, tags) || evaluateTagFilter(ast.right, tags);
  }

  if (ast.type === 'and') {
    return evaluateTagFilter(ast.left, tags) && evaluateTagFilter(ast.right, tags);
  }

  if (ast.type === 'not') {
    return !evaluateTagFilter(ast.operand, tags);
  }

  if (ast.type === 'tag') {
    return tags.has(ast.value);
  }

  let matched = false;
  tags.forEach((tag) => {
    if (!matched && RegExpPrototypeExec(ast.re, tag) !== null) {
      matched = true;
    }
  });
  return matched;
}

function evaluateTagFilters(asts: readonly TagFilterAst[], tags: Set<string>): boolean {
  for (let i = 0; i < asts.length; i++) {
    if (!evaluateTagFilter(asts[i], tags)) {
      return false;
    }
  }
  return true;
}

export default {
  evaluateTagFilters,
  kEmptyTagArray,
  parseTagFilterExpression,
  validateAndCanonicalizeTagValues,
};
export {
  evaluateTagFilters,
  kEmptyTagArray,
  parseTagFilterExpression,
  validateAndCanonicalizeTagValues,
};
