// Each function of Math that is not an instruction, by a number.
import type { i32 } from 'vela:ffi';

export function maths(which: i32, x: number, y: number): number {
  switch (which) {
    case 0: return Math.sin(x);
    case 1: return Math.cos(x);
    case 2: return Math.tan(x);
    case 3: return Math.asin(x);
    case 4: return Math.acos(x);
    case 5: return Math.atan(x);
    case 6: return Math.sinh(x);
    case 7: return Math.cosh(x);
    case 8: return Math.tanh(x);
    case 9: return Math.asinh(x);
    case 10: return Math.acosh(x);
    case 11: return Math.atanh(x);
    case 12: return Math.exp(x);
    case 13: return Math.expm1(x);
    case 14: return Math.log(x);
    case 15: return Math.log1p(x);
    case 16: return Math.log2(x);
    case 17: return Math.log10(x);
    case 18: return Math.cbrt(x);
    case 19: return Math.sign(x);
    case 20: return Math.f16round(x);
    case 21: return Math.atan2(x, y);
    case 22: return Math.hypot(x, y, 3);
    case 23: return Math.pow(x, y);
    case 24: { let power = x; power **= 2; return power + x ** 0.5 + 2 ** (y % 64); }
    case 25: return Math.sign(which - 30) + Math.sign((x > y ? 1 : 0) - 1);
    default: return NaN;
  }
}
