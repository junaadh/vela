// `RegExp`, its prototype's methods, and the string methods that take a pattern
// (`match`, `matchAll`, `replace`, `replaceAll`, `search`, `split`), as the
// specification writes them. The VM compiles and matches patterns (vela-vm
// src/heap/regexp.rs, with `regress`); everything a program sees is here.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// A RegExp's internal slots: [[RegExpMatcher]] (the compiled pattern's number),
// [[OriginalSource]] and [[OriginalFlags]].
const regexpMatcher: unique symbol = __vela_native("newPrivateSymbol", "RegExpMatcher");
const regexpSource: unique symbol = __vela_native("newPrivateSymbol", "OriginalSource");
const regexpFlags: unique symbol = __vela_native("newPrivateSymbol", "OriginalFlags");

interface RegExpSlots {
  [regexpMatcher]: number;
  [regexpSource]: string;
  [regexpFlags]: string;
  lastIndex: unknown;
}

// What `exec` returns: the match, its captures, and `index`, `input`, `groups`
// (and `indices` with the `d` flag).
type MatchArray = unknown[] & { index?: unknown; input?: unknown; groups?: unknown; indices?: unknown };

function isRegExpObject(value: unknown): value is RegExpSlots {
  return hasSlot(value, regexpMatcher);
}

// IsRegExp: `[Symbol.match]` says, else whether it is a RegExp.
function isRegExp(value: unknown): boolean {
  if (!isObject(value)) {
    return false;
  }
  const matcher = (value as Properties)[Symbol.match];
  if (matcher !== undefined) {
    return !!matcher;
  }
  return isRegExpObject(value);
}

// The receiver of a RegExp.prototype method, which must be an object.
function regexpReceiver(value: unknown, method: string): Properties {
  if (!isObject(value)) {
    throw new TypeError("Method RegExp.prototype." + method + " called on incompatible receiver " + describeReceiver(value));
  }
  return value as Properties;
}

// RequireObjectCoercible on a String.prototype method's receiver.
function stringReceiver(value: unknown, method: string): unknown {
  if (value === undefined || value === null) {
    throw new TypeError("String.prototype." + method + " called on null or undefined");
  }
  return value;
}

// How `value` takes over a string's method: `value[key]`, `undefined` when that is
// `undefined` or `null`. Only an object's is looked up: a primitive is just text.
function getMethod(value: unknown, key: symbol): Callable | undefined {
  if (!isObject(value)) return undefined;
  const method = (value as Properties)[key];
  if (method === undefined || method === null) {
    return undefined;
  }
  if (typeof method !== "function") {
    throw new TypeError(shownText(method) + " is not a function");
  }
  return method as Callable;
}

// `startsWith`, `endsWith` and `includes` take a string, never a pattern.
function rejectRegExp(value: unknown, method: string): void {
  if (isRegExp(value)) {
    throw new TypeError("First argument to String.prototype." + method + " must not be a regular expression");
  }
}

// AdvanceStringIndex.
function advanceStringIndex(text: string, index: number, unicode: boolean): number {
  if (!unicode || index + 1 >= text.length) {
    return index + 1;
  }
  const first = __vela_native("charCodeAt", text, index);
  if (first < 0xd800 || first > 0xdbff) {
    return index + 1;
  }
  const second = __vela_native("charCodeAt", text, index + 1);
  return second >= 0xdc00 && second <= 0xdfff ? index + 2 : index + 1;
}

// RegExpInitialize: compiles `pattern` with `flags` into `target`'s slots.
function regexpInitialize(target: RegExpSlots, pattern: unknown, flags: unknown): RegExpSlots {
  const source = pattern === undefined ? "" : stringOf(pattern);
  const flagText = flags === undefined ? "" : stringOf(flags);
  let seen = "";
  for (let i = 0; i < flagText.length; i++) {
    const flag = flagText[i];
    // `v` is Node 20's; a literal with it still runs (the `too-new-for-target` lint).
    const known = __vela_node_version >= 200000 ? "dgimsuvy" : "dgimsuy";
    if (known.indexOf(flag) < 0 || seen.indexOf(flag) >= 0) {
      throw new SyntaxError("Invalid flags supplied to RegExp constructor '" + flagText + "'");
    }
    seen += flag;
  }
  if (seen.indexOf("u") >= 0 && seen.indexOf("v") >= 0) {
    throw new SyntaxError("Invalid flags supplied to RegExp constructor '" + flagText + "'");
  }
  const compiled: number | string = __vela_native("regexpCompile", source, flagText);
  if (typeof compiled === "string") {
    throw new SyntaxError(compiled);
  }
  hide(target, regexpMatcher, compiled);
  hide(target, regexpSource, source);
  hide(target, regexpFlags, flagText);
  target.lastIndex = 0;
  return target;
}

