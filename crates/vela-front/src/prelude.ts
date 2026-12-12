// The standard library: classes and objects compiled into every program ahead of its
// own code. Its classes and constants are globals every module sees unless the module
// declares the name itself; its functions stay private to the prelude.
//
// Written in the subset Vela compiles, so no local here may reuse a global's name.
// What has to be Rust (Math, parsing, case mapping) goes through `__vela_native`.

// `Object.prototype` and `Function.prototype` come first: every prototype made after
// them inherits from them (the VM's intrinsics 10 and 9).
class Object {
  hasOwnProperty(key) {
    return __vela_native("propertyFlags", this, key) >= 0;
  }
  isPrototypeOf(value) {
    if ((typeof value !== "object" && typeof value !== "function") || value === null) {
      return false;
    }
    let proto = __vela_native("prototypeOf", value);
    while (proto !== null) {
      if (proto === this) {
        return true;
      }
      proto = __vela_native("prototypeOf", proto);
    }
    return false;
  }
  propertyIsEnumerable(key) {
    const flags = __vela_native("propertyFlags", this, key);
    return flags >= 0 && (flags & 2) !== 0;
  }
  toString() {
    if (this === undefined) {
      return "[object Undefined]";
    }
    if (this === null) {
      return "[object Null]";
    }
    if (__vela_native("isArray", this)) {
      return "[object Array]";
    }
    switch (typeof this) {
      case "function":
        return "[object Function]";
      case "string":
        return "[object String]";
      case "number":
        return "[object Number]";
      case "boolean":
        return "[object Boolean]";
      case "symbol":
        return "[object Symbol]";
    }
    if (this instanceof Error) {
      return "[object Error]";
    }
    return "[object Object]";
  }
  toLocaleString() {
    return this.toString();
  }
  valueOf() {
    return this;
  }
  static assign(target, ...sources) {
    for (const source of sources) {
      if (source !== undefined && source !== null) {
        for (const key of __vela_native("keys", source)) {
          target[key] = source[key];
        }
        for (const key of __vela_native("ownSymbols", source)) {
          if ((__vela_native("propertyFlags", source, key) & 2) !== 0) {
            target[key] = source[key];
          }
        }
      }
    }
    return target;
  }
  static entries(value) {
    const out = [];
    for (const key of __vela_native("keys", value)) {
      out.push([key, value[key]]);
    }
    return out;
  }
  static freeze(value) {
    return __vela_native("restrict", value, 3);
  }
  static seal(value) {
    return __vela_native("restrict", value, 2);
  }
  static preventExtensions(value) {
    return __vela_native("restrict", value, 1);
  }
  static isFrozen(value) {
    return __vela_native("restricted", value, 3);
  }
  static isSealed(value) {
    return __vela_native("restricted", value, 2);
  }
  static isExtensible(value) {
    return !__vela_native("restricted", value, 1);
  }
  static defineProperty(target, key, descriptor) {
    if ((typeof target !== "object" && typeof target !== "function") || target === null) {
      throw new TypeError("Object.defineProperty called on a non-object");
    }
    if (typeof descriptor !== "object" || descriptor === null) {
      throw new TypeError("a property descriptor must be an object");
    }
    const old = __vela_native("propertyFlags", target, key);
    const had = old >= 0;
    if ("get" in descriptor || "set" in descriptor) {
      if ("value" in descriptor || "writable" in descriptor) {
        throw new TypeError("a property descriptor cannot have both an accessor and a value");
      }
      for (const name of ["get", "set"]) {
        if (name in descriptor && descriptor[name] !== undefined && typeof descriptor[name] !== "function") {
          throw new TypeError("a getter or setter must be a function");
        }
      }
      const which = ("get" in descriptor ? 1 : 0) | ("set" in descriptor ? 2 : 0);
      const enumerable = "enumerable" in descriptor ? (descriptor.enumerable ? 2 : 0) : had ? old & 2 : 0;
      const configurable = "configurable" in descriptor ? (descriptor.configurable ? 4 : 0) : had ? old & 4 : 0;
      return __vela_native("defineAccessor", target, key, descriptor.get, descriptor.set, which, enumerable | configurable);
    }
    const attribute = (name, bit) => {
      if (name in descriptor) {
        return descriptor[name] ? bit : 0;
      }
      return had ? old & bit : 0;
    };
    const flags = attribute("writable", 1) | attribute("enumerable", 2) | attribute("configurable", 4);
    const value = "value" in descriptor ? descriptor.value : had ? target[key] : undefined;
    return __vela_native("defineProperty", target, key, value, flags);
  }
  static defineProperties(target, descriptors) {
    for (const key of __vela_native("keys", descriptors)) {
      Object.defineProperty(target, key, descriptors[key]);
    }
    return target;
  }
  static getOwnPropertyDescriptor(target, key) {
    const flags = __vela_native("propertyFlags", target, key);
    if (flags < 0) {
      return undefined;
    }
    if ((flags & 8) !== 0) {
      const pair = __vela_native("accessorPair", target, key);
      return { get: pair[0], set: pair[1], enumerable: (flags & 2) !== 0, configurable: (flags & 4) !== 0 };
    }
    return {
      value: target[key],
      writable: (flags & 1) !== 0,
      enumerable: (flags & 2) !== 0,
      configurable: (flags & 4) !== 0,
    };
  }
  static getOwnPropertyNames(target) {
    return __vela_native("ownNames", target);
  }
  static getOwnPropertySymbols(target) {
    return __vela_native("ownSymbols", target);
  }
  static getPrototypeOf(value) {
    return __vela_native("prototypeOf", value);
  }
  static setPrototypeOf(target, proto) {
    if (target === undefined || target === null) {
      throw new TypeError("Object.setPrototypeOf called on null or undefined");
    }
    if (typeof target !== "object" && typeof target !== "function") {
      return target;
    }
    return __vela_native("setPrototype", target, proto);
  }
  static create(proto, descriptors) {
    const object = __vela_native("createObject", proto);
    if (descriptors !== undefined) {
      Object.defineProperties(object, descriptors);
    }
    return object;
  }
  static fromEntries(entries) {
    const out = {};
    for (const entry of entries) {
      out[entry[0]] = entry[1];
    }
    return out;
  }
  static keys(value) {
    return __vela_native("keys", value);
  }
  static values(value) {
    const out = [];
    for (const key of __vela_native("keys", value)) {
      out.push(value[key]);
    }
    return out;
  }
}
__vela_native("setIntrinsic", 10, Object.prototype);

