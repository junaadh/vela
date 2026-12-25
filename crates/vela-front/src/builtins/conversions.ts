// Conversions and argument checks the other builtins share.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// ToString. A symbol is a TypeError.
function stringOf(value: unknown): string {
  if (typeof value === "string") return value;
  return __vela_native("toString", toPrimitive(value, true));
}

// `value` as an error message shows it, and what `String(value)` gives: ToString,
// but a symbol is `"Symbol(desc)"`.
function shownText(value: unknown): string {
  return typeof value === "symbol" ? symbolText(value) : stringOf(value);
}

// SpeciesConstructor, from the object's `constructor`: the constructor its
// `[Symbol.species]` names, else `fallback`.
function speciesOf(constructor: unknown, fallback: unknown): unknown {
  if (constructor === undefined) {
    return fallback;
  }
  if (!isObject(constructor)) {
    throw new TypeError("The .constructor property is not an object");
  }
  const S = (constructor as Properties)[Symbol.species];
  if (S === undefined || S === null) {
    return fallback;
  }
  if (!isConstructor(S)) {
    throw new TypeError("object.constructor[Symbol.species] is not a constructor");
  }
  return S;
}

// "Name: message", as `Error.prototype.toString` gives it.
// Anything with a `name` and `message` reads as an error here.
interface ErrorLike {
  name?: unknown;
  message?: unknown;
}

function describe(error: ErrorLike): string {
  const name = error.name;
  const label = name === undefined ? "Error" : stringOf(name);
  const message = error.message;
  const text = message === undefined ? "" : stringOf(message);
  if (label === "") {
    return text;
  }
  if (text === "") {
    return label;
  }
  return label + ": " + text;
}

// A callback argument, which must be a function before anything runs.
// Anything callable, as `callback` checks it.
type Callable = (...args: any[]) => unknown;

function callback(fn: unknown): asserts fn is Callable {
  if (typeof fn !== "function") {
    throw new TypeError(shownValue(fn) + " is not a function");
  }
}

// As `callback`, in V8's words for a typed array's methods.
function typedCallback(fn: unknown): asserts fn is Callable {
  if (typeof fn !== "function") {
    throw new TypeError(shownReceiver(fn) + " is not a function");
  }
}

// What `Object.groupBy` and `Map.groupBy` refuse.
function groupArguments(items: unknown, keyOf: unknown, owner: string): asserts keyOf is Callable {
  if (items === null || items === undefined) {
    throw new TypeError(owner + ".groupBy called on null or undefined");
  }
  typedCallback(keyOf);
}

// `Number(value)` and the conversions built on it.
function toNumber(value: unknown): number {
  if (typeof value === "number") return value;
  return __vela_native("toNumber", toPrimitive(value, false));
}

// How V8 names a value that is not a function: "number 1", "object null", "object".
function shownValue(value: unknown): string {
  const kind = typeof value;
  if (value === null) {
    return "object null";
  }
  if (kind === "number" || kind === "boolean") {
    return kind + " " + __vela_native("toString", value);
  }
  if (kind === "string") {
    return 'string "' + value + '"';
  }
  return kind;
}

// The error of `call` or `apply` (`method`) on `value`, which is no function.
function calledOnNoFunction(method: string, value: unknown): TypeError {
  const kind = value === undefined || value === null ? shownReceiver(value) : (typeof value === "object" ? "an " : "a ") + typeof value;
  return new TypeError("Function.prototype." + method + " was called on " + shownReceiver(value) + ", which is " + kind + " and not a function");
}

// How V8 shows a value it names nothing of: `5`, `#<Point>`, a function's source.
function shownReceiver(value: unknown): string {
  return describeReceiver(value);
}

// Whether `value` is a primitive: what a conversion method must return.
// What ToPrimitive gives.
type Primitive = string | number | boolean | symbol | null | undefined;

function isPrimitive(value: unknown): value is Primitive {
  return value === null || (typeof value !== "object" && typeof value !== "function");
}

// ToPrimitive: an object as the primitive its `[Symbol.toPrimitive](hint)` gives, else
// its `valueOf` or `toString`, tried in that order, or the other way round when a
// string is wanted; with neither (`Object.create(null)`), a TypeError. `hint` is `"default"` for `+` and `==`, else what
// `preferString` says.
function toPrimitive(value: unknown, preferString: boolean, hint?: string): Primitive {
  if ((typeof value !== "object" && typeof value !== "function") || value === null) {
    return value as Primitive;
  }
  const exotic = (value as Properties)[Symbol.toPrimitive];
  if (exotic !== undefined && exotic !== null) {
    if (typeof exotic !== "function") {
      throw new TypeError(shownValue(exotic) + " is not a function");
    }
    const result = __vela_call(exotic, value, hint !== undefined ? hint : preferString ? "string" : "number");
    if (isPrimitive(result)) {
      return result;
    }
    throw new TypeError("Cannot convert object to primitive value");
  }
  // Each is read once, just before its call.
  const first: unknown = preferString ? value.toString : value.valueOf;
  if (typeof first === "function") {
    const result = __vela_call(first, value);
    if (isPrimitive(result)) {
      return result;
    }
  }
  return toPrimitiveRest(value, preferString);
}