// A regular expression literal's value: a new RegExp each time it is evaluated, as
// `new RegExp` would make it. Its pattern and flags were checked when it compiled.
const regexpLiteral = (pattern: string, flags: string): RegExp => {
  const literal = __vela_native("regexpLiteral", plainRegExp, pattern, flags);
  if (typeof literal === "string") {
    throw new SyntaxError(literal);
  }
  return literal;
};

// RegExpBuiltinExec.
function regexpBuiltinExec(R: RegExpSlots, S: string, search = false): MatchArray | null {
  const length = S.length;
  let lastIndex = toLength(R.lastIndex);
  const flags = R[regexpFlags];
  const isGlobal = flags !== "" && flags.indexOf("g") >= 0;
  const sticky = flags !== "" && flags.indexOf("y") >= 0;
  const hasIndices = flags !== "" && flags.indexOf("d") >= 0;
  if (!isGlobal && !sticky) {
    lastIndex = 0;
  }
  const found: unknown[] | null = lastIndex > length
    ? null
    : __vela_native("regexpExec", R[regexpMatcher], S, lastIndex);
  if (found === null || (sticky && !search && (found[1] as number) > lastIndex) || (search && (found[1] as number) >= length)) {
    if (isGlobal || sticky) {
      R.lastIndex = 0;
    }
    return null;
  }
  const count = found[0] as number;
  const start = found[1] as number;
  const end = found[2] as number;
  if (isGlobal || sticky) {
    R.lastIndex = end;
  }
  // Every property is created, not set: no setter on `Array.prototype` runs.
  const A: MatchArray = [S.slice(start, end)];
  createDataProperty(A, "index", start);
  createDataProperty(A, "input", S);
  const names = 1 + 2 * count;
  const hasGroups = found.length > names;
  let groups: Properties | undefined = undefined;
  let indexGroups: Properties | undefined = undefined;
  const indices: unknown[] = [];
  if (hasIndices) {
    createDataProperty(indices, 0, [start, end]);
  }
  for (let i = 1; i < count; i++) {
    const from = found[1 + 2 * i];
    if (from === undefined) {
      createDataProperty(A, i, undefined);
      if (hasIndices) {
        createDataProperty(indices, i, undefined);
      }
    } else {
      const to = found[2 + 2 * i] as number;
      createDataProperty(A, i, S.slice(from as number, to));
      if (hasIndices) {
        createDataProperty(indices, i, [from, to]);
      }
    }
  }
  if (hasGroups) {
    groups = __vela_native("createObject", null) as Properties;
    if (hasIndices) {
      indexGroups = __vela_native("createObject", null) as Properties;
    }
    for (let at = names; at < found.length; at += 3) {
      const name = found[at] as string;
      const from = found[at + 1];
      groups[name] = from === undefined ? undefined : S.slice(from as number, found[at + 2] as number);
      if (indexGroups !== undefined) {
        indexGroups[name] = from === undefined ? undefined : [from, found[at + 2]];
      }
    }
  }
  createDataProperty(A, "groups", groups);
  if (hasIndices) {
    createDataProperty(indices, "groups", indexGroups);
    createDataProperty(A, "indices", indices);
  }
  // Legacy `RegExp` static properties (`input`/`$_`, `lastMatch`/`$&`, ..., `$1`..`$9`).
  // A failed match leaves the previous values, as V8 does.
  __vela_native("regexpLegacySet", S, found);
  return A;
}

// Whether `R` is as `RegExp` makes it and `RegExp.prototype` as this file leaves it. Then
// nothing a program wrote runs while it matches, and its slots say what its properties do.
function isPlainRegExp(R: unknown): R is RegExpSlots {
  return __vela_native("regexpPlain", R, regexpGuard, plainRegExp);
}

// RegExpExec: a program's own `exec`, if it has one.
function regexpExec(R: Properties, S: string): MatchArray | null {
  if (isPlainRegExp(R)) {
    return regexpBuiltinExec(R, S);
  }
  const exec = R.exec;
  if (typeof exec === "function") {
    const result = __vela_call(exec, R, S);
    if (result !== null && !isObject(result)) {
      throw new TypeError(shownText(result) + " is not an object or null");
    }
    return result as MatchArray | null;
  }
  if (!isRegExpObject(R)) {
    throw new TypeError("Method RegExp.prototype.exec called on incompatible receiver " + describeReceiver(R));
  }
  return regexpBuiltinExec(R, S);
}

// SpeciesConstructor(R, %RegExp%).
function regexpSpecies(R: Properties): new (pattern: unknown, flags?: unknown) => Properties {
  return speciesOf(R.constructor, RegExp) as new (pattern: unknown, flags?: unknown) => Properties;
}