// What every function inherits: `call`, `apply` and `bind`.
class Function {
  call(thisArg, ...args) {
    return __vela_call(this, thisArg, ...args);
  }
  apply(thisArg, args) {
    if (args === undefined || args === null) {
      return __vela_call(this, thisArg);
    }
    return __vela_call(this, thisArg, ...Array.from(args));
  }
  bind(thisArg, ...bound) {
    const target = this;
    const bound_ = (...args) => __vela_call(target, thisArg, ...bound, ...args);
    __vela_native("defineProperty", bound_, "name", "bound " + target.name, 4);
    const length = target.length - bound.length;
    __vela_native("defineProperty", bound_, "length", length > 0 ? length : 0, 4);
    return bound_;
  }
}
__vela_native("setIntrinsic", 9, Function.prototype);
// Made before `Function.prototype` was there.
__vela_native("classParent", Object, undefined);
__vela_native("classParent", Function, undefined);

// The registry `Symbol.for` keeps: a property of this function object.
function symbolRegistry() {}
symbolRegistry.byKey = __vela_native("createObject", null);

class Symbol {
  constructor(description) {
    if (this !== undefined) {
      throw new TypeError("Symbol is not a constructor");
    }
    if (description === undefined || typeof description === "string") {
      return __vela_native("newSymbol", description);
    }
    return __vela_native("newSymbol", String(description));
  }
  static for(key) {
    const name = String(key);
    const table = symbolRegistry.byKey;
    if (!(name in table)) {
      table[name] = Symbol(name);
    }
    return table[name];
  }
  static keyFor(symbol) {
    if (typeof symbol !== "symbol") {
      throw new TypeError(String(symbol) + " is not a symbol");
    }
    const description = __vela_native("symbolDescription", symbol);
    const table = symbolRegistry.byKey;
    return description !== undefined && table[description] === symbol ? description : undefined;
  }
  get description() {
    return __vela_native("symbolDescription", this);
  }
  toString() {
    const description = __vela_native("symbolDescription", this);
    return "Symbol(" + (description === undefined ? "" : description) + ")";
  }
  valueOf() {
    return this;
  }
}
__vela_native("classCall", Symbol, 1);
__vela_native("setIntrinsic", 11, Symbol.prototype);
__vela_native("defineProperty", Symbol, "iterator", Symbol("Symbol.iterator"), 0);

