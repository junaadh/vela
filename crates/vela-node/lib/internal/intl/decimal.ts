// Exact decimal arithmetic for Intl.NumberFormat. Values are coefficient × 10^exp,
// with the coefficient a digit string and no floating-point rounding.

const {
  String,
  BigIntPrototypeToString,
  MathAbs,
  NumberIsFinite,
  NumberIsNaN,
  NumberPrototypeToString,
  ObjectIs,
  StringPrototypeCharAt,
  StringPrototypeCharCodeAt,
  StringPrototypeSlice,
  StringPrototypeToLowerCase,
} = primordials;

export type RoundingMode =
  | 'ceil'
  | 'floor'
  | 'expand'
  | 'trunc'
  | 'halfCeil'
  | 'halfFloor'
  | 'halfExpand'
  | 'halfTrunc'
  | 'halfEven';

export interface FiniteDecimal {
  kind: 'finite';
  negative: boolean;
  negativeZero: boolean;
  coeff: string;
  exp: number;
}

export type MathValue =
  | { kind: 'nan' }
  | { kind: 'inf'; negative: boolean }
  | FiniteDecimal;

function char(text: string, index: number): string {
  return StringPrototypeCharAt(text, index);
}

export function stripZeros(digits: string): string {
  let i = 0;
  while (i < digits.length - 1 && char(digits, i) === '0') i++;
  return StringPrototypeSlice(digits, i);
}

export function finite(negative: boolean, coeff: string, exp: number, negativeZero = false): FiniteDecimal {
  const cleaned = stripZeros(coeff === '' ? '0' : coeff);
  const zero = cleaned === '0';
  return {
    kind: 'finite',
    negative: zero ? negativeZero || negative : negative,
    negativeZero: zero && (negativeZero || negative),
    coeff: cleaned,
    exp: zero ? 0 : exp,
  };
}

export function compareDigits(a: string, b: string): number {
  const left = stripZeros(a);
  const right = stripZeros(b);
  if (left.length !== right.length) return left.length < right.length ? -1 : 1;
  if (left === right) return 0;
  return left < right ? -1 : 1;
}

export function addDigits(a: string, b: string): string {
  let i = a.length - 1;
  let j = b.length - 1;
  let carry = 0;
  let out = '';
  while (i >= 0 || j >= 0 || carry > 0) {
    const da = i >= 0 ? StringPrototypeCharCodeAt(a, i) - 48 : 0;
    const db = j >= 0 ? StringPrototypeCharCodeAt(b, j) - 48 : 0;
    const sum = da + db + carry;
    out = String(sum % 10) + out;
    carry = (sum / 10) | 0;
    i--;
    j--;
  }
  return stripZeros(out);
}

export function subDigits(a: string, b: string): string {
  let i = a.length - 1;
  let j = b.length - 1;
  let borrow = 0;
  let out = '';
  while (i >= 0) {
    let da = StringPrototypeCharCodeAt(a, i) - 48 - borrow;
    const db = j >= 0 ? StringPrototypeCharCodeAt(b, j) - 48 : 0;
    if (da < db) {
      da += 10;
      borrow = 1;
    } else {
      borrow = 0;
    }
    out = String(da - db) + out;
    i--;
    j--;
  }
  return stripZeros(out);
}

export function mulDigits(a: string, b: string): string {
  if (a === '0' || b === '0') return '0';
  const out: number[] = [];
  for (let i = 0; i < a.length + b.length; i++) out[i] = 0;
  for (let i = a.length - 1; i >= 0; i--) {
    let carry = 0;
    const da = StringPrototypeCharCodeAt(a, i) - 48;
    for (let j = b.length - 1; j >= 0; j--) {
      const at = i + j + 1;
      const sum = out[at] + da * (StringPrototypeCharCodeAt(b, j) - 48) + carry;
      out[at] = sum % 10;
      carry = (sum / 10) | 0;
    }
    out[i] += carry;
  }
  let text = '';
  for (let i = 0; i < out.length; i++) text += String(out[i]);
  return stripZeros(text);
}

export function mulPow10(coeff: string, n: number): string {
  if (n <= 0 || coeff === '0') return coeff;
  let out = coeff;
  for (let i = 0; i < n; i++) out += '0';
  return out;
}

export function divmodDigits(a: string, b: string): { q: string; r: string } {
  const dividend = stripZeros(a);
  const divisor = stripZeros(b);
  if (compareDigits(dividend, divisor) < 0) return { q: '0', r: dividend };
  let rest = '';
  let q = '';
  for (let i = 0; i < dividend.length; i++) {
    rest = stripZeros(rest + char(dividend, i));
    let digit = 0;
    while (compareDigits(rest, divisor) >= 0) {
      rest = subDigits(rest, divisor);
      digit++;
    }
    q += String(digit);
  }
  return { q: stripZeros(q), r: rest };
}

