// Conversions and argument checks the other builtins share.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// "Name: message", as `Error.prototype.toString` gives it.
function describe(error) {
  const label = error.name === undefined ? "Error" : "" + error.name;
  const text = error.message === undefined ? "" : "" + error.message;
  if (label === "") {
    return text;
  }
  if (text === "") {
    return label;
  }
  return label + ": " + text;
}

// A callback argument, which must be a function before anything runs.
function callback(fn) {
  if (typeof fn !== "function") {
    const shown = typeof fn === "object" && fn !== null ? "an object" : String(fn);
    throw new TypeError(shown + " is not a function");
  }
  return fn;
}

// `Number(value)` and the conversions built on it.
function toNumber(value) {
  return __vela_native("toNumber", toPrimitive(value, false));
}

// Whether `value` is a primitive: what a conversion method must return.
function isPrimitive(value) {
  return value === null || (typeof value !== "object" && typeof value !== "function");
}

// ToPrimitive: an object as the primitive its `valueOf` or `toString` gives, tried in
// that order, or the other way round when a string is wanted. Plain objects without
// either convert as the VM does (`"[object Object]"`).
function toPrimitive(value, preferString) {
  if (typeof value !== "object" || value === null || __vela_native("isArray", value)) {
    return value;
  }
  const hasValueOf = typeof value.valueOf === "function";
  const hasToString = typeof value.toString === "function";
  if (!hasValueOf && !hasToString) {
    return __vela_native("toString", value);
  }
  if (!preferString && hasValueOf) {
    const result = value.valueOf();
    if (isPrimitive(result)) {
      return result;
    }
  }
  if (hasToString) {
    const result = value.toString();
    if (isPrimitive(result)) {
      return result;
    }
  }
  if (preferString && hasValueOf) {
    const result = value.valueOf();
    if (isPrimitive(result)) {
      return result;
    }
  }
  throw new TypeError("Cannot convert object to primitive value");
}

// An operator with an object operand: the VM calls this instead, with the operator's
// code (`operator_operands` in vela-vm) and the operands. Each object converts through
// `valueOf` or `toString`, left first; the operator applies to the primitives.
function objectOperator(op, a, b) {
  if (op === 9) {
    return -toPrimitive(a, false);
  }
  if (op === 10) {
    return ~toPrimitive(a, false);
  }
  const x = toPrimitive(a, false);
  const y = toPrimitive(b, false);
  switch (op) {
    case 0:
      return x + y;
    case 1:
      return x - y;
    case 2:
      return x * y;
    case 3:
      return x / y;
    case 4:
      return x % y;
    case 5:
      return x ** y;
    case 6:
      return x < y;
    case 7:
      return x <= y;
    case 8:
      return x == y;
    case 11:
      return x & y;
    case 12:
      return x | y;
    case 13:
      return x ^ y;
    case 14:
      return x << y;
    case 15:
      return x >> y;
    default:
      return x >>> y;
  }
}

// An integer from an optional position argument, as `slice` and `at` read them.
function toInteger(value) {
  const n = toNumber(value);
  if (n !== n) {
    return 0;
  }
  return __vela_native("trunc", n);
}

// A relative position: negative counts from `len`, clamped to [0, len].
function relative(value, len, fallback) {
  if (value === undefined) {
    return fallback;
  }
  const n = toInteger(value);
  if (n < 0) {
    return len + n < 0 ? 0 : len + n;
  }
  return n > len ? len : n;
}