// Iterators. Their state lives under symbols the program never sees, not enumerable.
const iteratedSlot = Symbol("iterated");
const nextIndexSlot = Symbol("nextIndex");
const kindSlot = Symbol("kind");

function hide(target, key, value) {
  __vela_native("defineProperty", target, key, value, 1);
}

class IteratorBase {
  [Symbol.iterator]() {
    return this;
  }
}

// `[].values()`, `keys()`, `entries()`: kind 0, 1 and 2.
class ArrayIterator extends IteratorBase {
  constructor(items, kind) {
    super();
    hide(this, iteratedSlot, items);
    hide(this, nextIndexSlot, 0);
    hide(this, kindSlot, kind);
  }
  next() {
    const items = this[iteratedSlot];
    if (items === undefined) {
      return { value: undefined, done: true };
    }
    const index = this[nextIndexSlot];
    if (index >= items.length) {
      this[iteratedSlot] = undefined;
      return { value: undefined, done: true };
    }
    this[nextIndexSlot] = index + 1;
    const kind = this[kindSlot];
    const value = kind === 0 ? items[index] : kind === 1 ? index : [index, items[index]];
    return { value, done: false };
  }
}

// A string's code points.
class StringIterator extends IteratorBase {
  constructor(text) {
    super();
    hide(this, iteratedSlot, text);
    hide(this, nextIndexSlot, 0);
  }
  next() {
    const text = this[iteratedSlot];
    if (text === undefined) {
      return { value: undefined, done: true };
    }
    const index = this[nextIndexSlot];
    if (index >= text.length) {
      this[iteratedSlot] = undefined;
      return { value: undefined, done: true };
    }
    const first = text.charCodeAt(index);
    let size = 1;
    if (first >= 0xd800 && first <= 0xdbff && index + 1 < text.length) {
      const second = text.charCodeAt(index + 1);
      if (second >= 0xdc00 && second <= 0xdfff) {
        size = 2;
      }
    }
    this[nextIndexSlot] = index + size;
    return { value: text.slice(index, index + size), done: false };
  }
}

function describeIterable(value) {
  if (typeof value === "function") {
    return "a function";
  }
  if (typeof value === "object" && value !== null) {
    return "an object";
  }
  return String(value);
}

// GetIterator: what `for...of`, spread and array patterns call on what is not an array.
const getIterator = (value) => {
  const method = value === undefined || value === null ? undefined : value[Symbol.iterator];
  if (typeof method !== "function") {
    throw new TypeError(describeIterable(value) + " is not iterable");
  }
  const iterator = __vela_call(method, value);
  if (typeof iterator !== "function" && (typeof iterator !== "object" || iterator === null)) {
    throw new TypeError("Result of the Symbol.iterator method is not an object");
  }
  return iterator;
};

// Everything `value`'s iterator gives, in an array: spread and array patterns.
const iterableOf = (value) => {
  const iterator = getIterator(value);
  const out = [];
  for (;;) {
    const step = iterator.next();
    if (typeof step !== "function" && (typeof step !== "object" || step === null)) {
      throw new TypeError("Iterator result " + String(step) + " is not an object");
    }
    if (step.done) {
      return out;
    }
    out.push(step.value);
  }
};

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

// What `sort` compares by default: strings, with `undefined` last.
function defaultCompare(a, b) {
  if (a === undefined) {
    return b === undefined ? 0 : 1;
  }
  if (b === undefined) {
    return -1;
  }
  const x = "" + a;
  const y = "" + b;
  if (x < y) {
    return -1;
  }
  return x > y ? 1 : 0;
}