// GetSubstitution: `replacement` with its `$` patterns filled in.
function getSubstitution(
  matched: string,
  str: string,
  position: number,
  captures: unknown[],
  namedCaptures: unknown,
  replacement: string,
): string {
  if (replacement.indexOf("$") < 0) {
    return replacement;
  }
  let result = "";
  let i = 0;
  const n = replacement.length;
  while (i < n) {
    const c = replacement[i];
    if (c !== "$" || i + 1 >= n) {
      result += c;
      i++;
      continue;
    }
    const next = replacement[i + 1];
    if (next === "$") {
      result += "$";
      i += 2;
    } else if (next === "&") {
      result += matched;
      i += 2;
    } else if (next === "`") {
      result += str.slice(0, position);
      i += 2;
    } else if (next === "'") {
      const tail = position + matched.length;
      result += tail >= str.length ? "" : str.slice(tail);
      i += 2;
    } else if (next >= "0" && next <= "9") {
      let digits = 1;
      let index = __vela_native("charCodeAt", next, 0) - 48;
      if (i + 2 < n && replacement[i + 2] >= "0" && replacement[i + 2] <= "9") {
        digits = 2;
        index = index * 10 + __vela_native("charCodeAt", replacement, i + 2) - 48;
        if (index > captures.length) {
          digits = 1;
          index = __vela_native("charCodeAt", next, 0) - 48;
        }
      }
      if (index >= 1 && index <= captures.length) {
        const capture = captures[index - 1];
        result += capture === undefined ? "" : (capture as string);
      } else {
        result += replacement.slice(i, i + 1 + digits);
      }
      i += 1 + digits;
    } else if (next === "<") {
      const close = replacement.indexOf(">", i + 2);
      if (close < 0 || namedCaptures === undefined) {
        result += "$<";
        i += 2;
      } else {
        const name = replacement.slice(i + 2, close);
        const capture = (namedCaptures as Properties)[name];
        result += capture === undefined ? "" : stringOf(capture);
        i = close + 1;
      }
    } else {
      result += "$";
      i++;
    }
  }
  return result;
}

// WhiteSpace and LineTerminator code points, from the grammar.
function isRegExpEscapeSpace(cp: number): boolean {
  return cp === 0x09 || cp === 0x0b || cp === 0x0c || cp === 0x20 || cp === 0xa0 || cp === 0xfeff ||
    cp === 0x0a || cp === 0x0d || cp === 0x2028 || cp === 0x2029 ||
    cp === 0x1680 || (cp >= 0x2000 && cp <= 0x200a) || cp === 0x202f || cp === 0x205f || cp === 0x3000;
}

function hex2(n: number): string {
  const hex = __vela_native("numberToString", n, 16);
  return hex.length < 2 ? "0" + hex : hex;
}

function hex4(n: number): string {
  let hex = __vela_native("numberToString", n, 16);
  while (hex.length < 4) hex = "0" + hex;
  return hex;
}

// EncodeForRegExpEscape: one code point as pattern text that matches only itself.
function encodeForRegExpEscape(cp: number): string {
  const syntax = "^$\\.*+?()[]{}|/";
  if (cp <= 0x7e && syntax.indexOf(__vela_native("fromCharCode", cp)) >= 0) {
    return "\\" + __vela_native("fromCharCode", cp);
  }
  if (cp === 0x09) return "\\t";
  if (cp === 0x0a) return "\\n";
  if (cp === 0x0b) return "\\v";
  if (cp === 0x0c) return "\\f";
  if (cp === 0x0d) return "\\r";
  const punctuators = ",-=<>#&!%:;@~'`\"";
  const punctuator = cp <= 0x7e && punctuators.indexOf(__vela_native("fromCharCode", cp)) >= 0;
  const surrogate = cp >= 0xd800 && cp <= 0xdfff;
  if (punctuator || isRegExpEscapeSpace(cp) || surrogate) {
    if (cp <= 0xff) return "\\x" + hex2(cp);
    if (cp <= 0xffff) return "\\u" + hex4(cp);
  }
  if (cp <= 0xffff) return __vela_native("fromCharCode", cp);
  const rest = cp - 0x10000;
  return __vela_native("fromCharCode", 0xd800 + (rest >> 10)) + __vela_native("fromCharCode", 0xdc00 + (rest & 0x3ff));
}

