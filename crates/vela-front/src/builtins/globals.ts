// Global constants and functions: `NaN`, `Infinity`, `isNaN`, `parseInt`, ...
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

const NaN: number = 0 / 0;
const Infinity: number = 1 / 0;

// Methods, since none of them is a constructor.
const isNaN = { isNaN(number: number): boolean {
  const n = toNumber(number);
  return n !== n;
} }.isNaN;

const isFinite = { isFinite(number: number): boolean {
  const n = toNumber(number);
  return n === n && n !== Infinity && n !== -Infinity;
} }.isFinite;

const parseInt = { parseInt(string: string, radix?: number): number {
  const text = stringOf(string);
  return __vela_native("parseInt", text, radix === undefined ? undefined : toNumber(radix));
} }.parseInt;

const parseFloat = { parseFloat(string: string): number {
  return __vela_native("parseFloat", stringOf(string));
} }.parseFloat;

const hexDigits = "0123456789ABCDEF";

// What `encodeURIComponent` leaves as it is: letters, digits and `-_.!~*'()`.
function uriUnreserved(unit: number): boolean {
  return (
    (unit >= 0x61 && unit <= 0x7a) ||
    (unit >= 0x41 && unit <= 0x5a) ||
    (unit >= 0x30 && unit <= 0x39) ||
    unit === 0x2d || unit === 0x5f || unit === 0x2e || unit === 0x21 ||
    unit === 0x7e || unit === 0x2a || unit === 0x27 || unit === 0x28 || unit === 0x29
  );
}

// `encodeURI` also leaves the reserved characters `;/?:@&=+$,` and `#`.
const uriReservedAndHash = ";/?:@&=+$,#";

function uriMalformed(): never {
  throw new URIError("URI malformed");
}

// The specification's Encode: each code point not in the unescaped set as UTF-8 `%XX`s.
function uriEncode(text: string, extraUnescaped: string): string {
  let out = "";
  const length = text.length;
  for (let k = 0; k < length; k++) {
    const unit = __vela_native("charCodeAt", text, k);
    if (uriUnreserved(unit) || (extraUnescaped.length > 0 && extraUnescaped.indexOf(text[k]) !== -1)) {
      out += text[k];
      continue;
    }
    let codePoint = unit;
    if (unit >= 0xdc00 && unit <= 0xdfff) {
      uriMalformed();
    }
    if (unit >= 0xd800 && unit <= 0xdbff) {
      const next = k + 1 < length ? __vela_native("charCodeAt", text, k + 1) : 0;
      if (next < 0xdc00 || next > 0xdfff) {
        uriMalformed();
      }
      codePoint = (unit - 0xd800) * 0x400 + (next - 0xdc00) + 0x10000;
      k++;
    }
    const octets: number[] = [];
    if (codePoint < 0x80) {
      octets.push(codePoint);
    } else if (codePoint < 0x800) {
      octets.push(0xc0 | (codePoint >> 6), 0x80 | (codePoint & 0x3f));
    } else if (codePoint < 0x10000) {
      octets.push(0xe0 | (codePoint >> 12), 0x80 | ((codePoint >> 6) & 0x3f), 0x80 | (codePoint & 0x3f));
    } else {
      octets.push(
        0xf0 | (codePoint >> 18),
        0x80 | ((codePoint >> 12) & 0x3f),
        0x80 | ((codePoint >> 6) & 0x3f),
        0x80 | (codePoint & 0x3f),
      );
    }
    for (const octet of octets) {
      out += "%" + hexDigits[octet >> 4] + hexDigits[octet & 0xf];
    }
  }
  return out;
}

function hexValue(unit: number): number {
  if (unit >= 0x30 && unit <= 0x39) return unit - 0x30;
  if (unit >= 0x41 && unit <= 0x46) return unit - 0x37;
  if (unit >= 0x61 && unit <= 0x66) return unit - 0x57;
  return -1;
}

// The byte of `%XX` at `at`, or -1.
function percentByte(text: string, at: number): number {
  if (at + 2 >= text.length) {
    return -1;
  }
  if (__vela_native("charCodeAt", text, at) !== 0x25) {
    return -1;
  }
  const high = hexValue(__vela_native("charCodeAt", text, at + 1));
  const low = hexValue(__vela_native("charCodeAt", text, at + 2));
  return high < 0 || low < 0 ? -1 : high * 16 + low;
}