// A stable merge sort of `items` by `compare`, in place.
function mergeSort(items, compare) {
  const len = items.length;
  let from = items.slice();
  let to = items.slice();
  for (let width = 1; width < len; width = width * 2) {
    for (let start = 0; start < len; start = start + 2 * width) {
      const middle = start + width < len ? start + width : len;
      const end = start + 2 * width < len ? start + 2 * width : len;
      let i = start;
      let j = middle;
      let k = start;
      while (i < middle && j < end) {
        if (compare(from[j], from[i]) < 0) {
          to[k] = from[j];
          j++;
        } else {
          to[k] = from[i];
          i++;
        }
        k++;
      }
      while (i < middle) {
        to[k] = from[i];
        i++;
        k++;
      }
      while (j < end) {
        to[k] = from[j];
        j++;
        k++;
      }
    }
    const swap = from;
    from = to;
    to = swap;
  }
  for (let i = 0; i < len; i++) {
    items[i] = from[i];
  }
  return items;
}

// `array.flat(depth)` into `out`.
// `flat`: holes are skipped at every level.
function flatten(items, depth, out) {
  const holey = __vela_native("holey", items);
  for (let i = 0; i < items.length; i++) {
    if (holey && !(i in items)) {
      continue;
    }
    const item = items[i];
    if (depth > 0 && __vela_native("isArray", item)) {
      flatten(item, depth - 1, out);
    } else {
      out.push(item);
    }
  }
  return out;
}

class Error {
  constructor(message) {
    // Own, but not enumerable, and `stack` before `message`, as V8 makes them.
    __vela_native("defineProperty", this, "stack", "", 5);
    if (message !== undefined) {
      __vela_native("defineProperty", this, "message", "" + message, 5);
    }
    // Where the error was made: the frames below the constructors.
    this.stack = describe(this) + __vela_stack();
  }
  toString() {
    return describe(this);
  }
}
__vela_native("defineProperty", Error.prototype, "name", "Error", 5);
__vela_native("defineProperty", Error.prototype, "message", "", 5);

class TypeError extends Error {}
__vela_native("defineProperty", TypeError.prototype, "name", "TypeError", 5);

class RangeError extends Error {}
__vela_native("defineProperty", RangeError.prototype, "name", "RangeError", 5);

class ReferenceError extends Error {}
__vela_native("defineProperty", ReferenceError.prototype, "name", "ReferenceError", 5);

class SyntaxError extends Error {}
__vela_native("defineProperty", SyntaxError.prototype, "name", "SyntaxError", 5);

// `Error("x")` is `new Error("x")`.
for (const ErrorClass of [Error, TypeError, RangeError, ReferenceError, SyntaxError]) {
  __vela_native("classCall", ErrorClass, 2);
}

// `new cls(...args)`, for the classes above when called without `new`.
function construct(cls, ...args) {
  return new cls(...args);
}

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

class Boolean {
  constructor(value) {
    return !!value;
  }
}

class Number {
  // `Number()` is 0, `Number(undefined)` is NaN.
  constructor(...values) {
    return values.length === 0 ? 0 : toNumber(values[0]);
  }
  static isNaN(value) {
    return typeof value === "number" && value !== value;
  }
  static isFinite(value) {
    return typeof value === "number" && isFinite(value);
  }
  static isInteger(value) {
    return typeof value === "number" && isFinite(value) && __vela_native("trunc", value) === value;
  }
  static isSafeInteger(value) {
    return Number.isInteger(value) && __vela_native("abs", value) <= 9007199254740991;
  }
  toFixed(digits) {
    return __vela_native("toFixed", this, digits === undefined ? 0 : digits);
  }
  toString(radix) {
    return __vela_native("numberToString", this, radix);
  }
  valueOf() {
    return this;
  }
}
Number.MAX_SAFE_INTEGER = 9007199254740991;
Number.MIN_SAFE_INTEGER = -9007199254740991;
Number.MAX_VALUE = 1.7976931348623157e308;
Number.MIN_VALUE = 5e-324;
Number.EPSILON = 2.220446049250313e-16;
Number.POSITIVE_INFINITY = Infinity;
Number.NEGATIVE_INFINITY = -Infinity;
Number.NaN = NaN;
Number.parseInt = parseInt;
Number.parseFloat = parseFloat;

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

