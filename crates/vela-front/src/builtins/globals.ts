// Global constants and functions: `NaN`, `Infinity`, `isNaN`, `parseInt`, ...
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

const NaN = 0 / 0;
const Infinity = 1 / 0;

const isNaN = function (value) {
  const n = toNumber(value);
  return n !== n;
};

const isFinite = function (value) {
  const n = toNumber(value);
  return n === n && n !== Infinity && n !== -Infinity;
};

const parseInt = function (text, radix) {
  return __vela_native("parseInt", text, radix);
};

const parseFloat = function (text) {
  return __vela_native("parseFloat", text);
};
