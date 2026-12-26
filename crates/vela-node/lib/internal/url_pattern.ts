// URLPattern, following the WHATWG URL Pattern standard's algorithms. Node implements
// the same API in ada; where Node differs from the standard (the members it reads and
// its error messages, those of src/node_url_pattern.cc) this follows Node.
// Canonicalization goes through the URL parser in internal/url.

import { URL } from 'node:internal/url';
import { addUncloneable } from 'node:internal/uncloneable';

const {
  ArrayPrototypePush,
  ObjectDefineProperty,
  ReflectDeleteProperty,
  ReflectGet,
  RegExp,
  RegExpPrototypeExec,
  SafeMap,
  SafeSet,
  SafeWeakMap,
  String,
  StringPrototypeCharCodeAt,
  StringPrototypeCodePointAt,
  StringPrototypeIndexOf,
  StringPrototypeLastIndexOf,
  StringPrototypeSlice,
  StringPrototypeStartsWith,
  StringPrototypeToLowerCase,
  StringPrototypeToWellFormed,
  SymbolToStringTag,
  TypeError,
} = primordials;

type ComponentName = 'protocol' | 'username' | 'password' | 'hostname' | 'port' | 'pathname' | 'search' | 'hash';
type Modifier = '' | '?' | '+' | '*';
type TokenKind = 'char' | 'escape' | 'name' | 'regexp' | 'open' | 'close' | 'asterisk' | 'modifier' | 'end' | 'invalid';

interface Token {
  kind: TokenKind;
  value: string;
  index: number;
}

interface Part {
  type: 'fixed' | 'regexp' | 'segment' | 'wildcard';
  value: string;
  modifier: Modifier;
  name: string;
  prefix: string;
  suffix: string;
}

interface Options {
  delimiter: string;
  prefix: string;
}

type Encode = (value: string) => string;

interface Compiled {
  pattern: string;
  regexp: RegExp;
  names: string[];
  hasRegExp: boolean;
}

type PatternState = Record<ComponentName, Compiled>;
type Components = Record<ComponentName, string>;
type Init = Partial<Record<ComponentName | 'baseURL', string>>;

