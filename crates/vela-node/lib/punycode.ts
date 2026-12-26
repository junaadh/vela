// Ported from Node.js v26.12.1, lib/punycode.js (MIT: see crates/vela-node/LICENSE).

const { MathFloor, RangeError, StringFromCharCode, StringFromCodePoint } = primordials;

const maxInt = 2147483647;
const base = 36;
const tMin = 1;
const tMax = 26;
const skew = 38;
const damp = 700;
const initialBias = 72;
const initialN = 128;
const delimiter = '-';

const regexPunycode = /^xn--/;
const regexNonASCII = /[^\0-\x7F]/;
const regexSeparators = /[\x2E\u3002\uFF0E\uFF61]/g;

function error(type: string): never {
  throw new RangeError(type);
}

function ucs2decode(string: string): number[] {
  const output: number[] = [];
  let counter = 0;
  const length = string.length;
  while (counter < length) {
    const value = string.charCodeAt(counter++);
    if (value >= 0xD800 && value <= 0xDBFF && counter < length) {
      const extra = string.charCodeAt(counter++);
      if ((extra & 0xFC00) === 0xDC00) {
        output.push(((value & 0x3FF) << 10) + (extra & 0x3FF) + 0x10000);
      } else {
        output.push(value);
        counter--;
      }
    } else {
      output.push(value);
    }
  }
  return output;
}

function ucs2encode(codePoints: number[]): string {
  return StringFromCodePoint(...codePoints);
}

function basicToDigit(codePoint: number): number {
  if (codePoint >= 0x30 && codePoint < 0x3A) return 26 + (codePoint - 0x30);
  if (codePoint >= 0x41 && codePoint < 0x5B) return codePoint - 0x41;
  if (codePoint >= 0x61 && codePoint < 0x7B) return codePoint - 0x61;
  return base;
}

function digitToBasic(digit: number, flag: number): number {
  return digit + 22 + 75 * (digit < 26 ? 1 : 0) - ((flag !== 0 ? 1 : 0) << 5);
}

function adapt(delta: number, numPoints: number, firstTime: boolean): number {
  let k = 0;
  delta = firstTime ? MathFloor(delta / damp) : delta >> 1;
  delta += MathFloor(delta / numPoints);
  for (; delta > ((base - tMin) * tMax) >> 1; k += base) {
    delta = MathFloor(delta / (base - tMin));
  }
  return MathFloor(k + (base - tMin + 1) * delta / (delta + skew));
}

export function decode(input: string): string {
  const output: number[] = [];
  const inputLength = input.length;
  let i = 0;
  let n = initialN;
  let bias = initialBias;
  let basic = input.lastIndexOf(delimiter);
  if (basic < 0) basic = 0;

  for (let j = 0; j < basic; ++j) {
    if (input.charCodeAt(j) >= 0x80) error('Illegal input >= 0x80 (not a basic code point)');
    output.push(input.charCodeAt(j));
  }

  for (let index = basic > 0 ? basic + 1 : 0; index < inputLength;) {
    const oldi = i;
    for (let w = 1, k = base; ; k += base) {
      if (index >= inputLength) error('Invalid input');
      const digit = basicToDigit(input.charCodeAt(index++));
      if (digit >= base) error('Invalid input');
      if (digit > MathFloor((maxInt - i) / w)) error('Overflow: input needs wider integers to process');
      i += digit * w;
      const t = k <= bias ? tMin : (k >= bias + tMax ? tMax : k - bias);
      if (digit < t) break;
      const baseMinusT = base - t;
      if (w > MathFloor(maxInt / baseMinusT)) error('Overflow: input needs wider integers to process');
      w *= baseMinusT;
    }
    const out = output.length + 1;
    bias = adapt(i - oldi, out, oldi === 0);
    if (MathFloor(i / out) > maxInt - n) error('Overflow: input needs wider integers to process');
    n += MathFloor(i / out);
    i %= out;
    output.splice(i++, 0, n);
  }
  return ucs2encode(output);
}

export function encode(input: string): string {
  const output: string[] = [];
  const codePoints = ucs2decode(input);
  const inputLength = codePoints.length;
  let n = initialN;
  let delta = 0;
  let bias = initialBias;

  for (let idx = 0; idx < inputLength; idx++) {
    const currentValue = codePoints[idx];
    if (currentValue < 0x80) {
      output.push(StringFromCharCode(currentValue));
    }
  }

  const basicLength = output.length;
  let handledCPCount = basicLength;
  if (basicLength) output.push(delimiter);

  while (handledCPCount < inputLength) {
    let m = maxInt;
    for (let idx = 0; idx < inputLength; idx++) {
      const currentValue = codePoints[idx];
      if (currentValue >= n && currentValue < m) m = currentValue;
    }
    const handledCPCountPlusOne = handledCPCount + 1;
    if (m - n > MathFloor((maxInt - delta) / handledCPCountPlusOne)) {
      error('Overflow: input needs wider integers to process');
    }
    delta += (m - n) * handledCPCountPlusOne;
    n = m;

    for (let idx = 0; idx < inputLength; idx++) {
      const currentValue = codePoints[idx];
      if (currentValue < n && ++delta > maxInt) {
        error('Overflow: input needs wider integers to process');
      }
      if (currentValue === n) {
        let q = delta;
        for (let k = base; ; k += base) {
          const t = k <= bias ? tMin : (k >= bias + tMax ? tMax : k - bias);
          if (q < t) break;
          const qMinusT = q - t;
          const baseMinusT = base - t;
          output.push(StringFromCharCode(digitToBasic(t + (qMinusT % baseMinusT), 0)));
          q = MathFloor(qMinusT / baseMinusT);
        }
        output.push(StringFromCharCode(digitToBasic(q, 0)));
        bias = adapt(delta, handledCPCountPlusOne, handledCPCount === basicLength);
        delta = 0;
        ++handledCPCount;
      }
    }
    ++delta;
    ++n;
  }
  return output.join('');
}

function mapDomain(domain: string, fn: (label: string) => string): string {
  const parts = domain.split('@');
  let result = '';
  if (parts.length > 1) {
    result = parts[0] + '@';
    domain = parts[1];
  }
  domain = domain.replace(regexSeparators, '\x2E');
  const labels = domain.split('.');
  const encoded = labels.map(fn).join('.');
  return result + encoded;
}

export function toUnicode(input: string): string {
  return mapDomain(input, (str) =>
    regexPunycode.test(str) ? decode(str.slice(4).toLowerCase()) : str,
  );
}

export function toASCII(input: string): string {
  return mapDomain(input, (str) =>
    regexNonASCII.test(str) ? 'xn--' + encode(str) : str,
  );
}

export const version = '2.3.1';
export const ucs2 = {
  decode: ucs2decode,
  encode: ucs2encode,
};

const punycodeExports = {
  version,
  ucs2,
  decode,
  encode,
  toASCII,
  toUnicode,
};

// Node warns once when the module is loaded (DEP0040).
if (process.noDeprecation !== true) {
  process.emitWarning(
    'The `punycode` module is deprecated. Please use a userland alternative instead.',
    'DeprecationWarning',
    'DEP0040',
  );
}

export { punycodeExports as 'module.exports' };
export default punycodeExports;
