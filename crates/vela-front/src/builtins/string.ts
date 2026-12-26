// `String` and `String.prototype`.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// What `replace` calls with each match: `(match, offset, string)`.

class String {
  // `String()` is "", `String(undefined)` is "undefined".
  // `new String(x)` is a wrapper holding that string, its characters own properties.
  constructor(...values: unknown[]) {
    const target = new.target;
    // Called as a function, `String` shows a symbol; everything else refuses one.
    const value = values.length === 0 ? "" : target === undefined ? shownText(values[0]) : stringOf(values[0]);
    if (target === undefined) {
      return value;
    }
    hide(this, primitiveSlot, value);
    __vela_native("wrapString", this, value);
  }
  // `String.raw``a${b}``: the strings as written, the values between them.
  static raw(template: { raw: ArrayLike<unknown> }, ...substitutions: unknown[]): string {
    if (template === undefined || template === null) {
      throw new TypeError("Cannot convert undefined or null to object");
    }
    const raw = template.raw;
    if (raw === undefined || raw === null) {
      throw new TypeError("Cannot convert undefined or null to object");
    }
    const len = toLength(raw.length);
    let out = "";
    for (let i = 0; i < len; i++) {
      out += stringOf(raw[i]);
      if (i + 1 < len && i < substitutions.length) {
        out += stringOf(substitutions[i]);
      }
    }
    return out;
  }
  static fromCharCode(...codes: number[]): string {
    let out = "";
    for (const code of codes) {
      out += __vela_native("fromCharCode", toNumber(code));
    }
    return out;
  }
  // Each a code point (an integer up to 0x10FFFF), a surrogate pair past 0xFFFF.
  static fromCodePoint(...codePoints: number[]): string {
    let out = "";
    for (const value of codePoints) {
      const codePoint = toNumber(value);
      if (codePoint !== codePoint || codePoint < 0 || codePoint > 0x10ffff || __vela_native("trunc", codePoint) !== codePoint) {
        throw new RangeError("Invalid code point " + shownText(codePoint));
      }
      if (codePoint <= 0xffff) {
        out += __vela_native("fromCharCode", codePoint);
      } else {
        const offset = codePoint - 0x10000;
        out += __vela_native("fromCharCode", 0xd800 + (offset >> 10)) + __vela_native("fromCharCode", 0xdc00 + (offset & 0x3ff));
      }
    }
    return out;
  }
  anchor(name: string): string {
    return createHTML(this, "anchor", "a", "name", name);
  }
  at(index: number): string | undefined {
    const source: string = typeof this === "string" ? this : searchReceiver(this, "at");
    const len = source.length;
    let i = toInteger(index);
    if (i < 0) {
      i += len;
    }
    return i < 0 || i >= len ? undefined : source[i];
  }
  big(): string {
    return createHTML(this, "big", "big", "");
  }
  blink(): string {
    return createHTML(this, "blink", "blink", "");
  }
  bold(): string {
    return createHTML(this, "bold", "b", "");
  }
  charAt(pos: number): string {
    const text = searchReceiver(this, "charAt");
    const i = toInteger(pos);
    return i < 0 || i >= text.length ? "" : text[i];
  }
  charCodeAt(index: number): number {
    const text = searchReceiver(this, "charCodeAt");
    return __vela_native("charCodeAt", text, toInteger(index));
  }
  codePointAt(pos: number): number | undefined {
    const source: string = typeof this === "string" ? this : searchReceiver(this, "codePointAt");
    const i = toInteger(pos);
    const first: number = __vela_native("charCodeAt", source, i);
    if (first !== first || first < 0xd800 || first > 0xdbff || i + 1 >= source.length) {
      return first !== first ? undefined : first;
    }
    const second: number = __vela_native("charCodeAt", source, i + 1);
    if (second < 0xdc00 || second > 0xdfff) {
      return first;
    }
    return (first - 0xd800) * 0x400 + (second - 0xdc00) + 0x10000;
  }
  concat(...strings: string[]): string {
    const source: string = typeof this === "string" ? this : searchReceiver(this, "concat");
    let out = source;
    for (const part of strings) {
      out += typeof part === "string" ? part : stringOf(part);
    }
    return out;
  }
  endsWith(searchString: string, endPosition?: number): boolean {
    const text = searchReceiver(this, "endsWith");
    rejectRegExp(searchString, "endsWith");
    const part = stringOf(searchString);
    const end = endPosition === undefined ? text.length : within(toInteger(endPosition), text.length);
    const start = end - part.length;
    return start >= 0 && text.slice(start, end) === part;
  }
  fontcolor(color: string): string {
    return createHTML(this, "fontcolor", "font", "color", color);
  }
  fontsize(size: string): string {
    return createHTML(this, "fontsize", "font", "size", size);
  }
  fixed(): string {
    return createHTML(this, "fixed", "tt", "");
  }
  includes(searchString: string, from?: number): boolean {
    const text = searchReceiver(this, "includes");
    rejectRegExp(searchString, "includes");
    return text.indexOf(templateString(searchString), position(from)) >= 0;
  }
  // The VM searches for a primitive itself; an object needle converts here first.
  indexOf(searchString: string, from?: number): number {
    const text = searchReceiver(this, "indexOf");
    return text.indexOf(templateString(searchString), position(from));
  }
  isWellFormed(): boolean {
    if (this === undefined || this === null) {
      throw new TypeError("String.prototype.isWellFormed called on null or undefined");
    }
    return __vela_native("loneSurrogate", stringOf(this), 0) < 0;
  }
  italics(): string {
    return createHTML(this, "italics", "i", "");
  }
  lastIndexOf(searchString: string, position?: number): number {
    const source: string = typeof this === "string" ? this : searchReceiver(this, "lastIndexOf");
    const text = typeof searchString === "string" ? searchString : stringOf(searchString);
    // A position that is NaN (undefined among them) is +Infinity: the whole string.
    const at = toNumber(position);
    let i = at !== at ? source.length - text.length : toInteger(at);
    if (i > source.length - text.length) {
      i = source.length - text.length;
    }
    for (; i >= 0; i--) {
      if (source.slice(i, i + text.length) === text) {
        return i;
      }
    }
    return -1;
  }
  link(url: string): string {
    return createHTML(this, "link", "a", "href", url);
  }
  localeCompare(that: string): number {
    const source: string = typeof this === "string" ? this : searchReceiver(this, "localeCompare");
    const text = typeof that === "string" ? that : stringOf(that);
    if (arguments[1] !== undefined || arguments[2] !== undefined) {
      const hook = __vela_native("getIntrinsic", 113);
      if (typeof hook === "function") {
        return hook(source, text, arguments[1], arguments[2]) as number;
      }
    }
    return __vela_native("collate", source, text, 0);
  }
  // `match`, `matchAll`, `replace`, `replaceAll`, `search` and `split` take a
  // pattern: regexp.ts defines them over these, which hold their places among the keys.
  match(regexp: unknown): MatchArray | null {
    return null;
  }
  matchAll(regexp: unknown): IteratorBase<MatchArray> {
    return undefined!;
  }
  // A rest parameter, so that `length` is 0, as the specification has it.
  normalize(...args: unknown[]): string {
    if (this === undefined || this === null) {
      throw new TypeError("String.prototype.normalize called on null or undefined");
    }
    const form = args[0];
    const text = stringOf(this);
    const f = form === undefined ? "NFC" : stringOf(form);
    const index = f === "NFC" ? 0 : f === "NFD" ? 1 : f === "NFKC" ? 2 : f === "NFKD" ? 3 : -1;
    if (index < 0) {
      throw new RangeError("The normalization form should be one of NFC, NFD, NFKC, NFKD.");
    }
    return __vela_native("normalize", text, index);
  }
  padEnd(maxLength: number, fillString?: string): string {
    const source: string = typeof this === "string" ? this : searchReceiver(this, "padEnd");
    const pad = padding(source, maxLength, fillString);
    return pad === "" ? source : source + pad;
  }
  padStart(maxLength: number, fillString?: string): string {
    const source: string = typeof this === "string" ? this : searchReceiver(this, "padStart");
    const pad = padding(source, maxLength, fillString);
    return pad === "" ? source : pad + source;
  }
  repeat(count: number): string {
    const source: string = typeof this === "string" ? this : searchReceiver(this, "repeat");
    const n = toInteger(count);
    if (n < 0 || n === Infinity) {
      throw new RangeError("Invalid count value: " + count);
    }
    if (n === 0 || source.length === 0) {
      return "";
    }
    // The VM holds at most (1 << 29) - 24 units. V8's message for going past it.
    const max = (1 << 29) - 24;
    if (n > max || source.length > max / n) {
      throw new RangeError("Invalid string length");
    }
    let result = "";
    let chunk = source;
    let left = n;
    while (left > 0) {
      if (left % 2 === 1) {
        result += chunk;
      }
      left = (left / 2) | 0;
      if (left > 0) {
        chunk += chunk;
      }
    }
    return result;
  }
  replace(searchValue: unknown, replaceValue: unknown): string {
    return "";
  }
  replaceAll(searchValue: unknown, replaceValue: unknown): string {
    return "";
  }
  search(regexp: unknown): number {
    return -1;
  }
  slice(start?: number, end?: number): string {
    if (this === undefined || this === null) {
      throw new TypeError("String.prototype.slice called on null or undefined");
    }
    const text: string = typeof this === "string" ? this : stringOf(this);
    const from = toInteger(start);
    return end === undefined ? text.slice(from) : text.slice(from, toInteger(end));
  }
  small(): string {
    return createHTML(this, "small", "small", "");
  }
  split(separator: unknown, limit?: number): string[] {
    return [];
  }
  strike(): string {
    return createHTML(this, "strike", "strike", "");
  }
  sub(): string {
    return createHTML(this, "sub", "sub", "");
  }
  substr(from: number, length?: number): string {
    const source: string = typeof this === "string" ? this : searchReceiver(this, "substr");
    const a = relative(from, source.length, 0);
    const n = length === undefined ? source.length - a : toInteger(length);
    return n <= 0 ? "" : source.slice(a, a + n);
  }
  substring(start: number, end?: number): string {
    const source: string = typeof this === "string" ? this : searchReceiver(this, "substring");
    const len = source.length;
    let a = toInteger(start);
    let b = end === undefined ? len : toInteger(end);
    a = a < 0 ? 0 : a > len ? len : a;
    b = b < 0 ? 0 : b > len ? len : b;
    return a < b ? source.slice(a, b) : source.slice(b, a);
  }
  sup(): string {
    return createHTML(this, "sup", "sup", "");
  }
  startsWith(searchString: string, position?: number): boolean {
    const text = searchReceiver(this, "startsWith");
    rejectRegExp(searchString, "startsWith");
    const part = stringOf(searchString);
    const start = within(toInteger(position), text.length);
    return text.slice(start, start + part.length) === part;
  }
  toString(): string {
    return thisStringValue(this, "toString");
  }
  // Each lone surrogate becomes U+FFFD.
  toWellFormed(): string {
    if (this === undefined || this === null) {
      throw new TypeError("String.prototype.toWellFormed called on null or undefined");
    }
    const text = stringOf(this);
    let out = "";
    let from = 0;
    for (;;) {
      const lone: number = __vela_native("loneSurrogate", text, from);
      if (lone < 0) return from === 0 ? text : out + text.slice(from);
      out += text.slice(from, lone) + __vela_native("fromCharCode", 0xfffd);
      from = lone + 1;
    }
  }
  trim(): string {
    return __vela_native("trim", typeof this === "string" ? this : searchReceiver(this, "trim"));
  }
  trimStart(): string {
    return __vela_native("trimStart", typeof this === "string" ? this : searchReceiver(this, "trimLeft"));
  }
  // Annex B: `trimStart` and `trimEnd` themselves, set below.
  trimLeft(): string {
    return "";
  }
  trimEnd(): string {
    return __vela_native("trimEnd", typeof this === "string" ? this : searchReceiver(this, "trimRight"));
  }
  trimRight(): string {
    return "";
  }
  toLocaleLowerCase(): string {
    return __vela_native("toLowerCase", searchReceiver(this, "toLocaleLowerCase"));
  }
  toLocaleUpperCase(): string {
    return __vela_native("toUpperCase", searchReceiver(this, "toLocaleUpperCase"));
  }
  toLowerCase(): string {
    return __vela_native("toLowerCase", searchReceiver(this, "toLowerCase"));
  }
  toUpperCase(): string {
    return __vela_native("toUpperCase", searchReceiver(this, "toUpperCase"));
  }
  valueOf(): string {
    return thisStringValue(this, "valueOf");
  }
  [Symbol.iterator](): IterableIterator<string> {
    if (this === undefined || this === null) {
      throw new TypeError("String.prototype[Symbol.iterator] called on null or undefined");
    }
    return new StringIterator(stringOf(this));
  }
}