const COMPONENTS: ComponentName[] = [
  'protocol', 'username', 'password', 'hostname', 'port', 'pathname', 'search', 'hash',
];
const INIT_KEYS: (keyof Init)[] = [
  'baseURL', 'hash', 'hostname', 'password', 'pathname', 'port', 'protocol', 'search', 'username',
];
const SPECIAL_SCHEMES = ['ftp', 'file', 'http', 'https', 'ws', 'wss'];
const SPECIAL_PORTS = new SafeMap<string, string>([
  ['ftp', '21'], ['file', ''], ['http', '80'], ['https', '443'], ['ws', '80'], ['wss', '443'],
]);
const DEFAULT_OPTIONS: Options = { delimiter: '', prefix: '' };
const HOSTNAME_OPTIONS: Options = { delimiter: '.', prefix: '' };
const PATHNAME_OPTIONS: Options = { delimiter: '/', prefix: '/' };
const states = new SafeWeakMap<object, PatternState>();
// A reference with a scheme of its own, and one with no path.
const SCHEME = /^[\x00-\x20]*[a-zA-Z][a-zA-Z0-9+.-]*:/;
const NO_PATH = /^[\x00-\x20]*([?#]|$)/;
const nameStart = new RegExp('^[$_\\p{ID_Start}]$', 'u');
const namePart = new RegExp('^[$_\\u{200C}\\u{200D}\\p{ID_Continue}]$', 'u');

function codedError(message: string, code: string): TypeError {
  const error = new TypeError(message) as TypeError & { code: string };
  error.code = code;
  return error;
}

function failConstruct(): never {
  throw codedError('Failed to construct URLPattern', 'ERR_INVALID_URL_PATTERN');
}

function failType(message: string): never {
  throw codedError(message, 'ERR_INVALID_ARG_TYPE');
}

function failOp(message: string): never {
  throw codedError(message, 'ERR_OPERATION_FAILED');
}

function illegal(): never {
  throw new TypeError('Illegal invocation');
}

function isObject(value: unknown): value is object {
  return typeof value === 'object' && value !== null;
}

function toUSV(value: string): string {
  return StringPrototypeToWellFormed(value);
}

function codeAt(text: string, index: number): number {
  return StringPrototypeCharCodeAt(text, index);
}

function charAt(text: string, index: number): string {
  return StringPrototypeSlice(text, index, index + 1);
}

function contains(set: string, ch: string): boolean {
  return ch !== '' && StringPrototypeIndexOf(set, ch) !== -1;
}

function isDigit(code: number): boolean {
  return code >= 48 && code <= 57;
}

/** The code point at `index`, as a string: empty past the end. */
function pointAt(text: string, index: number): string {
  const point = StringPrototypeCodePointAt(text, index);
  if (point === undefined) return '';
  return StringPrototypeSlice(text, index, index + (point > 0xffff ? 2 : 1));
}

function isNameChar(ch: string, first: boolean): boolean {
  return ch !== '' && RegExpPrototypeExec(first ? nameStart : namePart, ch) !== null;
}

/**
 * The tokens of a pattern. `lenient` (a constructor string, split before its parts
 * are parsed) keeps what is wrong as `invalid` tokens instead of failing.
 */
function tokenize(input: string, lenient: boolean): Token[] {
  const tokens: Token[] = [];
  let index = 0;
  const push = (kind: TokenKind, value: string, next: number): void => {
    ArrayPrototypePush(tokens, { kind, value, index });
    index = next;
  };
  const invalid = (next: number): void => {
    if (!lenient) failConstruct();
    push('invalid', StringPrototypeSlice(input, index, next), next);
  };
  while (index < input.length) {
    const ch = pointAt(input, index);
    const after = index + ch.length;
    if (ch === '*') push('asterisk', ch, after);
    else if (ch === '+' || ch === '?') push('modifier', ch, after);
    else if (ch === '\\') {
      if (after >= input.length) invalid(after);
      else {
        const escaped = pointAt(input, after);
        push('escape', escaped, after + escaped.length);
      }
    } else if (ch === '{') push('open', ch, after);
    else if (ch === '}') push('close', ch, after);
    else if (ch === ':') {
      let end = after;
      for (;;) {
        const next = pointAt(input, end);
        if (!isNameChar(next, end === after)) break;
        end += next.length;
      }
      if (end === after) invalid(after);
      else push('name', StringPrototypeSlice(input, after, end), end);
    } else if (ch === '(') {
      let depth = 1;
      let end = after;
      let bad = false;
      while (end < input.length) {
        const code = codeAt(input, end);
        if (code > 127 || (end === after && code === 63)) {
          bad = true;
          break;
        }
        if (code === 92) {
          if (end + 1 >= input.length || codeAt(input, end + 1) > 127) {
            bad = true;
            break;
          }
          end += 2;
          continue;
        }
        if (code === 41) {
          depth--;
          if (depth === 0) {
            end++;
            break;
          }
        } else if (code === 40) {
          depth++;
          // Only a group that does not capture may be nested.
          if (charAt(input, end + 1) !== '?') {
            bad = true;
            break;
          }
        }
        end++;
      }
      if (bad || depth !== 0 || end - after < 2) invalid(after);
      else push('regexp', StringPrototypeSlice(input, after, end - 1), end);
    } else push('char', ch, after);
  }
  push('end', '', index);
  return tokens;
}

function escapeWith(set: string, text: string): string {
  let out = '';
  for (let i = 0; i < text.length; i++) {
    const ch = charAt(text, i);
    out += contains(set, ch) ? `\\${ch}` : ch;
  }
  return out;
}

function escapeRegexp(text: string): string {
  return escapeWith('.+*?^${}()[]|/\\', text);
}

function escapePattern(text: string): string {
  return escapeWith('+*?:{}()\\', text);
}

function segmentWildcard(options: Options): string {
  return `[^${escapeRegexp(options.delimiter)}]+?`;
}

function parsePattern(input: string, options: Options, encode: Encode): Part[] {
  const tokens = tokenize(input, false);
  const segment = segmentWildcard(options);
  const parts: Part[] = [];
  const names = new SafeSet<string>();
  let pending = '';
  let index = 0;
  let numeric = 0;

  const consume = (kind: TokenKind): Token | null => (tokens[index].kind === kind ? tokens[index++] : null);
  const consumeModifier = (): Modifier => {
    const token = consume('modifier') ?? consume('asterisk');
    return token === null ? '' : token.value as Modifier;
  };
  const consumeMatcher = (name: Token | null): Token | null =>
    consume('regexp') ?? (name === null ? consume('asterisk') : null);
  const consumeText = (): string => {
    let text = '';
    for (;;) {
      const token = consume('char') ?? consume('escape');
      if (token === null) return text;
      text += token.value;
    }
  };
  const fixed = (value: string, modifier: Modifier): void => {
    ArrayPrototypePush(parts, { type: 'fixed', value: encode(value), modifier, name: '', prefix: '', suffix: '' });
  };
  const flush = (): void => {
    if (pending === '') return;
    const value = pending;
    pending = '';
    fixed(value, '');
  };
  const add = (prefix: string, name: Token | null, matcher: Token | null, suffix: string, modifier: Modifier): void => {
    if (name === null && matcher === null && modifier === '') {
      pending += prefix;
      return;
    }
    flush();
    if (name === null && matcher === null) {
      if (prefix !== '') fixed(prefix, modifier);
      return;
    }
    let value = matcher === null ? segment : matcher.kind === 'asterisk' ? '.*' : matcher.value;
    let type: Part['type'] = 'regexp';
    if (value === segment) type = 'segment';
    else if (value === '.*') type = 'wildcard';
    if (type !== 'regexp') value = '';
    const key = name === null ? String(numeric++) : name.value;
    if (names.has(key)) failConstruct();
    names.add(key);
    ArrayPrototypePush(parts, { type, value, modifier, name: key, prefix: encode(prefix), suffix: encode(suffix) });
  };

  while (index < tokens.length) {
    const char = consume('char');
    let name = consume('name');
    let matcher = consumeMatcher(name);
    if (name !== null || matcher !== null) {
      let prefix = char === null ? '' : char.value;
      if (prefix !== '' && prefix !== options.prefix) {
        pending += prefix;
        prefix = '';
      }
      flush();
      add(prefix, name, matcher, '', consumeModifier());
      continue;
    }
    const literal = char ?? consume('escape');
    if (literal !== null) {
      pending += literal.value;
      continue;
    }
    if (consume('open') !== null) {
      const prefix = consumeText();
      name = consume('name');
      matcher = consumeMatcher(name);
      const suffix = consumeText();
      if (consume('close') === null) failConstruct();
      add(prefix, name, matcher, suffix, consumeModifier());
      continue;
    }
    flush();
    if (consume('end') === null) failConstruct();
  }
  return parts;
}

function regexpSource(parts: Part[], options: Options): string {
  let source = '^';
  for (let i = 0; i < parts.length; i++) {
    const part = parts[i];
    const modifier = part.modifier;
    if (part.type === 'fixed') {
      source += modifier === '' ? escapeRegexp(part.value) : `(?:${escapeRegexp(part.value)})${modifier}`;
      continue;
    }
    const body = part.type === 'segment' ? segmentWildcard(options) : part.type === 'wildcard' ? '.*' : part.value;
    const once = modifier === '' || modifier === '?';
    if (part.prefix === '' && part.suffix === '') {
      source += once ? `(${body})${modifier}` : `((?:${body})${modifier})`;
      continue;
    }
    const prefix = escapeRegexp(part.prefix);
    const suffix = escapeRegexp(part.suffix);
    if (once) {
      source += `(?:${prefix}(${body})${suffix})${modifier}`;
      continue;
    }
    source += `(?:${prefix}((?:${body})(?:${suffix}${prefix}(?:${body}))*)${suffix})`;
    if (modifier === '*') source += '?';
  }
  return `${source}$`;
}

function patternString(parts: Part[], options: Options): string {
  let out = '';
  for (let i = 0; i < parts.length; i++) {
    const part = parts[i];
    if (part.type === 'fixed') {
      out += part.modifier === '' ? escapePattern(part.value) : `{${escapePattern(part.value)}}${part.modifier}`;
      continue;
    }
    const previous = i > 0 ? parts[i - 1] : null;
    const next = i + 1 < parts.length ? parts[i + 1] : null;
    const named = !isDigit(codeAt(part.name, 0));
    let grouped = part.suffix !== '' || (part.prefix !== '' && part.prefix !== options.prefix);
    if (!grouped && named && part.type === 'segment' && part.modifier === '' &&
        next !== null && next.prefix === '' && next.suffix === '') {
      grouped = next.type === 'fixed'
        ? isNameChar(pointAt(next.value, 0), false)
        : isDigit(codeAt(next.name, 0));
    }
    if (!grouped && part.prefix === '' && previous !== null && previous.type === 'fixed' &&
        options.prefix !== '' && charAt(previous.value, previous.value.length - 1) === options.prefix) {
      grouped = true;
    }
    if (grouped) out += '{';
    out += escapePattern(part.prefix);
    if (named) out += `:${part.name}`;
    if (part.type === 'regexp') out += `(${part.value})`;
    else if (part.type === 'segment') {
      if (!named) out += `(${segmentWildcard(options)})`;
    } else {
      const bare = !named && (previous === null || previous.type === 'fixed' || previous.modifier !== '' ||
        grouped || part.prefix !== '');
      out += bare ? '*' : '(.*)';
    }
    if (part.type === 'segment' && named && part.suffix !== '' && isNameChar(pointAt(part.suffix, 0), false)) {
      out += '\\';
    }
    out += escapePattern(part.suffix);
    if (grouped) out += '}';
    out += part.modifier;
  }
  return out;
}

function compileComponent(input: string, encode: Encode, options: Options, ignoreCase: boolean): Compiled {
  const parts = parsePattern(input, options, encode);
  const names: string[] = [];
  let hasRegExp = false;
  for (let i = 0; i < parts.length; i++) {
    if (parts[i].type === 'fixed') continue;
    ArrayPrototypePush(names, parts[i].name);
    if (parts[i].type === 'regexp') hasRegExp = true;
  }
  let regexp: RegExp;
  try {
    regexp = new RegExp(regexpSource(parts, options), ignoreCase ? 'vi' : 'v');
  } catch {
    failConstruct();
  }
  return { pattern: patternString(parts, options), regexp, names, hasRegExp };
}

function parseURL(input: string, base?: string): URL {
  try {
    return base === undefined ? new URL(input) : new URL(input, base);
  } catch {
    failConstruct();
  }
}

/** `text` without the one character `mark` that may start it. */
function without(text: string, mark: string): string {
  return StringPrototypeStartsWith(text, mark) ? StringPrototypeSlice(text, 1) : text;
}

function withoutColon(text: string): string {
  return charAt(text, text.length - 1) === ':' ? StringPrototypeSlice(text, 0, text.length - 1) : text;
}

const canonProtocol: Encode = (value) =>
  value === '' ? '' : withoutColon(parseURL(`${value}://dummy.invalid`).protocol);

const canonUsername: Encode = (value) => {
  if (value === '') return '';
  const url = parseURL('https://dummy.invalid');
  url.username = value;
  return url.username;
};

const canonPassword: Encode = (value) => {
  if (value === '') return '';
  const url = parseURL('https://dummy.invalid');
  url.password = value;
  return url.password;
};

const canonHostname: Encode = (value) => {
  if (value === '') return '';
  // The setter leaves the host as it was when it refuses the new one.
  const url = parseURL('https://dummy.invalid');
  url.hostname = value;
  if (url.hostname === 'dummy.invalid' && StringPrototypeToLowerCase(value) !== 'dummy.invalid') failConstruct();
  return url.hostname;
};

const canonIPv6: Encode = (value) => {
  for (let i = 0; i < value.length; i++) {
    if (!contains('0123456789abcdefABCDEF[]:', charAt(value, i))) failConstruct();
  }
  return StringPrototypeToLowerCase(value);
};

function canonPort(value: string, protocol: string): string {
  if (value === '') return '';
  let port = 0;
  let digits = 0;
  for (; digits < value.length && isDigit(codeAt(value, digits)); digits++) {
    port = port * 10 + codeAt(value, digits) - 48;
    if (port > 65535) failConstruct();
  }
  if (digits === 0) failConstruct();
  const text = String(port);
  return SPECIAL_PORTS.get(protocol) === text ? '' : text;
}

const canonPathname: Encode = (value) => {
  if (value === '') return '';
  const rooted = charAt(value, 0) === '/';
  const url = parseURL('https://dummy.invalid');
  url.pathname = rooted ? value : `/-${value}`;
  return rooted ? url.pathname : StringPrototypeSlice(url.pathname, 2);
};

const canonOpaquePathname: Encode = (value) =>
  value === '' ? '' : StringPrototypeSlice(parseURL(`data:-${value}`).pathname, 1);

const canonSearch: Encode = (value) => {
  if (value === '') return '';
  const url = parseURL('https://dummy.invalid');
  url.search = `?${value}`;
  return without(url.search, '?');
};

const canonHash: Encode = (value) => {
  if (value === '') return '';
  const url = parseURL('https://dummy.invalid');
  url.hash = `#${value}`;
  return without(url.hash, '#');
};

function matchesSpecialScheme(protocol: Compiled): boolean {
  for (let i = 0; i < SPECIAL_SCHEMES.length; i++) {
    if (RegExpPrototypeExec(protocol.regexp, SPECIAL_SCHEMES[i]) !== null) return true;
  }
  return false;
}

type ParserState = 'init' | 'protocol' | 'authority' | 'username' | 'password' | 'hostname' | 'port' |
  'pathname' | 'search' | 'hash' | 'done';
const STATE_ORDER: Record<ParserState, number> = {
  init: 0, protocol: 1, authority: 2, username: 3, password: 4, hostname: 5, port: 6,
  pathname: 7, search: 8, hash: 9, done: 10,
};

/** The standard's "parse a constructor string": splits one into its components. */
function parseConstructorString(input: string): Init {
  const tokens = tokenize(input, true);
  const init: Init = {};
  let state = 'init' as ParserState;
  let start = 0;
  let index = 0;
  let step = 1;
  let groups = 0;
  let brackets = 0;
  let special = false;

  const token = (at: number): Token => tokens[at < tokens.length ? at : tokens.length - 1];
  const is = (at: number, value: string): boolean => {
    const found = token(at);
    return found.value === value && (found.kind === 'char' || found.kind === 'escape' || found.kind === 'invalid');
  };
  const isSearch = (): boolean => {
    if (is(index, '?')) return true;
    if (tokens[index].value !== '?') return false;
    if (index === 0) return true;
    const kind = tokens[index - 1].kind;
    return kind !== 'name' && kind !== 'regexp' && kind !== 'close' && kind !== 'asterisk';
  };
  const component = (): string => StringPrototypeSlice(input, token(start).index, token(index).index);
  const rewind = (next: ParserState): void => {
    index = start;
    step = 0;
    state = next;
  };
  const change = (next: ParserState, skip: number): void => {
    if (state !== 'init' && state !== 'authority' && state !== 'done') init[state] = component();
    if (state !== 'init' && next !== 'done') {
      const from = STATE_ORDER[state];
      const to = STATE_ORDER[next];
      if (from <= STATE_ORDER.password && to >= STATE_ORDER.port) init.hostname ??= '';
      if (from <= STATE_ORDER.port && to >= STATE_ORDER.search) init.pathname ??= special ? '/' : '';
      if (from <= STATE_ORDER.pathname && next === 'hash') init.search ??= '';
    }
    state = next;
    index += skip;
    start = index;
    step = 0;
  };

  for (; index < tokens.length; index += step) {
    step = 1;
    const kind = tokens[index].kind;
    if (kind === 'end') {
      if (state === 'init') {
        rewind('init');
        if (is(index, '#')) change('hash', 1);
        else if (isSearch()) change('search', 1);
        else change('pathname', 0);
        continue;
      }
      if (state === 'authority') {
        rewind('hostname');
        continue;
      }
      change('done', 0);
      break;
    }
    if (kind === 'open') {
      groups++;
      continue;
    }
    if (groups > 0) {
      if (kind !== 'close') continue;
      groups--;
    }
    if (state === 'init') {
      if (is(index, ':')) rewind('protocol');
    } else if (state === 'protocol') {
      if (is(index, ':')) {
        special = matchesSpecialScheme(compileComponent(component(), canonProtocol, DEFAULT_OPTIONS, false));
        if (is(index + 1, '/') && is(index + 2, '/')) change('authority', 3);
        else change(special ? 'authority' : 'pathname', 1);
      }
    } else if (state === 'authority') {
      if (is(index, '@')) rewind('username');
      else if (is(index, '/') || isSearch() || is(index, '#')) rewind('hostname');
    } else if (state === 'username') {
      if (is(index, ':')) change('password', 1);
      else if (is(index, '@')) change('hostname', 1);
    } else if (state === 'password') {
      if (is(index, '@')) change('hostname', 1);
    } else if (state === 'hostname') {
      if (is(index, '[')) brackets++;
      else if (is(index, ']')) brackets--;
      else if (is(index, ':') && brackets === 0) change('port', 1);
      else if (is(index, '/')) change('pathname', 0);
      else if (isSearch()) change('search', 1);
      else if (is(index, '#')) change('hash', 1);
    } else if (state === 'port') {
      if (is(index, '/')) change('pathname', 0);
      else if (isSearch()) change('search', 1);
      else if (is(index, '#')) change('hash', 1);
    } else if (state === 'pathname') {
      if (isSearch()) change('search', 1);
      else if (is(index, '#')) change('hash', 1);
    } else if (state === 'search') {
      if (is(index, '#')) change('hash', 1);
    }
  }
  if (init.hostname !== undefined) init.port ??= '';
  return init;
}

/**
 * The standard's "process a URLPatternInit": what `init` and its base URL give each
 * component. A pattern's come out escaped from the base; a URL's are canonical.
 */
function processInit(init: Init, pattern: boolean): Init {
  const out: Init = pattern
    ? {}
    : { protocol: '', username: '', password: '', hostname: '', port: '', pathname: '', search: '', hash: '' };
  let base: URL | null = null;
  const fromBase = (value: string): string => (pattern ? escapePattern(value) : value);
  if (init.baseURL !== undefined) {
    base = parseURL(init.baseURL);
    // Each component comes from the base while `init` has nothing as specific.
    if (init.protocol === undefined) {
      out.protocol = fromBase(withoutColon(base.protocol));
      if (init.hostname === undefined) {
        out.hostname = fromBase(base.hostname);
        if (init.port === undefined) {
          out.port = base.port;
          if (!pattern && init.username === undefined) {
            out.username = base.username;
            if (init.password === undefined) out.password = base.password;
          }
          if (init.pathname === undefined) {
            out.pathname = fromBase(base.pathname);
            if (init.search === undefined) {
              out.search = fromBase(without(base.search, '?'));
              if (init.hash === undefined) out.hash = fromBase(without(base.hash, '#'));
            }
          }
        }
      }
    }
  }
  if (init.protocol !== undefined) {
    const value = withoutColon(init.protocol);
    out.protocol = pattern ? value : canonProtocol(value);
  }
  if (init.username !== undefined) out.username = pattern ? init.username : canonUsername(init.username);
  if (init.password !== undefined) out.password = pattern ? init.password : canonPassword(init.password);
  if (init.hostname !== undefined) out.hostname = pattern ? init.hostname : canonHostname(init.hostname);
  const protocol = out.protocol ?? '';
  if (init.port !== undefined) out.port = pattern ? init.port : canonPort(init.port, protocol);
  if (init.pathname !== undefined) {
    let pathname = init.pathname;
    const first = charAt(pathname, 0);
    const absolute = first === '/' || (pattern && (first === '\\' || first === '{') && charAt(pathname, 1) === '/');
    // A base with an opaque path resolves nothing.
    if (base !== null && !absolute && charAt(base.pathname, 0) === '/') {
      const basePath = fromBase(base.pathname);
      pathname = StringPrototypeSlice(basePath, 0, StringPrototypeLastIndexOf(basePath, '/') + 1) + pathname;
    }
    if (!pattern) {
      pathname = protocol === '' || SPECIAL_PORTS.has(protocol)
        ? canonPathname(pathname)
        : canonOpaquePathname(pathname);
    }
    out.pathname = pathname;
  }
  if (init.search !== undefined) {
    const value = without(init.search, '?');
    out.search = pattern ? value : canonSearch(value);
  }
  if (init.hash !== undefined) {
    const value = without(init.hash, '#');
    out.hash = pattern ? value : canonHash(value);
  }
  return out;
}

function compile(init: Init, ignoreCase: boolean): PatternState {
  const processed = processInit(init, true);
  const protocolText = processed.protocol ?? '*';
  const protocol = compileComponent(protocolText, canonProtocol, DEFAULT_OPTIONS, false);
  const special = matchesSpecialScheme(protocol);
  const hostname = processed.hostname ?? '*';
  const ipv6 = StringPrototypeStartsWith(hostname, '[') || StringPrototypeStartsWith(hostname, '{[') ||
    StringPrototypeStartsWith(hostname, '\\[');
  let port = processed.port ?? '*';
  if (port !== '' && SPECIAL_PORTS.get(protocolText) === port) port = '';
  return {
    protocol,
    username: compileComponent(processed.username ?? '*', canonUsername, DEFAULT_OPTIONS, false),
    password: compileComponent(processed.password ?? '*', canonPassword, DEFAULT_OPTIONS, false),
    hostname: compileComponent(hostname, ipv6 ? canonIPv6 : canonHostname, HOSTNAME_OPTIONS, false),
    port: compileComponent(port, (value) => canonPort(value, ''), DEFAULT_OPTIONS, false),
    pathname: special
      ? compileComponent(processed.pathname ?? '*', canonPathname, PATHNAME_OPTIONS, ignoreCase)
      : compileComponent(processed.pathname ?? '*', canonOpaquePathname, DEFAULT_OPTIONS, ignoreCase),
    search: compileComponent(processed.search ?? '*', canonSearch, DEFAULT_OPTIONS, ignoreCase),
    hash: compileComponent(processed.hash ?? '*', canonHash, DEFAULT_OPTIONS, ignoreCase),
  };
}

function baseComponents(url: URL): Components {
  return {
    protocol: withoutColon(url.protocol),
    username: url.username,
    password: url.password,
    hostname: url.hostname,
    port: url.port,
    pathname: url.pathname,
    search: without(url.search, '?'),
    hash: without(url.hash, '#'),
  };
}

function readInit(input: object): Init {
  const init: Init = {};
  for (let i = 0; i < INIT_KEYS.length; i++) {
    const key = INIT_KEYS[i];
    const value: unknown = ReflectGet(input, key);
    if (typeof value === 'string') init[key] = toUSV(value);
  }
  return init;
}

function readOptions(options: unknown): boolean {
  if (options === undefined || options === null) return false;
  if (!isObject(options)) failType('second argument must be a string or object');
  return !!ReflectGet(options, 'ignoreCase');
}

function inputURL(input: string, baseURL: string | undefined): Components | null {
  try {
    return baseComponents(baseURL === undefined ? new URL(input) : new URL(input, baseURL));
  } catch {
    // Without a base Node takes a reference with no scheme as it stands.
    return baseURL === undefined ? relativeComponents(input) : null;
  }
}

/** The components of a relative reference that has nothing to resolve against. */
function relativeComponents(input: string): Components | null {
  if (RegExpPrototypeExec(SCHEME, input) !== null) return null;
  let url: URL;
  try {
    url = new URL(input, 'relative:///');
  } catch {
    return null;
  }
  const components = baseComponents(url);
  components.protocol = '';
  if (RegExpPrototypeExec(NO_PATH, input) !== null) components.pathname = '';
  return components;
}

function inputInit(init: Init): Components | null {
  try {
    return processInit(init, false) as Components;
  } catch {
    return null;
  }
}

function echoInit(init: Init): Init {
  const out: Init = {};
  for (let i = 0; i < INIT_KEYS.length; i++) {
    const key = INIT_KEYS[i];
    if (init[key] !== undefined) out[key] = init[key];
  }
  return out;
}

function matchState(state: PatternState, values: Components): Record<string, { groups: Record<string, string | undefined>; input: string }> | null {
  const out: Record<string, { groups: Record<string, string | undefined>; input: string }> = {};
  for (let i = 0; i < COMPONENTS.length; i++) {
    const name = COMPONENTS[i];
    const compiled = state[name];
    const input = values[name];
    const matched = RegExpPrototypeExec(compiled.regexp, input);
    if (matched === null) return null;
    const groups: Record<string, string | undefined> = {};
    for (let n = 0; n < compiled.names.length; n++) groups[compiled.names[n]] = matched[n + 1];
    out[name] = { groups, input };
  }
  return out;
}

function stateOf(value: unknown): PatternState {
  const state = isObject(value) ? states.get(value) : undefined;
  if (state === undefined) illegal();
  return state;
}

function build(input: unknown, baseURL: string | undefined, options: unknown): PatternState {
  let init: Init;
  if (input === undefined || input === null) {
    init = {};
  } else if (typeof input === 'string') {
    init = parseConstructorString(toUSV(input));
    if (baseURL === undefined && init.protocol === undefined) failConstruct();
    if (baseURL !== undefined) init.baseURL = baseURL;
  } else if (isObject(input)) {
    if (baseURL !== undefined) failConstruct();
    init = readInit(input);
  } else {
    failType('Input must be an object or a string');
  }
  return compile(init, readOptions(options));
}

function URLPattern(this: object, input?: unknown, baseURL?: unknown, options?: unknown): void {
  if (new.target === undefined) {
    const error = new TypeError('Cannot call constructor without `new`') as TypeError & { code: string };
    error.code = 'ERR_CONSTRUCT_CALL_REQUIRED';
    throw error;
  }
  let base: string | undefined;
  let opts: unknown = undefined;
  if (arguments.length >= 3) {
    if (typeof baseURL === 'string') base = toUSV(baseURL);
    else if (baseURL === null) base = 'null';
    else if (baseURL === undefined) base = 'undefined';
    else failType('second argument must be a string');
    if (options !== undefined && options !== null && !isObject(options)) failType('options must be an object');
    opts = options;
  } else if (arguments.length === 2) {
    if (typeof baseURL === 'string') base = toUSV(baseURL);
    else if (baseURL === undefined || baseURL === null) opts = undefined;
    else if (isObject(baseURL)) opts = baseURL;
    else failType('second argument must be a string or object');
  }
  const state = build(input, base, opts);
  states.set(this, state);
  addUncloneable(this);
}

function getter(name: ComponentName): (this: object) => string {
  const get = function (this: object): string {
    return stateOf(this)[name].pattern;
  };
  ObjectDefineProperty(get, 'name', { __proto__: null, value: '' });
  return get;
}

function defineGetter(name: ComponentName): void {
  ObjectDefineProperty(URLPattern.prototype, name, {
    __proto__: null,
    enumerable: true,
    configurable: false,
    get: getter(name),
  });
}

ReflectDeleteProperty(URLPattern.prototype, 'constructor');

defineGetter('protocol');
defineGetter('username');
defineGetter('password');
defineGetter('hostname');
defineGetter('port');
defineGetter('pathname');
defineGetter('search');
defineGetter('hash');

const hasRegExpGroups = function (this: object): boolean {
  const state = stateOf(this);
  return state.protocol.hasRegExp || state.username.hasRegExp || state.password.hasRegExp ||
    state.hostname.hasRegExp || state.port.hasRegExp || state.pathname.hasRegExp ||
    state.search.hasRegExp || state.hash.hasRegExp;
};
ObjectDefineProperty(hasRegExpGroups, 'name', { __proto__: null, value: '' });
ObjectDefineProperty(URLPattern.prototype, 'hasRegExpGroups', {
  __proto__: null,
  enumerable: true,
  configurable: false,
  get: hasRegExpGroups,
});

function readMatchInput(input: unknown, baseURL: unknown, argc: number): { values: Components | null; echo: unknown; base: string | undefined; failed: boolean } {
  let echo: unknown = {};
  let init: Init | null = null;
  if (argc === 0 || input === undefined || input === null) {
    init = {};
    echo = {};
  } else if (typeof input === 'string') {
    echo = input;
  } else if (isObject(input)) {
    init = readInit(input);
    echo = echoInit(init);
  } else {
    failType('URLPattern input needs to be a string or an object');
  }
  let base: string | undefined;
  if (argc > 1 && baseURL !== undefined) {
    if (baseURL === null) base = 'null';
    else if (typeof baseURL === 'string') base = toUSV(baseURL);
    else failType('baseURL must be a string');
  }
  if (init !== null && base !== undefined) return { values: null, echo, base, failed: true };
  if (typeof input === 'string') return { values: inputURL(toUSV(input), base), echo, base, failed: false };
  return { values: inputInit(init as Init), echo, base, failed: false };
}

function execMethod(this: object, input?: unknown, baseURL?: unknown): object | null {
  const state = stateOf(this);
  const parsed = readMatchInput(arguments.length === 0 ? undefined : input, baseURL, arguments.length);
  if (parsed.failed) failOp('Failed to exec URLPattern');
  if (parsed.values === null) return null;
  const matched = matchState(state, parsed.values);
  if (matched === null) return null;
  const inputs: unknown[] = [];
  ArrayPrototypePush(inputs, parsed.echo);
  if (parsed.base !== undefined && arguments.length > 1) ArrayPrototypePush(inputs, arguments[1]);
  return {
    hash: matched.hash,
    hostname: matched.hostname,
    inputs,
    password: matched.password,
    pathname: matched.pathname,
    port: matched.port,
    protocol: matched.protocol,
    search: matched.search,
    username: matched.username,
  };
}
ObjectDefineProperty(execMethod, 'name', { __proto__: null, value: 'exec' });
ObjectDefineProperty(execMethod, 'length', { __proto__: null, value: 0 });

function testMethod(this: object, input?: unknown, baseURL?: unknown): boolean {
  const state = stateOf(this);
  const parsed = readMatchInput(arguments.length === 0 ? undefined : input, baseURL, arguments.length);
  if (parsed.failed) failOp('Failed to test URLPattern');
  if (parsed.values === null) return false;
  return matchState(state, parsed.values) !== null;
}
ObjectDefineProperty(testMethod, 'name', { __proto__: null, value: 'test' });
ObjectDefineProperty(testMethod, 'length', { __proto__: null, value: 0 });

ObjectDefineProperty(URLPattern.prototype, 'exec', {
  __proto__: null,
  enumerable: true,
  configurable: true,
  writable: true,
  value: execMethod,
});
ObjectDefineProperty(URLPattern.prototype, 'test', {
  __proto__: null,
  enumerable: true,
  configurable: true,
  writable: true,
  value: testMethod,
});
ObjectDefineProperty(URLPattern.prototype, 'constructor', {
  __proto__: null,
  enumerable: false,
  configurable: true,
  writable: true,
  value: URLPattern,
});
ObjectDefineProperty(URLPattern.prototype, SymbolToStringTag, {
  __proto__: null,
  enumerable: false,
  configurable: true,
  writable: false,
  value: 'URLPattern',
});

ObjectDefineProperty(URLPattern, 'length', { __proto__: null, value: 0 });

export { URLPattern };