function parseDigitRun(text: string, start: number): { digits: string; next: number } {
  let i = start;
  let digits = '';
  while (i < text.length) {
    const c = char(text, i);
    if (c < '0' || c > '9') break;
    digits += c;
    i++;
  }
  return { digits, next: i };
}

function parseRadix(text: string, radix: number): MathValue | undefined {
  let value = '0';
  const radixDigits = String(radix);
  for (let i = 0; i < text.length; i++) {
    const c = char(text, i);
    let digit = -1;
    const code = StringPrototypeCharCodeAt(text, i);
    if (c >= '0' && c <= '9') digit = code - 48;
    else if (c >= 'a' && c <= 'f') digit = code - 87;
    else if (c >= 'A' && c <= 'F') digit = code - 55;
    if (digit < 0 || digit >= radix) return undefined;
    value = addDigits(mulDigits(value, radixDigits), String(digit));
  }
  return finite(false, value, 0);
}

/** StringNumericLiteral, keeping every digit, plus the hex/binary/octal forms. */
export function parseNumericString(raw: string): MathValue {
  let text = raw;
  let start = 0;
  let end = text.length;
  while (start < end && (char(text, start) === ' ' || char(text, start) === '\t' || char(text, start) === '\n' || char(text, start) === '\r' || char(text, start) === '\f' || char(text, start) === '\v' || char(text, start) === '\u00a0' || char(text, start) === '\ufeff')) start++;
  while (end > start && (char(text, end - 1) === ' ' || char(text, end - 1) === '\t' || char(text, end - 1) === '\n' || char(text, end - 1) === '\r' || char(text, end - 1) === '\f' || char(text, end - 1) === '\v' || char(text, end - 1) === '\u00a0' || char(text, end - 1) === '\ufeff')) end--;
  text = StringPrototypeSlice(text, start, end);
  if (text === '') return finite(false, '0', 0);
  if (text === 'Infinity' || text === '+Infinity') return { kind: 'inf', negative: false };
  if (text === '-Infinity') return { kind: 'inf', negative: true };
  let negative = false;
  let i = 0;
  if (char(text, 0) === '+' || char(text, 0) === '-') {
    negative = char(text, 0) === '-';
    i = 1;
  }
  if (i + 1 < text.length && char(text, i) === '0') {
    const mark = StringPrototypeToLowerCase(char(text, i + 1));
    if (mark === 'x' || mark === 'b' || mark === 'o') {
      const body = StringPrototypeSlice(text, i + 2);
      if (body === '') return { kind: 'nan' };
      const parsed = parseRadix(body, mark === 'x' ? 16 : mark === 'b' ? 2 : 8);
      if (parsed === undefined || parsed.kind !== 'finite') return { kind: 'nan' };
      return finite(negative, parsed.coeff, parsed.exp, negative && parsed.coeff === '0');
    }
  }
  const whole = parseDigitRun(text, i);
  i = whole.next;
  let frac = '';
  if (i < text.length && char(text, i) === '.') {
    const part = parseDigitRun(text, i + 1);
    frac = part.digits;
    i = part.next;
  }
  if (whole.digits === '' && frac === '') return { kind: 'nan' };
  let exp = 0;
  if (i < text.length && (char(text, i) === 'e' || char(text, i) === 'E')) {
    i++;
    let expNeg = false;
    if (i < text.length && (char(text, i) === '+' || char(text, i) === '-')) {
      expNeg = char(text, i) === '-';
      i++;
    }
    const part = parseDigitRun(text, i);
    if (part.digits === '') return { kind: 'nan' };
    exp = 0;
    for (let k = 0; k < part.digits.length; k++) exp = exp * 10 + (StringPrototypeCharCodeAt(part.digits, k) - 48);
    if (expNeg) exp = -exp;
    i = part.next;
  }
  if (i !== text.length) return { kind: 'nan' };
  const coeff = stripZeros((whole.digits === '' ? '0' : whole.digits) + frac);
  const scale = exp - frac.length;
  return finite(negative, coeff, scale, negative && coeff === '0');
}

export function fromNumber(value: number): MathValue {
  if (NumberIsNaN(value)) return { kind: 'nan' };
  if (!NumberIsFinite(value)) return { kind: 'inf', negative: value < 0 };
  if (ObjectIs(value, -0)) return finite(true, '0', 0, true);
  return parseNumericString(NumberPrototypeToString(value, 10));
}

export function fromBigInt(value: bigint): MathValue {
  const text = BigIntPrototypeToString(value, 10);
  if (char(text, 0) === '-') return finite(true, StringPrototypeSlice(text, 1), 0);
  return finite(false, text, 0);
}

export function isZero(value: FiniteDecimal): boolean {
  return value.coeff === '0';
}

export function compareFinite(a: FiniteDecimal, b: FiniteDecimal): number {
  if (isZero(a) && isZero(b)) return 0;
  if (a.negative !== b.negative) return a.negative ? -1 : 1;
  const mag = compareMagnitude(a, b);
  return a.negative ? -mag : mag;
}