// %String.prototype% is itself a String object, holding "", with its `length` 0.
hide(String.prototype, primitiveSlot, "");
__vela_native("defineProperty", String.prototype, "length", 0, 0);
// Annex B: one function under both names.
__vela_native("defineProperty", String.prototype, "trimLeft", String.prototype.trimStart, 5);
__vela_native("defineProperty", String.prototype, "trimRight", String.prototype.trimEnd, 5);
// As the specification has them: one named parameter each.
__vela_native("defineProperty", String.fromCharCode, "length", 1, 4);
__vela_native("defineProperty", String.fromCodePoint, "length", 1, 4);
__vela_native("defineProperty", String, "length", 1, 4);
__vela_native("defineProperty", String.prototype.concat, "length", 1, 4);
// The optional second argument is not counted.
for (const method of [
  String.prototype.endsWith, String.prototype.includes, String.prototype.indexOf, String.prototype.lastIndexOf,
  String.prototype.padEnd, String.prototype.padStart, String.prototype.startsWith,
]) {
  __vela_native("defineProperty", method, "length", 1, 4);
}

// Search a primitive so a boxed receiver cannot dispatch back into the wrapper.
function searchReceiver(value: unknown, method: string): string {
  if (value === undefined || value === null) {
    throw new TypeError("String.prototype." + method + " called on null or undefined");
  }
  return templateString(value);
}