class RegExp {
  declare lastIndex: number;
  constructor(pattern?: unknown, flags?: unknown) {
    const patternIsRegExp = typeof pattern !== "string" && isRegExp(pattern);
    // Called without `new` (`classCall` below): `this` is undefined.
    if (this === undefined) {
      if (patternIsRegExp && flags === undefined && (pattern as Properties).constructor === RegExp) {
        return pattern as RegExp;
      }
      return new RegExp(pattern, flags);
    }
    __vela_native("defineProperty", this, "lastIndex", 0, 1);
    let P: unknown = pattern;
    let F: unknown = flags;
    if (isRegExpObject(pattern)) {
      P = pattern[regexpSource];
      if (flags === undefined) {
        F = pattern[regexpFlags];
      }
    } else if (patternIsRegExp) {
      P = (pattern as Properties).source;
      if (flags === undefined) {
        F = (pattern as Properties).flags;
      }
    }
    regexpInitialize(this as unknown as RegExpSlots, P, F);
  }
  exec(string: unknown): MatchArray | null {
    if (!isRegExpObject(this)) {
      throw new TypeError("Method RegExp.prototype.exec called on incompatible receiver " + describeReceiver(this));
    }
    return regexpBuiltinExec(this, stringOf(string));
  }
  test(string: unknown): boolean {
    const R = regexpReceiver(this, "test");
    // Without `g` or `y` only whether there is a match matters.
    if (isPlainRegExp(R) && (R[regexpFlags] === "" || R[regexpFlags] === "i" || R[regexpFlags] === "u")) {
      const S = stringOf(string);
      toLength(R.lastIndex);
      return __vela_native("regexpExec", R[regexpMatcher], S, 0) !== null;
    }
    return regexpExec(R, stringOf(string)) !== null;
  }
  // Annex B: makes this RegExp another one.
  compile(pattern: unknown, flags: unknown): RegExpSlots {
    if (!isRegExpObject(this)) {
      throw new TypeError("Method RegExp.prototype.compile called on incompatible receiver " + describeReceiver(this));
    }
    if (isRegExpObject(pattern)) {
      if (flags !== undefined) {
        throw new TypeError("Cannot supply flags when constructing one RegExp from another");
      }
      return regexpInitialize(this, pattern[regexpSource], pattern[regexpFlags]);
    }
    return regexpInitialize(this, pattern, flags);
  }
  toString(): string {
    const R = regexpReceiver(this, "toString");
    return "/" + stringOf(R.source) + "/" + stringOf(R.flags);
  }
  get flags(): string {
    if (!isObject(this)) {
      throw new TypeError("RegExp.prototype.flags getter called on non-object " + shownText(this));
    }
    const R = this as unknown as Properties;
    let result = "";
    if (R.hasIndices) result += "d";
    if (R.global) result += "g";
    if (R.ignoreCase) result += "i";
    if (R.multiline) result += "m";
    if (R.dotAll) result += "s";
    if (R.unicode) result += "u";
    if (R.unicodeSets) result += "v";
    if (R.sticky) result += "y";
    return result;
  }
  get source(): string {
    if (!isRegExpObject(this)) {
      if ((this as unknown) === RegExp.prototype) {
        return "(?:)";
      }
      throw new TypeError("RegExp.prototype.source getter called on non-RegExp object");
    }
    return escapeRegExpPattern(this[regexpSource]);
  }
  get global(): boolean | undefined {
    return regexpHasFlag(this, "g", "global");
  }
  get ignoreCase(): boolean | undefined {
    return regexpHasFlag(this, "i", "ignoreCase");
  }
  get multiline(): boolean | undefined {
    return regexpHasFlag(this, "m", "multiline");
  }
  get dotAll(): boolean | undefined {
    return regexpHasFlag(this, "s", "dotAll");
  }
  get unicode(): boolean | undefined {
    return regexpHasFlag(this, "u", "unicode");
  }
  get unicodeSets(): boolean | undefined {
    return regexpHasFlag(this, "v", "unicodeSets");
  }
  get sticky(): boolean | undefined {
    return regexpHasFlag(this, "y", "sticky");
  }
  get hasIndices(): boolean | undefined {
    return regexpHasFlag(this, "d", "hasIndices");
  }
  [Symbol.match](string: unknown): unknown {
    const rx = regexpReceiver(this, "[Symbol.match]");
    const S = stringOf(string);
    const flags = isPlainRegExp(rx) ? rx[regexpFlags] : stringOf(rx.flags);
    if (flags.indexOf("g") < 0) {
      return regexpExec(rx, S);
    }
    const fullUnicode = flags.indexOf("u") >= 0 || flags.indexOf("v") >= 0;
    rx.lastIndex = 0;
    const A: string[] = [];
    for (;;) {
      const result = regexpExec(rx, S);
      if (result === null) {
        return A.length === 0 ? null : A;
      }
      const matchStr = stringOf(result[0]);
      A.push(matchStr);
      if (matchStr === "") {
        rx.lastIndex = advanceStringIndex(S, toLength(rx.lastIndex), fullUnicode);
      }
    }
  }
  [Symbol.matchAll](string: unknown): unknown {
    const R = regexpReceiver(this, "[Symbol.matchAll]");
    const S = stringOf(string);
    const C = regexpSpecies(R);
    const flags = stringOf(R.flags);
    const matcher = new C(R, flags);
    matcher.lastIndex = toLength(R.lastIndex);
    const isGlobal = flags.indexOf("g") >= 0;
    const fullUnicode = flags.indexOf("u") >= 0 || flags.indexOf("v") >= 0;
    return new RegExpStringIterator(matcher, S, isGlobal, fullUnicode);
  }
  [Symbol.replace](string: unknown, replaceValue: unknown): string {
    const rx = regexpReceiver(this, "[Symbol.replace]");
    const S = stringOf(string);
    const lengthS = S.length;
    const functionalReplace = typeof replaceValue === "function";
    const replaceText = functionalReplace ? "" : stringOf(replaceValue);
    const flags = stringOf(rx.flags);
    const isGlobal = flags.indexOf("g") >= 0;
    let fullUnicode = false;
    if (isGlobal) {
      fullUnicode = flags.indexOf("u") >= 0 || flags.indexOf("v") >= 0;
      rx.lastIndex = 0;
    }
    let match = regexpExec(rx, S);
    if (match === null) return S;
    const results: MatchArray[] = [];
    while (match !== null) {
      results.push(match);
      if (!isGlobal) {
        break;
      }
      const matchStr = stringOf(match[0]);
      if (matchStr === "") {
        rx.lastIndex = advanceStringIndex(S, toLength(rx.lastIndex), fullUnicode);
      }
      match = regexpExec(rx, S);
    }
    let accumulated = "";
    let nextSourcePosition = 0;
    for (const result of results) {
      const resultLength = toLength(result.length);
      const nCaptures = resultLength - 1 > 0 ? resultLength - 1 : 0;
      const matched = stringOf(result[0]);
      const matchLength = matched.length;
      let position = toInteger(result.index);
      position = position < 0 ? 0 : position > lengthS ? lengthS : position;
      const captures: unknown[] = [];
      for (let n = 1; n <= nCaptures; n++) {
        const capture = result[n];
        captures.push(capture === undefined ? undefined : stringOf(capture));
      }
      let namedCaptures = result.groups;
      let replacement: string;
      if (functionalReplace) {
        const args: unknown[] = [matched];
        for (const capture of captures) {
          args.push(capture);
        }
        args.push(position, S);
        if (namedCaptures !== undefined) {
          args.push(namedCaptures);
        }
        replacement = stringOf(__vela_call(replaceValue, undefined, ...args));
      } else {
        // ToObject: a primitive's properties read as its wrapper's would.
        if (namedCaptures === null) {
          throw new TypeError("Cannot convert undefined or null to object");
        }
        replacement = getSubstitution(matched, S, position, captures, namedCaptures, replaceText);
      }
      if (position >= nextSourcePosition) {
        accumulated += S.slice(nextSourcePosition, position) + replacement;
        nextSourcePosition = position + matchLength;
      }
    }
    if (nextSourcePosition >= lengthS) {
      return accumulated;
    }
    return accumulated + S.slice(nextSourcePosition);
  }
  [Symbol.search](string: unknown): unknown {
    const rx = regexpReceiver(this, "[Symbol.search]");
    const S = stringOf(string);
    const previousLastIndex = rx.lastIndex;
    if (!sameValue(previousLastIndex, 0)) {
      rx.lastIndex = 0;
    }
    const result = regexpExec(rx, S);
    const currentLastIndex = rx.lastIndex;
    if (!sameValue(currentLastIndex, previousLastIndex)) {
      rx.lastIndex = previousLastIndex;
    }
    return result === null ? -1 : result.index;
  }
  [Symbol.split](string: unknown, limit: unknown): string[] {
    const rx = regexpReceiver(this, "[Symbol.split]");
    const S = stringOf(string);
    const C = regexpSpecies(rx);
    const flags = stringOf(rx.flags);
    const unicodeMatching = flags.indexOf("u") >= 0 || flags.indexOf("v") >= 0;
    const newFlags = flags.indexOf("y") >= 0 ? flags : flags + "y";
    const splitter = new C(rx, newFlags);
    const A: unknown[] = [];
    const lim = limit === undefined ? 4294967295 : toNumber(limit) >>> 0;
    if (lim === 0) {
      return A as string[];
    }
    const size = S.length;
    if (size === 0) {
      if (regexpExec(splitter, S) !== null) {
        return A as string[];
      }
      A.push(S);
      return A as string[];
    }
    // The native matcher already searches forward. For an ordinary splitter,
    // skip failed sticky positions in one search. Custom exec must see each try. A search
    // also stops inside a surrogate pair, as V8's own does; for a pattern that is sticky
    // itself V8 tries one place after another, which with "u", not "v", are whole characters.
    const whole = flags.indexOf("u") >= 0 && newFlags === flags;
    const search = !whole && (C as unknown) === RegExp && ownDescriptor(RegExp.prototype, "exec")?.value === originalRegExpExec;
    let p = 0;
    let q = p;
    while (q < size) {
      splitter.lastIndex = q;
      const z = search ? regexpBuiltinExec(splitter as unknown as RegExpSlots, S, true) : regexpExec(splitter, S);
      if (search) {
        const at = z === null ? size : (z.index as number);
        if (at >= size) break;
        q = at;
      }
      if (z === null) {
        q = advanceStringIndex(S, q, unicodeMatching);
        continue;
      }
      let e = toLength(splitter.lastIndex);
      e = e < size ? e : size;
      if (e === p) {
        q = advanceStringIndex(S, q, unicodeMatching);
        continue;
      }
      A.push(S.slice(p, q));
      if (A.length === lim) {
        return A as string[];
      }
      p = e;
      let numberOfCaptures = toLength(z.length);
      numberOfCaptures = numberOfCaptures - 1 > 0 ? numberOfCaptures - 1 : 0;
      for (let i = 1; i <= numberOfCaptures; i++) {
        A.push(z[i]);
        if (A.length === lim) {
          return A as string[];
        }
      }
      q = p;
    }
    A.push(S.slice(p, size));
    return A as string[];
  }
}