// Appends `source`'s elements to `out`; with `keepHoles`, a hole stays a hole.
function appendAll(out, source, keepHoles) {
  if (!keepHoles || !__vela_native("holey", source)) {
    for (let i = 0; i < source.length; i++) {
      out.push(source[i]);
    }
    return;
  }
  for (let i = 0; i < source.length; i++) {
    if (i in source) {
      out.push(source[i]);
    } else {
      out.length = out.length + 1;
    }
  }
}

// `to[at] = from[index]` when `present`, else a hole at `at`. `to` defaults to `from`.
function moveElement(from, index, at, present, to) {
  const target = to === undefined ? from : to;
  if (present) {
    target[at] = from[index];
  } else {
    delete target[at];
  }
}

// A copy with holes read as `undefined`, as the `to*` methods and `with` make.
function dense(items) {
  const out = [];
  for (let i = 0; i < items.length; i++) {
    out.push(items[i]);
  }
  return out;
}

class Array {
  constructor(...items) {
    if (items.length === 1 && typeof items[0] === "number") {
      const out = [];
      out.length = items[0];
      return out;
    }
    return items;
  }
  static isArray(value) {
    return __vela_native("isArray", value);
  }
  static of(...items) {
    return items;
  }
  static from(source, mapper, thisArg) {
    if (mapper !== undefined) {
      callback(mapper);
    }
    const out = [];
    if (source === undefined || source === null) {
      throw new TypeError("Array.from needs an array-like or iterable");
    }
    if (__vela_native("isArray", source)) {
      for (const item of source) {
        out.push(item);
      }
    } else if (typeof source === "string" || typeof source[Symbol.iterator] === "function") {
      for (const item of iterableOf(source)) {
        out.push(item);
      }
    } else {
      const len = toInteger(source.length);
      for (let i = 0; i < len; i++) {
        out.push(source[i]);
      }
    }
    if (mapper !== undefined) {
      for (let i = 0; i < out.length; i++) {
        out[i] = __vela_call(mapper, thisArg, out[i], i);
      }
    }
    return out;
  }
  values() {
    return new ArrayIterator(this, 0);
  }
  keys() {
    return new ArrayIterator(this, 1);
  }
  entries() {
    return new ArrayIterator(this, 2);
  }
  at(index) {
    const len = this.length;
    let i = toInteger(index);
    if (i < 0) {
      i += len;
    }
    return i < 0 || i >= len ? undefined : this[i];
  }
  concat(...parts) {
    const out = this.slice();
    for (const part of parts) {
      if (__vela_native("isArray", part)) {
        appendAll(out, part, true);
      } else {
        out.push(part);
      }
    }
    return out;
  }
  copyWithin(target, start, end) {
    const len = this.length;
    const to = relative(target, len, 0);
    const from = relative(start, len, 0);
    const last = relative(end, len, len);
    const items = this.slice(from, last);
    const holey = __vela_native("holey", items);
    for (let i = 0; i < items.length && to + i < len; i++) {
      moveElement(items, i, to + i, !holey || i in items, this);
    }
    return this;
  }
  every(test, thisArg) {
    callback(test);
    const holey = __vela_native("holey", this);
    for (let i = 0; i < this.length; i++) {
      if (holey && !(i in this)) {
        continue;
      }
      if (!__vela_call(test, thisArg, this[i], i, this)) {
        return false;
      }
    }
    return true;
  }
  fill(value, start, end) {
    const len = this.length;
    const last = relative(end, len, len);
    for (let i = relative(start, len, 0); i < last; i++) {
      this[i] = value;
    }
    return this;
  }
  filter(test, thisArg) {
    callback(test);
    const out = [];
    const holey = __vela_native("holey", this);
    for (let i = 0; i < this.length; i++) {
      if (holey && !(i in this)) {
        continue;
      }
      const item = this[i];
      if (__vela_call(test, thisArg, item, i, this)) {
        out.push(item);
      }
    }
    return out;
  }
  find(test, thisArg) {
    callback(test);
    for (let i = 0; i < this.length; i++) {
      if (__vela_call(test, thisArg, this[i], i, this)) {
        return this[i];
      }
    }
    return undefined;
  }
  findIndex(test, thisArg) {
    callback(test);
    for (let i = 0; i < this.length; i++) {
      if (__vela_call(test, thisArg, this[i], i, this)) {
        return i;
      }
    }
    return -1;
  }
  findLast(test, thisArg) {
    callback(test);
    for (let i = this.length - 1; i >= 0; i--) {
      if (__vela_call(test, thisArg, this[i], i, this)) {
        return this[i];
      }
    }
    return undefined;
  }
  findLastIndex(test, thisArg) {
    callback(test);
    for (let i = this.length - 1; i >= 0; i--) {
      if (__vela_call(test, thisArg, this[i], i, this)) {
        return i;
      }
    }
    return -1;
  }
  flat(depth) {
    return flatten(this, depth === undefined ? 1 : toInteger(depth), []);
  }
  flatMap(mapper, thisArg) {
    callback(mapper);
    const out = [];
    const holey = __vela_native("holey", this);
    for (let i = 0; i < this.length; i++) {
      if (holey && !(i in this)) {
        continue;
      }
      const mapped = __vela_call(mapper, thisArg, this[i], i, this);
      if (__vela_native("isArray", mapped)) {
        flatten(mapped, 0, out);
      } else {
        out.push(mapped);
      }
    }
    return out;
  }
  forEach(visit, thisArg) {
    callback(visit);
    const holey = __vela_native("holey", this);
    for (let i = 0; i < this.length; i++) {
      if (holey && !(i in this)) {
        continue;
      }
      __vela_call(visit, thisArg, this[i], i, this);
    }
  }
  // The VM joins arrays itself; it calls this one when an element is an object.
  join(separator) {
    const glue = separator === undefined ? "," : "" + separator;
    let out = "";
    for (let i = 0; i < this.length; i++) {
      if (i > 0) {
        out += glue;
      }
      const item = this[i];
      if (item !== undefined && item !== null) {
        out += String(item);
      }
    }
    return out;
  }
  lastIndexOf(search, position) {
    let i = position === undefined ? this.length - 1 : toInteger(position);
    if (i < 0) {
      i += this.length;
    }
    if (i >= this.length) {
      i = this.length - 1;
    }
    for (; i >= 0; i--) {
      if (this[i] === search && i in this) {
        return i;
      }
    }
    return -1;
  }
  map(mapper, thisArg) {
    callback(mapper);
    const out = [];
    if (__vela_native("holey", this)) {
      // Holes stay holes in the result.
      out.length = this.length;
      for (let i = 0; i < this.length; i++) {
        if (i in this) {
          out[i] = __vela_call(mapper, thisArg, this[i], i, this);
        }
      }
      return out;
    }
    for (let i = 0; i < this.length; i++) {
      out.push(__vela_call(mapper, thisArg, this[i], i, this));
    }
    return out;
  }
  reduce(reducer, ...initial) {
    callback(reducer);
    const holey = __vela_native("holey", this);
    let i = 0;
    let acc;
    if (initial.length > 0) {
      acc = initial[0];
    } else {
      while (holey && i < this.length && !(i in this)) {
        i++;
      }
      if (i >= this.length) {
        throw new TypeError("Reduce of empty array with no initial value");
      }
      acc = this[i];
      i++;
    }
    for (; i < this.length; i++) {
      if (holey && !(i in this)) {
        continue;
      }
      acc = reducer(acc, this[i], i, this);
    }
    return acc;
  }
  reduceRight(reducer, ...initial) {
    callback(reducer);
    const holey = __vela_native("holey", this);
    let i = this.length - 1;
    let acc;
    if (initial.length > 0) {
      acc = initial[0];
    } else {
      while (holey && i >= 0 && !(i in this)) {
        i--;
      }
      if (i < 0) {
        throw new TypeError("Reduce of empty array with no initial value");
      }
      acc = this[i];
      i--;
    }
    for (; i >= 0; i--) {
      if (holey && !(i in this)) {
        continue;
      }
      acc = reducer(acc, this[i], i, this);
    }
    return acc;
  }
  reverse() {
    if (__vela_native("holey", this)) {
      for (let i = 0, j = this.length - 1; i < j; i++, j--) {
        const lower = i in this;
        const upper = j in this;
        const swap = this[i];
        moveElement(this, j, i, upper);
        if (lower) {
          this[j] = swap;
        } else {
          delete this[j];
        }
      }
      return this;
    }
    for (let i = 0, j = this.length - 1; i < j; i++, j--) {
      const swap = this[i];
      this[i] = this[j];
      this[j] = swap;
    }
    return this;
  }
  shift() {
    if (this.length === 0) {
      return undefined;
    }
    const first = this[0];
    const holey = __vela_native("holey", this);
    for (let i = 1; i < this.length; i++) {
      moveElement(this, i, i - 1, !holey || i in this);
    }
    this.length = this.length - 1;
    return first;
  }
  some(test, thisArg) {
    callback(test);
    const holey = __vela_native("holey", this);
    for (let i = 0; i < this.length; i++) {
      if (holey && !(i in this)) {
        continue;
      }
      if (__vela_call(test, thisArg, this[i], i, this)) {
        return true;
      }
    }
    return false;
  }
  sort(compare) {
    if (compare !== undefined && typeof compare !== "function") {
      throw new TypeError("The comparison function must be either a function or undefined");
    }
    const order = compare === undefined ? defaultCompare : compare;
    if (!__vela_native("holey", this)) {
      return mergeSort(this, order);
    }
    // Holes go last, after `undefined`s, and stay holes.
    const present = [];
    for (let i = 0; i < this.length; i++) {
      if (i in this) {
        present.push(this[i]);
      }
    }
    mergeSort(present, order);
    for (let i = 0; i < this.length; i++) {
      if (i < present.length) {
        this[i] = present[i];
      } else {
        delete this[i];
      }
    }
    return this;
  }
  splice(start, deleteCount, ...items) {
    const len = this.length;
    const from = relative(start, len, 0);
    let count = deleteCount === undefined ? len - from : toInteger(deleteCount);
    if (count < 0) {
      count = 0;
    }
    if (count > len - from) {
      count = len - from;
    }
    const removed = this.slice(from, from + count);
    const tail = this.slice(from + count);
    this.length = from;
    for (const item of items) {
      this.push(item);
    }
    appendAll(this, tail, true);
    return removed;
  }
  toReversed() {
    return dense(this).reverse();
  }
  toSorted(compare) {
    return dense(this).sort(compare);
  }
  toSpliced(start, deleteCount, ...items) {
    const copy = dense(this);
    copy.splice(start, deleteCount === undefined ? copy.length : deleteCount, ...items);
    return copy;
  }
  toString() {
    return this.join(",");
  }
  unshift(...items) {
    const rest = this.slice();
    this.length = 0;
    for (const item of items) {
      this.push(item);
    }
    appendAll(this, rest, true);
    return this.length;
  }
  with(index, value) {
    const len = this.length;
    let i = toInteger(index);
    if (i < 0) {
      i += len;
    }
    if (i < 0 || i >= len) {
      throw new RangeError("Invalid index : " + index);
    }
    const copy = dense(this);
    copy[i] = value;
    return copy;
  }
}



// Arrays iterate their values, as `values()` does: the same function.
__vela_native("defineProperty", Array.prototype, Symbol.iterator, Array.prototype.values, 5);

// `String(x)`, `Number(x)`, `Boolean(x)` and `Array(n)` run their constructors.
for (const Callable of [Boolean, Number, String, Array]) {
  __vela_native("classCall", Callable, 1);
}

__vela_intrinsics(
  Error,
  TypeError,
  RangeError,
  ReferenceError,
  Array.prototype,
  String.prototype,
  Number.prototype,
  objectOperator,
  construct,
  Function.prototype,
);