function compareMagnitude(a: FiniteDecimal, b: FiniteDecimal): number {
  if (isZero(a) && isZero(b)) return 0;
  if (isZero(a)) return -1;
  if (isZero(b)) return 1;
  const aExp = a.exp + a.coeff.length;
  const bExp = b.exp + b.coeff.length;
  if (aExp !== bExp) return aExp < bExp ? -1 : 1;
  const len = a.coeff.length > b.coeff.length ? a.coeff.length : b.coeff.length;
  for (let i = 0; i < len; i++) {
    const da = i < a.coeff.length ? char(a.coeff, i) : '0';
    const db = i < b.coeff.length ? char(b.coeff, i) : '0';
    if (da !== db) return da < db ? -1 : 1;
  }
  return 0;
}

export function negate(value: FiniteDecimal): FiniteDecimal {
  if (isZero(value)) return finite(!value.negativeZero, '0', 0, !value.negativeZero);
  return finite(!value.negative, value.coeff, value.exp);
}

export function absFinite(value: FiniteDecimal): FiniteDecimal {
  return finite(false, value.coeff, value.exp);
}

export function mulFinite(a: FiniteDecimal, b: FiniteDecimal): FiniteDecimal {
  const negative = a.negative !== b.negative;
  const zero = isZero(a) || isZero(b);
  return finite(negative, mulDigits(a.coeff, b.coeff), a.exp + b.exp, zero && negative);
}

export function scalePow10(value: FiniteDecimal, n: number): FiniteDecimal {
  return finite(value.negative, value.coeff, value.exp + n, value.negativeZero);
}

function shouldRoundUp(
  mode: RoundingMode,
  negative: boolean,
  remainder: string,
  divisor: string,
  quotientOdd: boolean,
  discardedNonZero: boolean,
): boolean {
  if (remainder === '0' && !discardedNonZero) return false;
  const twice = addDigits(remainder, remainder);
  const half = compareDigits(twice, divisor);
  switch (mode) {
    case 'trunc':
      return false;
    case 'expand':
      return true;
    case 'ceil':
      return !negative;
    case 'floor':
      return negative;
    case 'halfExpand':
      return half >= 0;
    case 'halfTrunc':
      return half > 0;
    case 'halfCeil':
      return half > 0 || (half === 0 && !negative);
    case 'halfFloor':
      return half > 0 || (half === 0 && negative);
    case 'halfEven':
      return half > 0 || (half === 0 && quotientOdd);
  }
}

/** Round `value` to a multiple of `increment × 10^quantumExp`. */
export function roundToQuantum(
  value: FiniteDecimal,
  increment: number,
  quantumExp: number,
  mode: RoundingMode,
): FiniteDecimal {
  if (isZero(value)) return value;
  const quantumCoeff = String(increment);
  // value / quantum = coeff * 10^(exp - quantumExp) / increment
  const shift = value.exp - quantumExp;
  let numerator = value.coeff;
  let denominator = quantumCoeff;
  if (shift >= 0) numerator = mulPow10(numerator, shift);
  else denominator = mulPow10(denominator, -shift);
  const { q, r } = divmodDigits(numerator, denominator);
  const odd = ((StringPrototypeCharCodeAt(q, q.length - 1) - 48) & 1) === 1;
  const up = shouldRoundUp(mode, value.negative, r, denominator, odd, false);
  const rounded = up ? addDigits(q, '1') : q;
  const coeff = mulDigits(rounded, quantumCoeff);
  const zero = coeff === '0';
  return finite(value.negative, coeff, quantumExp, zero && value.negative);
}

export function magnitudeExp(value: FiniteDecimal): number {
  if (isZero(value)) return 0;
  return value.exp + value.coeff.length - 1;
}

export function toFixedDigits(value: FiniteDecimal, fracDigits: number): { integer: string; fraction: string } {
  let coeff = value.coeff;
  let exp = value.exp;
  if (exp >= 0) {
    coeff = mulPow10(coeff, exp);
    exp = 0;
  }
  const need = -exp;
  if (need > 0) {
    if (coeff.length <= need) {
      let padded = coeff;
      while (padded.length < need) padded = '0' + padded;
      coeff = '0' + padded;
    }
  }
  const point = coeff.length + exp;
  let integer = point <= 0 ? '0' : StringPrototypeSlice(coeff, 0, point);
  let fraction = point <= 0 ? (() => {
    let zeros = '';
    for (let i = 0; i < -point; i++) zeros += '0';
    return zeros + coeff;
  })() : StringPrototypeSlice(coeff, point);
  integer = stripZeros(integer);
  while (fraction.length < fracDigits) fraction += '0';
  if (fraction.length > fracDigits) fraction = StringPrototypeSlice(fraction, 0, fracDigits);
  return { integer, fraction };
}

export function padInteger(integer: string, min: number): string {
  let out = integer;
  while (out.length < min) out = '0' + out;
  return out;
}

export function absNumber(value: number): number {
  return MathAbs(value);
}
