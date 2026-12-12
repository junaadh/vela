// `String` and `String.prototype`.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

class String {
  // `String()` is "", `String(undefined)` is "undefined".
  constructor(...values) {
    if (values.length === 0) {
      return "";
    }
    // The one conversion of a symbol to a string that is allowed.
    if (typeof values[0] === "symbol") {
      return values[0].toString();
    }
    return __vela_native("toString", toPrimitive(values[0], true));
  }
  static fromCharCode(...codes) {
    let out = "";
    for (const code of codes) {
      out += __vela_native("fromCharCode", code);
    }
    return out;
  }
  [Symbol.iterator]() {
    if (this === undefined || this === null) {
      throw new TypeError("String.prototype[Symbol.iterator] called on null or undefined");
    }
    return new StringIterator(String(this));
  }
  at(index) {
    const len = this.length;
    let i = toInteger(index);
    if (i < 0) {
      i += len;
    }
    return i < 0 || i >= len ? undefined : this[i];
  }
  charAt(index) {
    const i = toInteger(index);
    return i < 0 || i >= this.length ? "" : this[i];
  }
  charCodeAt(index) {
    return __vela_native("charCodeAt", this, index);
  }
  codePointAt(index) {
    const i = toInteger(index);
    const first = __vela_native("charCodeAt", this, i);
    if (first !== first || first < 0xd800 || first > 0xdbff || i + 1 >= this.length) {
      return first !== first ? undefined : first;
    }
    const second = __vela_native("charCodeAt", this, i + 1);
    if (second < 0xdc00 || second > 0xdfff) {
      return first;
    }
    return (first - 0xd800) * 0x400 + (second - 0xdc00) + 0x10000;
  }
  concat(...parts) {
    let out = "" + this;
    for (const part of parts) {
      out += part;
    }
    return out;
  }
  endsWith(search, endPosition) {
    const text = "" + search;
    const end = relative(endPosition, this.length, this.length);
    const start = end - text.length;
    return start >= 0 && this.slice(start, end) === text;
  }
  lastIndexOf(search, position) {
    const text = "" + search;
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
  localeCompare(other) {
    const text = "" + other;
    if (this < text) {
      return -1;
    }
    return this > text ? 1 : 0;
  }
  padEnd(length, fill) {
    return this + padding(this, length, fill);
  }
  padStart(length, fill) {
    return padding(this, length, fill) + this;
  }
  repeat(count) {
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
  replace(pattern, replacement) {
    const text = "" + pattern;
    const at = this.indexOf(text);
    if (at < 0) {
      return "" + this;
    }
    return this.slice(0, at) + replacing(replacement, text, at, this) + this.slice(at + text.length);
  }
  replaceAll(pattern, replacement) {
    const text = "" + pattern;
    let out = "";
    let from = 0;
    let at = this.indexOf(text);
    while (at >= 0) {
      out += this.slice(from, at) + replacing(replacement, text, at, this);
      from = at + text.length;
      at = text.length === 0 ? (at < this.length ? at + 1 : -1) : this.indexOf(text, from);
    }
    return out + this.slice(from);
  }
  split(separator, limit) {
    return __vela_native("split", this, separator, limit);
  }
  startsWith(search, position) {
    const text = "" + search;
    const start = relative(position, this.length, 0);
    return this.slice(start, start + text.length) === text;
  }
  substring(start, end) {
    const len = this.length;
    let a = toInteger(start);
    let b = end === undefined ? len : toInteger(end);
    a = a < 0 ? 0 : a > len ? len : a;
    b = b < 0 ? 0 : b > len ? len : b;
    return a < b ? this.slice(a, b) : this.slice(b, a);
  }
  substr(start, length) {
    const a = relative(start, this.length, 0);
    const n = length === undefined ? this.length - a : toInteger(length);
    return n <= 0 ? "" : this.slice(a, a + n);
  }
  toLowerCase() {
    return __vela_native("toLowerCase", this);
  }
  toUpperCase() {
    return __vela_native("toUpperCase", this);
  }
  toString() {
    return "" + this;
  }
  trim() {
    return __vela_native("trim", this);
  }
  trimEnd() {
    return __vela_native("trimEnd", this);
  }
  trimStart() {
    return __vela_native("trimStart", this);
  }
  valueOf() {
    return "" + this;
  }
}

// What `padStart` and `padEnd` add to `text`.
function padding(text, length, fill) {
  const target = toInteger(length);
  const filler = fill === undefined ? " " : "" + fill;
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
function replacing(replacement, match, at, text) {
  if (typeof replacement === "function") {
    return "" + replacement(match, at, text);
  }
  return "" + replacement;
}
