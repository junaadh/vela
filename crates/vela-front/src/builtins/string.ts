// `String` and `String.prototype`.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// What `replace` calls with each match: `(match, offset, string)`.
type Replacer = (substring: string, offset: number, string: string) => unknown;

class String {
  // `String()` is "", `String(undefined)` is "undefined".
  constructor(...values: unknown[]) {
    return values.length === 0 ? "" : stringOf(values[0]);
  }
  static fromCharCode(...codes: number[]): string {
    let out = "";
    for (const code of codes) {
      out += __vela_native("fromCharCode", code);
    }
    return out;
  }
  [Symbol.iterator](): IterableIterator<string> {
    if (this === undefined || this === null) {
      throw new TypeError("String.prototype[Symbol.iterator] called on null or undefined");
    }
    return new StringIterator(stringOf(this));
  }
  at(index: number): string | undefined {
    const len = this.length;
    let i = toInteger(index);
    if (i < 0) {
      i += len;
    }
    return i < 0 || i >= len ? undefined : this[i];
  }
  charAt(pos: number): string {
    const i = toInteger(pos);
    return i < 0 || i >= this.length ? "" : this[i];
  }
  charCodeAt(index: number): number {
    return __vela_native("charCodeAt", this, index);
  }
  codePointAt(pos: number): number | undefined {
    const i = toInteger(pos);
    const first: number = __vela_native("charCodeAt", this, i);
    if (first !== first || first < 0xd800 || first > 0xdbff || i + 1 >= this.length) {
      return first !== first ? undefined : first;
    }
    const second: number = __vela_native("charCodeAt", this, i + 1);
    if (second < 0xdc00 || second > 0xdfff) {
      return first;
    }
    return (first - 0xd800) * 0x400 + (second - 0xdc00) + 0x10000;
  }
  concat(...strings: string[]): string {
    let out = "" + this;
    for (const part of strings) {
      out += part;
    }
    return out;
  }
  endsWith(searchString: string, endPosition?: number): boolean {
    const text = "" + searchString;
    const end = relative(endPosition, this.length, this.length);
    const start = end - text.length;
    return start >= 0 && this.slice(start, end) === text;
  }
  lastIndexOf(searchString: string, position?: number): number {
    const text = "" + searchString;
    let i = position === undefined ? this.length - text.length : toInteger(position);
    if (i > this.length - text.length) {
      i = this.length - text.length;
    }
    for (; i >= 0; i--) {
      if (this.slice(i, i + text.length) === text) {
        return i;
      }
    }
    return -1;
  }
  localeCompare(this: string, that: string): number {
    const text = "" + that;
    if (this < text) {
      return -1;
    }
    return this > text ? 1 : 0;
  }
  padEnd(this: string, maxLength: number, fillString?: string): string {
    return this + padding(this, maxLength, fillString);
  }
  padStart(this: string, maxLength: number, fillString?: string): string {
    return padding(this, maxLength, fillString) + this;
  }
  repeat(count: number): string {
    const n = toInteger(count);
    if (n < 0 || n === Infinity) {
      throw new RangeError("Invalid count value: " + count);
    }
    let out = "";
    for (let i = 0; i < n; i++) {
      out += this;
    }
    return out;
  }
  replace(this: string, searchValue: string, replaceValue: string | Replacer): string {
    const text = "" + searchValue;
    const at = this.indexOf(text);
    if (at < 0) {
      return "" + this;
    }
    return this.slice(0, at) + replacing(replaceValue, text, at, this) + this.slice(at + text.length);
  }
  replaceAll(this: string, searchValue: string, replaceValue: string | Replacer): string {
    const text = "" + searchValue;
    let out = "";
    let from = 0;
    let at = this.indexOf(text);
    while (at >= 0) {
      out += this.slice(from, at) + replacing(replaceValue, text, at, this);
      from = at + text.length;
      at = text.length === 0 ? (at < this.length ? at + 1 : -1) : this.indexOf(text, from);
    }
    return out + this.slice(from);
  }
  split(separator: string, limit?: number): string[] {
    return __vela_native("split", this, separator, limit);
  }
  startsWith(searchString: string, position?: number): boolean {
    const text = "" + searchString;
    const start = relative(position, this.length, 0);
    return this.slice(start, start + text.length) === text;
  }
  substring(start: number, end?: number): string {
    const len = this.length;
    let a = toInteger(start);
    let b = end === undefined ? len : toInteger(end);
    a = a < 0 ? 0 : a > len ? len : a;
    b = b < 0 ? 0 : b > len ? len : b;
    return a < b ? this.slice(a, b) : this.slice(b, a);
  }
  substr(from: number, length?: number): string {
    const a = relative(from, this.length, 0);
    const n = length === undefined ? this.length - a : toInteger(length);
    return n <= 0 ? "" : this.slice(a, a + n);
  }
  toLowerCase(): string {
    return __vela_native("toLowerCase", this);
  }
  toUpperCase(): string {
    return __vela_native("toUpperCase", this);
  }
  toString(): string {
    return "" + this;
  }
  trim(): string {
    return __vela_native("trim", this);
  }
  trimEnd(): string {
    return __vela_native("trimEnd", this);
  }
  trimStart(): string {
    return __vela_native("trimStart", this);
  }
  valueOf(): string {
    return "" + this;
  }
}

// What `padStart` and `padEnd` add to `text`.
function padding(text: string, maxLength: number, fillString: string | undefined): string {
  const target = toInteger(maxLength);
  const filler = fillString === undefined ? " " : "" + fillString;
  if (target <= text.length || filler === "") {
    return "";
  }
  let out = "";
  while (out.length < target - text.length) {
    out += filler;
  }
  return out.slice(0, target - text.length);
}

// The text `replace` puts in place of `match` found at `at` in `text`.
function replacing(replaceValue: string | Replacer, match: string, at: number, text: string): string {
  if (typeof replaceValue === "function") {
    return "" + replaceValue(match, at, text);
  }
  return "" + replaceValue;
}