// Annex B's CreateHTML, for `anchor`, `big` and the rest: the text in a tag, with
// the one attribute some of them take.
function createHTML(receiver: unknown, method: string, tag: string, attribute: string, value?: unknown): string {
  const text = searchReceiver(receiver, method);
  let open = "<" + tag;
  if (attribute !== "") {
    const given = templateString(value);
    let quoted = "";
    for (let i = 0; i < given.length; i++) quoted += given[i] === '"' ? "&quot;" : given[i];
    open += " " + attribute + '="' + quoted + '"';
  }
  return open + ">" + text + "</" + tag + ">";
}

// thisStringValue: a string, or the one a `String` wrapper holds.
function thisStringValue(value: unknown, method: string): string {
  if (typeof value === "string") {
    return value;
  }
  const boxed = primitiveOf(value);
  if (typeof boxed !== "string") {
    throw new TypeError("String.prototype." + method + " requires that 'this' be a String");
  }
  return boxed;
}

// What `padStart` and `padEnd` add to `text`.
// `String.prototype.repeat`, whatever a program puts there.
const repeatText = String.prototype.repeat;
const textOfCodePoint = String.fromCodePoint;
const { lastIndexOf: stringLastIndexOf, codePointAt: stringCodePointAt } = String.prototype;

// `text.startsWith(start)`, whatever a program puts in its place.
function beginsWith(text: string, start: string): boolean {
  return text.slice(0, start.length) === start;
}

