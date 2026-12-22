// `Math`, in V8's order. The VM does the calls of numbers itself (`Direct::Math`): these
// convert what is not one.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

function numbersOf(values: unknown[]): number[] {
  const numbers: number[] = [];
  for (let i = 0; i < values.length; i++) __vela_native("appendElement", numbers, toNumber(values[i]));
  return numbers;
}

const Math = {
  abs(x: unknown): number { return __vela_native("abs", toNumber(x)); },
  acos(x: unknown): number { return __vela_native("acos", toNumber(x)); },
  acosh(x: unknown): number { return __vela_native("acosh", toNumber(x)); },
  asin(x: unknown): number { return __vela_native("asin", toNumber(x)); },
  asinh(x: unknown): number { return __vela_native("asinh", toNumber(x)); },
  atan(x: unknown): number { return __vela_native("atan", toNumber(x)); },
  atanh(x: unknown): number { return __vela_native("atanh", toNumber(x)); },
  atan2(y: unknown, x: unknown): number { return __vela_native("atan2", toNumber(y), toNumber(x)); },
  ceil(x: unknown): number { return __vela_native("ceil", toNumber(x)); },
  cbrt(x: unknown): number { return __vela_native("cbrt", toNumber(x)); },
  expm1(x: unknown): number { return __vela_native("expm1", toNumber(x)); },
  clz32(x: unknown): number { return __vela_native("clz32", toNumber(x)); },
  cos(x: unknown): number { return __vela_native("cos", toNumber(x)); },
  cosh(x: unknown): number { return __vela_native("cosh", toNumber(x)); },
  exp(x: unknown): number { return __vela_native("exp", toNumber(x)); },
  floor(x: unknown): number { return __vela_native("floor", toNumber(x)); },
  f16round(x: unknown): number { return __vela_native("f16round", toNumber(x)); },
  fround(x: unknown): number { return __vela_native("fround", toNumber(x)); },
  hypot(...values: unknown[]): number { return __vela_native("hypot", numbersOf(values)); },
  imul(a: unknown, b: unknown): number { return __vela_native("imul", toNumber(a), toNumber(b)); },
  log(x: unknown): number { return __vela_native("log", toNumber(x)); },
  log1p(x: unknown): number { return __vela_native("log1p", toNumber(x)); },
  log2(x: unknown): number { return __vela_native("log2", toNumber(x)); },
  log10(x: unknown): number { return __vela_native("log10", toNumber(x)); },
  max(...values: unknown[]): number { return __vela_native("max", numbersOf(values)); },
  min(...values: unknown[]): number { return __vela_native("min", numbersOf(values)); },
  pow(x: unknown, y: unknown): number { return __vela_native("pow", toNumber(x), toNumber(y)); },
  random(): number { return __vela_native("random"); },
  round(x: unknown): number { return __vela_native("round", toNumber(x)); },
  sign(x: unknown): number { return __vela_native("sign", toNumber(x)); },
  sin(x: unknown): number { return __vela_native("sin", toNumber(x)); },
  sinh(x: unknown): number { return __vela_native("sinh", toNumber(x)); },
  sqrt(x: unknown): number { return __vela_native("sqrt", toNumber(x)); },
  tan(x: unknown): number { return __vela_native("tan", toNumber(x)); },
  tanh(x: unknown): number { return __vela_native("tanh", toNumber(x)); },
  trunc(x: unknown): number { return __vela_native("trunc", toNumber(x)); },
  E: 2.718281828459045,
  LN10: 2.302585092994046,
  LN2: 0.6931471805599453,
  LOG10E: 0.4342944819032518,
  LOG2E: 1.4426950408889634,
  PI: 3.141592653589793,
  SQRT1_2: 0.7071067811865476,
  SQRT2: 1.4142135623730951,
};

// As in JavaScript: the constants read-only, nothing enumerable.
hideOwnFunctions(Math);
for (const key of __vela_native("ownNames", Math) as string[]) {
  if (typeof (Math as Record<string, unknown>)[key] === "number") {
    __vela_native("defineProperty", Math, key, (Math as Record<string, unknown>)[key], 0);
  }
}
__vela_native("defineProperty", Math, Symbol.toStringTag, "Math", 4);
for (const variadic of [Math.max, Math.min, Math.hypot]) __vela_native("defineProperty", variadic, "length", 2, 4);