// Legacy `RegExp` static accessors in V8's `Reflect.ownKeys(RegExp)` order, before `escape`
// and `Symbol.species`.
const regexpLegacyDefs: readonly [string, number][] = [
  ["input", 0],
  ["$_", 0],
  ["lastMatch", 10],
  ["$&", 10],
  ["lastParen", 11],
  ["$+", 11],
  ["leftContext", 12],
  ["$`", 12],
  ["rightContext", 13],
  ["$'", 13],
  ["$1", 1],
  ["$2", 2],
  ["$3", 3],
  ["$4", 4],
  ["$5", 5],
  ["$6", 6],
  ["$7", 7],
  ["$8", 8],
  ["$9", 9],
];
for (let i = 0; i < regexpLegacyDefs.length; i++) {
  // Not destructured: the iterators are defined after this file.
  const prop = regexpLegacyDefs[i][0];
  const kind = regexpLegacyDefs[i][1];
  const get = (): string => __vela_native("regexpLegacy", kind);
  const set = kind === 0
    ? (value: unknown): void => { __vela_native("regexpLegacy", -1, stringOf(value)); }
    : (_value: unknown): void => {};
  __vela_native("defineProperty", get, "name", "get " + prop, 4);
  __vela_native("defineProperty", set, "name", "set " + prop, 4);
  __vela_native("defineAccessor", RegExp, prop, get, set, 3, 4);
}