function padding(text: string, maxLength: number, fillString: string | undefined): string {
  const target = toInteger(maxLength);
  if (target <= text.length) {
    return "";
  }
  const filler = fillString === undefined ? " " : typeof fillString === "string" ? fillString : stringOf(fillString);
  if (filler === "") {
    return "";
  }
  const max = (1 << 29) - 24;
  if (target > max) {
    throw new RangeError("Invalid string length");
  }
  const missing = target - text.length;
  const count = __vela_native("floor", missing / filler.length);
  const rem = missing - count * filler.length;
  const filled = count > 0 ? (__vela_call(repeatText, filler, count) as string) : "";
  return rem > 0 ? filled + filler.slice(0, rem) : filled;
}

// A tagged template's first argument: the cooked strings (`undefined` for one with an
// invalid escape) with their raw forms as `raw`, both frozen, and the same object every
// time that call site runs. `parts` are cooked and raw strings in turn.
let templateObjects: Map<string, readonly (string | undefined)[]> | undefined;
const knownTemplate = (site: string): readonly (string | undefined)[] | undefined => {
  if (templateObjects === undefined) return undefined;
  return __vela_call(mapGet, templateObjects, site);
};

// Only the first visit passes the parts and builds a rest array.
function templateObject(site: string, ...parts: (string | undefined)[]): readonly (string | undefined)[] {
  if (templateObjects === undefined) templateObjects = new Map();
  const cooked: (string | undefined)[] = [];
  const raw: string[] = [];
  for (let i = 0; i < parts.length; i += 2) {
    __vela_native("appendElement", cooked, parts[i]);
    __vela_native("appendElement", raw, parts[i + 1]);
  }
  setIntegrity(raw, true);
  __vela_native("defineProperty", cooked, "raw", raw, 0);
  setIntegrity(cooked, true);
  __vela_call(mapSet, templateObjects, site, cooked);
  return cooked;
}
// What modules call it by (`%template_object`): a prelude global, which a function is not.
const templateObjectGlobal = templateObject;