// The specification's Decode: `%XX` sequences as UTF-8, except single bytes in
// `preserve`, which stay escaped.
function uriDecode(text: string, preserve: string): string {
  let out = "";
  const length = text.length;
  for (let k = 0; k < length; k++) {
    if (__vela_native("charCodeAt", text, k) !== 0x25) {
      out += text[k];
      continue;
    }
    const start = k;
    const first = percentByte(text, k);
    if (first < 0) {
      uriMalformed();
    }
    k += 2;
    if (first < 0x80) {
      const c = __vela_native("fromCharCode", first);
      out += preserve.indexOf(c) === -1 ? c : text.slice(start, k + 1);
      continue;
    }
    let count: number;
    let codePoint: number;
    if ((first & 0xe0) === 0xc0) {
      count = 2;
      codePoint = first & 0x1f;
    } else if ((first & 0xf0) === 0xe0) {
      count = 3;
      codePoint = first & 0x0f;
    } else if ((first & 0xf8) === 0xf0) {
      count = 4;
      codePoint = first & 0x07;
    } else {
      return uriMalformed();
    }
    if (k + 3 * (count - 1) >= length) {
      uriMalformed();
    }
    for (let j = 1; j < count; j++) {
      k++;
      const octet = percentByte(text, k);
      if (octet < 0 || (octet & 0xc0) !== 0x80) {
        uriMalformed();
      }
      k += 2;
      codePoint = (codePoint << 6) | (octet & 0x3f);
    }
    // Overlong forms, surrogates and code points past U+10FFFF are not UTF-8.
    const least = count === 2 ? 0x80 : count === 3 ? 0x800 : 0x10000;
    if (codePoint < least || codePoint > 0x10ffff || (codePoint >= 0xd800 && codePoint <= 0xdfff)) {
      uriMalformed();
    }
    out += textOfCodePoint(codePoint);
  }
  return out;
}

const encodeURI = { encodeURI(uri: string): string {
  return uriEncode(stringOf(uri), uriReservedAndHash);
} }.encodeURI;

const encodeURIComponent = { encodeURIComponent(uriComponent: string | number | boolean): string {
  return uriEncode(stringOf(uriComponent), "");
} }.encodeURIComponent;

const decodeURI = { decodeURI(encodedURI: string): string {
  return uriDecode(stringOf(encodedURI), uriReservedAndHash);
} }.decodeURI;

const decodeURIComponent = { decodeURIComponent(encodedURIComponent: string): string {
  return uriDecode(stringOf(encodedURIComponent), "");
} }.decodeURIComponent;

// Annex B's `escape`: what is not a letter, digit or `@*_+-./` as `%XX` or `%uXXXX`.
const escape = { escape(string: string): string {
  const text = stringOf(string);
  let out = "";
  for (let k = 0; k < text.length; k++) {
    const unit = __vela_native("charCodeAt", text, k);
    if (
      (unit >= 0x61 && unit <= 0x7a) || (unit >= 0x41 && unit <= 0x5a) || (unit >= 0x30 && unit <= 0x39) ||
      "@*_+-./".indexOf(text[k]) !== -1
    ) {
      out += text[k];
    } else if (unit < 256) {
      out += "%" + hexDigits[unit >> 4] + hexDigits[unit & 0xf];
    } else {
      out += "%u" + hexDigits[unit >> 12] + hexDigits[(unit >> 8) & 0xf] + hexDigits[(unit >> 4) & 0xf] + hexDigits[unit & 0xf];
    }
  }
  return out;
} }.escape;

// Annex B's `unescape`: `%uXXXX` and `%XX` back to their code units.
const unescape = { unescape(string: string): string {
  const text = stringOf(string);
  const length = text.length;
  let out = "";
  for (let k = 0; k < length; k++) {
    const c = text[k];
    if (c === "%") {
      if (k + 6 <= length && text[k + 1] === "u") {
        let unit = 0;
        for (let at = 2; at < 6 && unit >= 0; at++) {
          const digit = hexValue(__vela_native("charCodeAt", text, k + at));
          unit = digit < 0 ? -1 : unit * 16 + digit;
        }
        if (unit >= 0) {
          out += __vela_native("fromCharCode", unit);
          k += 5;
          continue;
        }
      }
      if (k + 3 <= length) {
        const high = hexValue(__vela_native("charCodeAt", text, k + 1));
        const low = hexValue(__vela_native("charCodeAt", text, k + 2));
        if (high >= 0 && low >= 0) {
          out += __vela_native("fromCharCode", high * 16 + low);
          k += 2;
          continue;
        }
      }
    }
    out += c;
  }
  return out;
} }.unescape;