// RegExp.escape: defined after the legacy accessors so `Reflect.ownKeys(RegExp)` matches V8.
const regexpStatic = {
  escape(string: unknown): string {
    if (typeof string !== "string") {
      throw new TypeError("RegExp.escape requires a string argument");
    }
    let escaped = "";
    for (let i = 0; i < string.length; i++) {
      let cp = __vela_native("charCodeAt", string, i);
      if (cp >= 0xd800 && cp <= 0xdbff && i + 1 < string.length) {
        const low = __vela_native("charCodeAt", string, i + 1);
        if (low >= 0xdc00 && low <= 0xdfff) {
          cp = 0x10000 + ((cp - 0xd800) << 10) + (low - 0xdc00);
          i += 1;
        }
      }
      if (escaped === "" && ((cp >= 0x30 && cp <= 0x39) || (cp >= 0x41 && cp <= 0x5a) || (cp >= 0x61 && cp <= 0x7a))) {
        escaped = "\\x" + hex2(cp);
      } else {
        escaped += encodeForRegExpEscape(cp);
      }
    }
    return escaped;
  },
};
__vela_native("defineProperty", RegExp, "escape", regexpStatic.escape, 5);

const originalRegExpExec = RegExp.prototype.exec;

// RegExpHasFlag.
function regexpHasFlag(R: unknown, flag: string, name: string): boolean | undefined {
  if (!isRegExpObject(R)) {
    if (R === RegExp.prototype) {
      return undefined;
    }
    throw new TypeError("RegExp.prototype." + name + " getter called on non-RegExp object");
  }
  return R[regexpFlags].indexOf(flag) >= 0;
}

// The escapes `source` writes line terminators as.
const BACKSLASH = __vela_native("fromCharCode", 92);
const LINE_ESCAPES: Properties = {
  "\n": BACKSLASH + "n",
  "\r": BACKSLASH + "r",
  "\u{2028}": BACKSLASH + "u2028",
  "\u{2029}": BACKSLASH + "u2029",
};

