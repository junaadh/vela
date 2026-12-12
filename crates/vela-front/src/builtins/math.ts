// `Math`.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

const Math = {
  PI: 3.141592653589793,
  E: 2.718281828459045,
  LN2: 0.6931471805599453,
  LN10: 2.302585092994046,
  LOG2E: 1.4426950408889634,
  LOG10E: 0.4342944819032518,
  SQRT2: 1.4142135623730951,
  SQRT1_2: 0.7071067811865476,
  abs(x) { return __vela_native("abs", x); },
  acos(x) { return __vela_native("acos", x); },
  acosh(x) { return __vela_native("acosh", x); },
  asin(x) { return __vela_native("asin", x); },
  asinh(x) { return __vela_native("asinh", x); },
  atan(x) { return __vela_native("atan", x); },
  atanh(x) { return __vela_native("atanh", x); },
  atan2(y, x) { return __vela_native("atan2", y, x); },
  cbrt(x) { return __vela_native("cbrt", x); },
  ceil(x) { return __vela_native("ceil", x); },
  clz32(x) { return __vela_native("clz32", x); },
  cos(x) { return __vela_native("cos", x); },
  cosh(x) { return __vela_native("cosh", x); },
  exp(x) { return __vela_native("exp", x); },
  expm1(x) { return __vela_native("expm1", x); },
  floor(x) { return __vela_native("floor", x); },
  fround(x) { return __vela_native("fround", x); },
  imul(a, b) { return __vela_native("imul", a, b); },
  log(x) { return __vela_native("log", x); },
  log1p(x) { return __vela_native("log1p", x); },
  log10(x) { return __vela_native("log10", x); },
  log2(x) { return __vela_native("log2", x); },
  pow(x, y) { return __vela_native("pow", x, y); },
  random() { return __vela_native("random"); },
  round(x) { return __vela_native("round", x); },
  sign(x) { return __vela_native("sign", x); },
  sin(x) { return __vela_native("sin", x); },
  sinh(x) { return __vela_native("sinh", x); },
  sqrt(x) { return __vela_native("sqrt", x); },
  tan(x) { return __vela_native("tan", x); },
  tanh(x) { return __vela_native("tanh", x); },
  trunc(x) { return __vela_native("trunc", x); },
  max(...values) {
    let best = -Infinity;
    for (const value of values) {
      best = __vela_native("max", best, value);
    }
    return best;
  },
  min(...values) {
    let best = Infinity;
    for (const value of values) {
      best = __vela_native("min", best, value);
    }
    return best;
  },
  hypot(...values) {
    let sum = 0;
    let infinite = false;
    for (const value of values) {
      const n = toNumber(value);
      if (n === Infinity || n === -Infinity) {
        infinite = true;
      }
      sum += n * n;
    }
    return infinite ? Infinity : __vela_native("sqrt", sum);
  },
};