// The second method of OrdinaryToPrimitive, after the first returned an object.
function toPrimitiveRest(value: unknown, preferString: boolean): Primitive {
  const second: unknown = preferString ? (value as Properties).valueOf : (value as Properties).toString;
  if (typeof second === "function") {
    const result = __vela_call(second, value);
    if (isPrimitive(result)) {
      return result;
    }
  }
  throw new TypeError("Cannot convert object to primitive value");
}

// An operator with an object operand: the VM calls this instead, with the operator's
// code (`operator_operands` in vela-vm) and the operands. Each object converts through
// `valueOf` or `toString`, left first; the operator applies to the primitives.
// A template literal's substitution: ToString, which asks an object for a primitive
// with the hint "string" (an addition's would be "default").
// (A `const`, so the compiler can reach it: see `%template_part`.)
const templateString = (value: unknown): string => {
  if (typeof value === "string") {
    return value;
  }
  if (typeof value === "symbol") {
    throw new TypeError("Cannot convert a Symbol value to a string");
  }
  return "" + (toPrimitive(value, true, "string") as string);
};

// The same for a part of a template literal, but a primitive stays as it is: joining the
// parts converts it.
const templatePart = (value: unknown): unknown => {
  const type = typeof value;
  return type === "object" || type === "function" || type === "symbol" ? templateString(value) : value;
};

function objectOperator(op: number, a: unknown, b: unknown): unknown {
  // The operators apply to whatever primitives these are, as JavaScript does: `any`
  // here is the point, not a gap.
  const hint = op === 0 || op === 8 ? "default" : "number";
  const x: any = toPrimitive(a, false, hint);
  if (op === 9) {
    return -x;
  }
  if (op === 10) {
    return ~x;
  }
  // `+x`, ToNumeric, and the steps of `x++` and `x--` (in the BigInt's own type).
  if (op === 17) {
    return +x;
  }
  if (op === 18) {
    return typeof x === "bigint" ? x : +x;
  }
  if (op === 19) {
    return typeof x === "bigint" ? x + 1n : +x + 1;
  }
  if (op === 20) {
    return typeof x === "bigint" ? x - 1n : +x - 1;
  }
  const y: any = toPrimitive(b, false, hint);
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
    // `a > b` and `a >= b`: `a` converted first, then compared as `b < a` and `b <= a`.
    case 21:
      return x > y;
    case 22:
      return x >= y;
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

// ToPropertyKey: a symbol stays a symbol, anything else becomes its string.
function toPropertyKey(value: unknown): string | symbol {
  const key = toPrimitive(value, true);
  return typeof key === "symbol" ? key : stringOf(key);
}
__vela_native("setIntrinsic", 95, toPropertyKey);

// CopyDataProperties: `{ ...source }` and object rest, when `source` has getters (the
// VM copies plain data itself). Own enumerable keys in order, then symbols, each read
// through `source[key]`, so getters run; `excluded` names stay out.
function copyDataProperties(target: Properties, source: unknown, excluded: string[]): Properties {
  if (source === undefined || source === null) {
    return target;
  }
  const from = source as Properties;
  for (const key of allOwnKeys(source)) {
    if (typeof key === "string" && excluded.includes(key)) continue;
    const flags = ownFlags(source, key);
    if (flags >= 0 && (flags & 2) !== 0) __vela_native("defineProperty", target, key, from[key], 7);
  }
  return target;
}
__vela_native("setIntrinsic", 12, copyDataProperties);

// An integer from an optional position argument, as `slice` and `at` read them.
function toInteger(value: unknown): number {
  const n = toNumber(value);
  if (n !== n) {
    return 0;
  }
  return __vela_native("trunc", n);
}

// Integer `n` clamped to [0, len].
function within(n: number, len: number): number {
  return n < 0 ? 0 : n > len ? len : n;
}

// A relative position: negative counts from `len`, clamped to [0, len].
function relative(value: unknown, len: number, fallback: number): number {
  if (value === undefined) {
    return fallback;
  }
  const n = toInteger(value);
  if (n < 0) {
    return len + n < 0 ? 0 : len + n;
  }
  return n > len ? len : n;
}

// A position argument (`slice`'s start, `indexOf`'s fromIndex) with an object converted
// to a number (`valueOf`, `toString`): the VM's fast paths take the rest.
function position<T>(value: T): T | number {
  return (typeof value === "object" && value !== null) || typeof value === "function" ? +(value as unknown as number) : value;
}
