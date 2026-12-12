// Global constants and functions: `NaN`, `Infinity`, `isNaN`, `parseInt`, ...
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

const NaN: number = 0 / 0;
const Infinity: number = 1 / 0;

const isNaN = function (number: number): boolean {
  const n = toNumber(number);
  return n !== n;
};

const isFinite = function (number: number): boolean {
  const n = toNumber(number);
  return n === n && n !== Infinity && n !== -Infinity;
};

const parseInt = function (string: string, radix?: number): number {
  return __vela_native("parseInt", string, radix);
};

const parseFloat = function (string: string): number {
  return __vela_native("parseFloat", string);
};