// EscapeRegExpPattern: `source` as it reads between slashes.
function escapeRegExpPattern(source: string): string {
  if (source === "") {
    return "(?:)";
  }
  let out = "";
  let inClass = false;
  for (let i = 0; i < source.length; i++) {
    const c = source[i];
    if (c === BACKSLASH) {
      out += c;
      if (i + 1 < source.length) {
        i++;
        out += source[i];
      }
      continue;
    }
    if (c === "[") {
      inClass = true;
    } else if (c === "]") {
      inClass = false;
    }
    const escaped = LINE_ESCAPES[c];
    if (c === "/" && !inClass) {
      out += BACKSLASH + "/";
    } else if (escaped !== undefined) {
      out += escaped as string;
    } else {
      out += c;
    }
  }
  return out;
}

// %RegExpStringIteratorPrototype%: `matchAll`'s iterator.
const matcherSlot: unique symbol = __vela_native("newPrivateSymbol", "IteratingRegExp");
const matchedSlot: unique symbol = __vela_native("newPrivateSymbol", "IteratedString");
const matchStateSlot: unique symbol = __vela_native("newPrivateSymbol", "Done");

class RegExpStringIterator extends IteratorBase<unknown> {
  declare [matcherSlot]: Properties;
  declare [matchedSlot]: string;
  declare [matchStateSlot]: number;
  constructor(matcher: Properties, text: string, isGlobal: boolean, unicode: boolean) {
    super();
    hide(this, matcherSlot, matcher);
    hide(this, matchedSlot, text);
    // 0 done, 1 one match, 2 global, 3 global and full Unicode.
    hide(this, matchStateSlot, isGlobal ? (unicode ? 3 : 2) : 1);
  }
  next(): IteratorResult<unknown> {
    const state = hasSlot(this, matchStateSlot) ? this[matchStateSlot] : undefined;
    if (state === undefined) {
      throw new TypeError("Method %RegExpStringIterator%.prototype.next called on incompatible receiver " + describeReceiver(this));
    }
    if (state === 0) {
      return { value: undefined, done: true };
    }
    const R = this[matcherSlot];
    const S = this[matchedSlot];
    const match = regexpExec(R, S);
    if (match === null) {
      this[matchStateSlot] = 0;
      return { value: undefined, done: true };
    }
    if (state === 1) {
      this[matchStateSlot] = 0;
      return { value: match, done: false };
    }
    if (stringOf(match[0]) === "") {
      R.lastIndex = advanceStringIndex(S, toLength(R.lastIndex), state === 3);
    }
    return { value: match, done: false };
  }
}
__vela_native("defineProperty", RegExpStringIterator.prototype, Symbol.toStringTag, "RegExp String Iterator", 4);

// `RegExp(x)` returns `x` when it is already a RegExp of this class, else constructs.
__vela_native("classCall", RegExp, 1);

// `get [Symbol.species]`.
const regexpSpeciesGetter = { species(this: unknown): unknown {
  return this;
} }.species;
__vela_native("defineProperty", regexpSpeciesGetter, "name", "get [Symbol.species]", 4);
__vela_native("defineAccessor", RegExp, Symbol.species, regexpSpeciesGetter, undefined, 1, 4);

// The String.prototype methods that take a pattern, which hand it the work through its
// `Symbol.match` (and the rest), and their plain-string forms. Methods: they have no
// `prototype`.
const patternMethods = {
  match(this: unknown, regexp: unknown): unknown {
    const O = stringReceiver(this, "match");
    if (regexp !== undefined && regexp !== null) {
      const matcher = getMethod(regexp, Symbol.match);
      if (matcher !== undefined) {
        return __vela_call(matcher, regexp, O);
      }
    }
    const S = stringOf(O);
    const rx = new RegExp(regexp, undefined) as unknown as Properties;
    return __vela_call(rx[Symbol.match], rx, S);
  },

  matchAll(this: unknown, regexp: unknown): unknown {
    const O = stringReceiver(this, "matchAll");
    if (regexp !== undefined && regexp !== null) {
      if (isRegExp(regexp)) {
        const flags = (regexp as Properties).flags;
        if (flags === undefined || flags === null || stringOf(flags).indexOf("g") < 0) {
          throw new TypeError("String.prototype.matchAll called with a non-global RegExp argument");
        }
      }
      const matcher = getMethod(regexp, Symbol.matchAll);
      if (matcher !== undefined) {
        return __vela_call(matcher, regexp, O);
      }
    }
    const S = stringOf(O);
    const rx = new RegExp(regexp, "g") as unknown as Properties;
    return __vela_call(rx[Symbol.matchAll], rx, S);
  },

  replace(this: unknown, searchValue: unknown, replaceValue: unknown): unknown {
    const O = stringReceiver(this, "replace");
    if (searchValue !== undefined && searchValue !== null) {
      const replacer = getMethod(searchValue, Symbol.replace);
      if (replacer !== undefined) {
        return __vela_call(replacer, searchValue, O, replaceValue);
      }
    }
    const string = stringOf(O);
    const searchString = stringOf(searchValue);
    const functionalReplace = typeof replaceValue === "function";
    const replaceText = functionalReplace ? "" : stringOf(replaceValue);
    const position = string.indexOf(searchString);
    if (position < 0) {
      return string;
    }
    const preceding = string.slice(0, position);
    const following = string.slice(position + searchString.length);
    const replacement = functionalReplace
      ? stringOf(__vela_call(replaceValue, undefined, searchString, position, string))
      : getSubstitution(searchString, string, position, [], undefined, replaceText);
    return preceding + replacement + following;
  },

  replaceAll(this: unknown, searchValue: unknown, replaceValue: unknown): unknown {
    const O = stringReceiver(this, "replaceAll");
    if (searchValue !== undefined && searchValue !== null) {
      if (isRegExp(searchValue)) {
        const flags = (searchValue as Properties).flags;
        if (flags === undefined || flags === null || stringOf(flags).indexOf("g") < 0) {
          throw new TypeError("String.prototype.replaceAll called with a non-global RegExp argument");
        }
      }
      const replacer = getMethod(searchValue, Symbol.replace);
      if (replacer !== undefined) {
        return __vela_call(replacer, searchValue, O, replaceValue);
      }
    }
    const string = stringOf(O);
    const searchString = stringOf(searchValue);
    const functionalReplace = typeof replaceValue === "function";
    const replaceText = functionalReplace ? "" : stringOf(replaceValue);
    const searchLength = searchString.length;
    const advanceBy = searchLength > 1 ? searchLength : 1;
    const positions: number[] = [];
    let position = string.indexOf(searchString);
    while (position >= 0) {
      positions.push(position);
      position = position + advanceBy > string.length ? -1 : string.indexOf(searchString, position + advanceBy);
    }
    let endOfLastMatch = 0;
    let result = "";
    for (const p of positions) {
      const preserved = string.slice(endOfLastMatch, p);
      const replacement = functionalReplace
        ? stringOf(__vela_call(replaceValue, undefined, searchString, p, string))
        : getSubstitution(searchString, string, p, [], undefined, replaceText);
      result += preserved + replacement;
      endOfLastMatch = p + searchLength;
    }
    if (endOfLastMatch < string.length) {
      result += string.slice(endOfLastMatch);
    }
    return result;
  },

  search(this: unknown, regexp: unknown): unknown {
    const O = stringReceiver(this, "search");
    if (regexp !== undefined && regexp !== null) {
      const searcher = getMethod(regexp, Symbol.search);
      if (searcher !== undefined) {
        return __vela_call(searcher, regexp, O);
      }
    }
    const S = stringOf(O);
    const rx = new RegExp(regexp, undefined) as unknown as Properties;
    return __vela_call(rx[Symbol.search], rx, S);
  },

  split(this: unknown, separator: unknown, limit: unknown): unknown {
    const O = stringReceiver(this, "split");
    if (separator !== undefined && separator !== null) {
      const splitter = getMethod(separator, Symbol.split);
      if (splitter !== undefined) {
        return __vela_call(splitter, separator, O, limit);
      }
    }
    const text = stringOf(O);
    const count = limit === undefined ? undefined : toNumber(limit);
    const by = separator === undefined ? undefined : stringOf(separator);
    return __vela_native("split", text, by, count);
  },
};
for (const name of ["match", "matchAll", "replace", "replaceAll", "search", "split"] as const) {
  __vela_native("defineProperty", String.prototype, name, patternMethods[name], 5);
}

// What `isPlainRegExp` compares with.
const plainRegExp = new RegExp("");
const regexpGuard = __vela_native("protoGuard", RegExp.prototype);

// What the VM needs to do the plain cases itself (see `regexp_call` in heap/regexp.rs).
__vela_native("setIntrinsic", 42, plainRegExp);
__vela_native("setIntrinsic", 43, regexpGuard);
__vela_native("setIntrinsic", 44, regexpBuiltinExec(plainRegExp as unknown as RegExpSlots, ""));
__vela_native("setIntrinsic", 121, new RegExpStringIterator(plainRegExp as unknown as Properties, "", true, false));
__vela_native("setIntrinsic", 115, RegExp);
__vela_native("setIntrinsic", 116, regexpSpeciesGetter);
