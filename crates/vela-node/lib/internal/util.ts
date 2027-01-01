// Ported from Node.js v26.12.1, lib/internal/util.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and host functions where Node calls into C++.
// So far what the ported modules use; the rest comes with the modules that need it.

import assert from 'node:internal/assert';
import { isErrorStackTraceLimitWritable, uvErrmapGet, uvGetErrorMap } from 'node:internal/errors';
import { signals as osSignals } from 'vela:node/os';
import {
  getErrorMessage as uvGetErrorMessage,
} from 'vela:node/uv';
import { handleType, platform as hostPlatform, sleep as hostSleep } from 'vela:node/process';

const {
  ArrayPrototypePush,
  Error,
  ErrorCaptureStackTrace,
  FunctionPrototypeSymbolHasInstance,
  NumberParseInt,
  ObjectDefineProperties,
  ObjectDefineProperty,
  ObjectFreeze,
  ObjectGetOwnPropertyDescriptor,
  ObjectGetOwnPropertyDescriptors,
  ObjectGetPrototypeOf,
  ObjectKeys,
  ObjectSetPrototypeOf,
  ObjectValues,
  Promise,
  ReflectApply,
  ReflectConstruct,
  ReflectGet,
  RegExpPrototypeExec,
  RegExpPrototypeSymbolReplace,
  RegExpPrototypeSymbolSplit,
  SafeSet,
  SafeWeakRef,
  StringPrototypeIncludes,
  StringPrototypeReplace,
  StringPrototypeSlice,
  StringPrototypeToLowerCase,
  StringPrototypeToUpperCase,
  Symbol,
  SymbolFor,
  SymbolPrototypeGetDescription,
  ObjectPrototypeHasOwnProperty,
  SymbolToStringTag,
  SafeWeakSet,
  Boolean,
} = primordials;

// Proxies that stand for exotic objects of Node's own (`Storage`): `inspect` and
// `structuredClone` take them as the objects they are to a program.
const exoticProxies = new SafeWeakSet<object>();

const { isNativeError, isPromise } = internalBinding('types');

// Vela: the host's, as this module is run before `process.platform` is set.
const isWindows: boolean = hostPlatform() === 'win32';
const isMacOS: boolean = hostPlatform() === 'darwin';

const customInspectSymbol: unique symbol = SymbolFor('nodejs.util.inspect.custom') as never;

/**
 * Move the "slow cases" to a separate function to make sure this function gets
 * inlined properly. That prioritizes the common case.
 * @param {unknown} enc
 * @returns {string | undefined} Returns undefined if there is no match.
 */
function normalizeEncoding(enc: unknown): string | undefined {
  if (enc == null || enc === 'utf8' || enc === 'utf-8') return 'utf8';
  return slowCases(enc as string);
}

function slowCases(enc: string): string | undefined {
  switch (enc.length) {
    case 4:
      if (enc === 'UTF8') return 'utf8';
      if (enc === 'ucs2' || enc === 'UCS2') return 'utf16le';
      enc = StringPrototypeToLowerCase(enc);
      if (enc === 'utf8') return 'utf8';
      if (enc === 'ucs2') return 'utf16le';
      break;
    case 3:
      if (enc === 'hex' || enc === 'HEX' ||
      StringPrototypeToLowerCase(enc) === 'hex')
        return 'hex';
      break;
    case 5:
      if (enc === 'ascii') return 'ascii';
      if (enc === 'ucs-2') return 'utf16le';
      if (enc === 'UTF-8') return 'utf8';
      if (enc === 'ASCII') return 'ascii';
      if (enc === 'UCS-2') return 'utf16le';
      enc = StringPrototypeToLowerCase(enc);
      if (enc === 'utf-8') return 'utf8';
      if (enc === 'ascii') return 'ascii';
      if (enc === 'ucs-2') return 'utf16le';
      break;
    case 6:
      if (enc === 'base64') return 'base64';
      if (enc === 'latin1' || enc === 'binary') return 'latin1';
      if (enc === 'BASE64') return 'base64';
      if (enc === 'LATIN1' || enc === 'BINARY') return 'latin1';
      enc = StringPrototypeToLowerCase(enc);
      if (enc === 'base64') return 'base64';
      if (enc === 'latin1' || enc === 'binary') return 'latin1';
      break;
    case 7:
      if (enc === 'utf16le' || enc === 'UTF16LE' ||
      StringPrototypeToLowerCase(enc) === 'utf16le')
        return 'utf16le';
      break;
    case 8:
      if (enc === 'utf-16le' || enc === 'UTF-16LE' ||
      StringPrototypeToLowerCase(enc) === 'utf-16le')
        return 'utf16le';
      break;
    case 9:
      if (enc === 'base64url' || enc === 'BASE64URL' ||
      StringPrototypeToLowerCase(enc) === 'base64url')
        return 'base64url';
      break;
    default:
      if (enc === '') return 'utf8';
  }
}

function isError(e: unknown): e is Error {
  // An error could be an instance of Error while not being a native error
  // or could be from a different realm and not be instance of Error but still
  // be a native error.
  return isNativeError(e) || FunctionPrototypeSymbolHasInstance(Error, e);
}

const kEmptyObject: Readonly<object> = ObjectFreeze({ __proto__: null });

const kEnumerableProperty: PropertyDescriptor = ObjectFreeze({
  __proto__: null,
  enumerable: true,
});

/** Node's `kEnumerableProperty` on each of `names` that `owner` has. */
function makeEnumerable(owner: object, names: readonly string[]): void {
  for (let i = 0; i < names.length; i++) {
    if (ObjectPrototypeHasOwnProperty(owner, names[i])) {
      ObjectDefineProperty(owner, names[i], kEnumerableProperty);
    }
  }
}

/** A class's `Symbol.toStringTag` on its prototype, as Web IDL has it: configurable only. */
function defineToStringTag(constructor: { prototype: object }, tag: string): void {
  ObjectDefineProperty(constructor.prototype, SymbolToStringTag, {
    __proto__: null,
    value: tag,
    writable: false,
    enumerable: false,
    configurable: true,
  });
}

/** The nearest named `constructor` along `obj`'s prototype chain, or null. */
function getConstructorOf(obj: object | null): Function | null {
  while (obj) {
    const descriptor = ObjectGetOwnPropertyDescriptor(obj, 'constructor');
    if (descriptor !== undefined &&
        typeof descriptor.value === 'function' &&
        descriptor.value.name !== '') {
      return descriptor.value;
    }

    obj = ObjectGetPrototypeOf(obj);
  }

  return null;
}

// Vela: Node runs these with a RegExp from a fresh realm (`getCrossRealmRegex`), so a
// program's changes to RegExp.prototype cannot reach them. Vela has no second realm; the
// primordial is the method as it was before any program ran.
function SideEffectFreeRegExpPrototypeSymbolReplace(regex: RegExp, string: string, replacement: string): string {
  return RegExpPrototypeSymbolReplace(regex, string, replacement);
}

function SideEffectFreeRegExpPrototypeExec(regex: RegExp, string: string): RegExpExecArray | null {
  return RegExpPrototypeExec(regex, string);
}

function SideEffectFreeRegExpPrototypeSymbolSplit(regex: RegExp, string: string, limit?: number): string[] {
  return RegExpPrototypeSymbolSplit(regex, string, limit);
}

/** Node's `decorateErrorStack`: put a syntax error's source and caret above its stack, once. */
function decorateErrorStack(err: unknown): void {
  if (isError(err)) internalBinding('util').decorateErrorStack(err);
}

/** Node's `DOMException` (internal/per_context/domexception). */
type DOMExceptionConstructor = typeof import('node:internal/per_context/domexception').DOMException;

let _DOMException: DOMExceptionConstructor | undefined;
// Vela: Node's `internalBinding('messaging').DOMException` is the class of
// internal/per_context/domexception, required here.
const lazyDOMExceptionClass = (): DOMExceptionConstructor => {
  _DOMException ??= require('node:internal/per_context/domexception').DOMException;
  return _DOMException;
};

const lazyDOMException = (message: string, name: string): Error => {
  const DOMException = lazyDOMExceptionClass();
  if (isErrorStackTraceLimitWritable()) {
    const limit = Error.stackTraceLimit;
    Error.stackTraceLimit = 0;
    const ex = new DOMException(message, name);
    Error.stackTraceLimit = limit;
    ErrorCaptureStackTrace(ex, lazyDOMException);
    return ex;
  }
  return new DOMException(message, name);
};

declare function __vela_native<T>(
  name: 'defineAccessor',
  target: T,
  key: PropertyKey,
  get: unknown,
  set: unknown,
  which: number,
  flags: number,
): T;

/**
 * Node's `internalBinding('util').defineLazyProperties`: each of `keys` on `target`,
 * read from the module `load` gives the first time it is asked for. Vela: `load` stands
 * for Node's module id, as built-ins require only literal names. The property is a lazy
 * data property (EXPORT), as Node's C++ makes it: `getOwnPropertyDescriptor` reports a
 * value, writable, and the enumerable and configurable flags.
 */
function defineLazyProperties(target: object, load: () => object, keys: string[], enumerable = true): void {
  for (let i = 0; i < keys.length; i++) {
    const key = keys[i];
    function materialize(value: unknown): void {
      ObjectDefineProperty(target, key, {
        __proto__: null,
        writable: true,
        enumerable,
        configurable: true,
        value,
      });
    }
    function set(this: unknown, value: unknown): void {
      const receiver: unknown = this;
      if (receiver !== target && receiver !== undefined && receiver !== null &&
          (typeof receiver === 'object' || typeof receiver === 'function')) {
        // Assignment through another receiver (`Object.create(globalThis).Blob = 1`,
        // `Reflect.set` with a receiver) defines on that receiver.
        ObjectDefineProperty(receiver as object, key, {
          __proto__: null,
          writable: true,
          enumerable: true,
          configurable: true,
          value,
        });
        return;
      }
      materialize(value);
    }
    ObjectDefineProperty(set, 'name', {
      __proto__: null,
      value: `set ${key}`,
    });
    function get(): unknown {
      // A read during the module's own init sees a missing export. Do not freeze
      // that `undefined` onto the global; the next read loads the finished module.
      const value = ReflectGet(load(), key);
      if (value !== undefined) materialize(value);
      return value;
    }
    ObjectDefineProperty(get, 'name', {
      __proto__: null,
      value: `get ${key}`,
    });
    __vela_native('defineAccessor', target, key, get, set, 3, 16 | 4 | (enumerable ? 2 : 0));
  }
}

// Node's `internalBinding('string_decoder').encodings`, in the order of src/node.h's
// `enum encoding`: each encoding's number, as the buffer bindings take it.
const encodings = ['ascii', 'utf8', 'base64', 'utf16le', 'latin1', 'hex', 'buffer', 'base64url'];
// Vela: Node's `{ __proto__: null }`, which TypeScript would read as a property.
const encodingsMap: Record<string, number> = {};
ObjectSetPrototypeOf(encodingsMap, null);
for (let i = 0; i < encodings.length; ++i)
  encodingsMap[encodings[i]] = i;

// Used by the buffer module to capture an internal reference to the
// default isEncoding implementation, just in case userland overrides it.
const kIsEncodingSymbol: symbol = Symbol('kIsEncodingSymbol');

const colorRegExp = /\x1b\[\d\d?m/g; // eslint-disable-line no-control-regex

function removeColors(str: string): string {
  return StringPrototypeReplace(str, colorRegExp, '');
}

// The built-in Array#join is slower in v8 6.0
function join(output: readonly unknown[], separator: string): string {
  let str = '';
  if (output.length !== 0) {
    const lastIndex = output.length - 1;
    for (let i = 0; i < lastIndex; i++) {
      // It is faster not to use a template string here
      str += output[i];
      str += separator;
    }
    str += output[lastIndex];
  }
  return str;
}

// Keep a list of deprecation codes that have been warned on so we only warn on
// each one once.
const codesWarned = new SafeSet<string>();

/** Node's `require('internal/validators')` (lazily: validators imports this module). */
type InternalValidators = typeof import('node:internal/validators');

let validators: InternalValidators | undefined;
function lazyValidators(): InternalValidators {
  validators ??= require('node:internal/validators');
  return validators;
}

/** Emits a deprecation (or experimental) warning the first time it is called. */
type DeprecationWarningEmitter = (arg?: unknown) => void;

function getDeprecationWarningEmitter(
  code: string | undefined,
  msg: string,
  deprecated: Function | undefined,
  useEmitSync?: boolean,
  shouldEmitWarning: (arg?: unknown) => boolean = () => true,
): DeprecationWarningEmitter {
  let warned = false;
  return function(arg) {
    if (!warned && shouldEmitWarning(arg)) {
      warned = true;
      if (code === 'ExperimentalWarning') {
        process.emitWarning(msg, code, deprecated);
      } else if (code !== undefined) {
        if (!codesWarned.has(code)) {
          const emitWarning = useEmitSync ?
            require('node:internal/process/warning').emitWarningSync :
            process.emitWarning;
          emitWarning(msg, 'DeprecationWarning', code, deprecated);
          codesWarned.add(code);
        }
      } else {
        process.emitWarning(msg, 'DeprecationWarning', deprecated);
      }
    }
  };
}

/** A function as `deprecate` takes one: called, or constructed, with any arguments. */
type DeprecatableFunction = (...args: never[]) => unknown;

/** What `deprecate` returns for `F`: a function called (and constructed) as `F` is. */
type DeprecatedFunction<F extends DeprecatableFunction> = (...args: Parameters<F>) => ReturnType<F>;

// Mark that a method should not be used.
// Returns a modified function which warns once by default.
// If --no-deprecation is set, then it is a no-op.
/** `new target(...args)` for a class that was called, with the warning about that. */
function deprecateInstantiation<A extends unknown[], T>(target: new (...args: A) => T, code: string, ...args: A): T {
  getDeprecationWarningEmitter(
    code, `Instantiating ${target.name} without the 'new' keyword has been deprecated.`, target,
  )();
  return ReflectConstruct(target, args) as T;
}

function deprecateProperty(key: string, msg: string, code?: string, isPendingDeprecation?: () => boolean) {
  const emitDeprecationWarning = getDeprecationWarningEmitter(
    code, msg, undefined, false, isPendingDeprecation,
  );
  return (options: object): void => {
    if (key in options) {
      emitDeprecationWarning();
    }
  };
}

function deprecate<F extends DeprecatableFunction>(
  fn: F,
  msg: string,
  code?: string,
  useEmitSync?: boolean,
  modifyPrototype = true,
): DeprecatedFunction<F> {
  // Lazy-load to avoid a circular dependency.
  // Vela: the module held in a declared binding, as TypeScript needs to call an assertion.
  const validators: typeof import('node:internal/validators') = lazyValidators();
  if (code !== undefined)
    validators.validateString(code, 'code');

  const emitDeprecationWarning = getDeprecationWarningEmitter(
    code, msg, deprecated, useEmitSync,
  );

  function deprecated(this: unknown, ...args: Parameters<F>): ReturnType<F> {
    if (!process.noDeprecation) {
      emitDeprecationWarning();
    }
    if (new.target) {
      return ReflectConstruct(fn, args, new.target);
    }
    return ReflectApply(fn, this, args);
  }

  if (modifyPrototype) {
    // The wrapper will keep the same prototype as fn to maintain prototype chain
    // Modifying the prototype does alter the object chains, and as observed in
    // most cases, it slows the code.
    ObjectSetPrototypeOf(deprecated, fn);
    if (fn.prototype) {
      // Setting this (rather than using Object.setPrototype, as above) ensures
      // that calling the unwrapped constructor gives an instanceof the wrapped
      // constructor.
      deprecated.prototype = fn.prototype;
    }

    ObjectDefineProperty(deprecated, 'length', {
      __proto__: null,
      ...ObjectGetOwnPropertyDescriptor(fn, 'length'),
    });
  }

  return deprecated;
}

function isPendingDeprecation(): boolean {
  const { getOptionValue } = require('node:internal/options') as typeof import('node:internal/options');
  return Boolean(getOptionValue('--pending-deprecation')) &&
    !Boolean(getOptionValue('--no-deprecation'));
}

// Warns only when `--pending-deprecation` is on. `length` is the wrapped function's.
function pendingDeprecate<F extends DeprecatableFunction>(
  fn: F,
  msg?: string,
  code?: string,
): DeprecatedFunction<F> {
  const emitDeprecationWarning = getDeprecationWarningEmitter(
    code, msg ?? '', deprecated, false, isPendingDeprecation,
  );

  function deprecated(this: unknown, ...args: Parameters<F>): ReturnType<F> {
    emitDeprecationWarning();
    return ReflectApply(fn, this, args) as ReturnType<F>;
  }

  ObjectDefineProperty(deprecated, 'length', {
    __proto__: null,
    ...ObjectGetOwnPropertyDescriptor(fn, 'length'),
  });

  return deprecated;
}

let signalsByName: Record<string, number> | undefined;
/** Node's `internalBinding('constants').os.signals`, from the host. */
function getSignals(): Record<string, number> {
  return signalsByName ??= ObjectSetPrototypeOf(osSignals(), null) as Record<string, number>;
}

let signalsToNamesMapping: Record<number, string> | undefined;
function getSignalsToNamesMapping(): Record<number, string> {
  if (signalsToNamesMapping !== undefined)
    return signalsToNamesMapping;

  signalsToNamesMapping = { __proto__: null } as Record<number, string>;
  const signals = getSignals();
  for (const key in signals) {
    signalsToNamesMapping[signals[key]] = key;
  }

  return signalsToNamesMapping;
}

function convertToValidSignal(signal: string | number): number {
  if (typeof signal === 'number' && getSignalsToNamesMapping()[signal])
    return signal;

  if (typeof signal === 'string') {
    const signalName = getSignals()[StringPrototypeToUpperCase(signal)];
    if (signalName) return signalName;
  }

  const { ERR_UNKNOWN_SIGNAL } = (require('node:internal/errors') as typeof import('node:internal/errors')).codes;
  throw new ERR_UNKNOWN_SIGNAL(signal);
}

function convertProcessSignalToExitCode(signalCode: string): number {
  const signals = getSignals();
  // Lazy-load to avoid a circular dependency.
  lazyValidators().validateOneOf(signalCode, 'signalCode', ObjectKeys(signals));

  // POSIX standard: exit code for signal termination is 128 + signal number.
  return 128 + signals[signalCode];
}

function getSystemErrorMessage(err: number): string {
  return uvGetErrorMessage(err);
}

function getSystemErrorName(err: number): string {
  const entry = uvErrmapGet(err);
  return entry ? entry[0] : `Unknown system error ${err}`;
}

function getSystemErrorMap(): Map<number, [name: string, message: string]> {
  return uvGetErrorMap();
}

const kCustomPromisifiedSymbol: unique symbol =
  SymbolFor('nodejs.util.promisify.custom') as typeof kCustomPromisifiedSymbol;
const kCustomPromisifyArgsSymbol: unique symbol =
  Symbol('customPromisifyArgs') as typeof kCustomPromisifyArgsSymbol;

/** A function `promisify` makes a promise of: one taking a callback last, or one with its own promise version. */
interface Promisifiable {
  (...args: never[]): unknown;
  /** The promise version to use (`util.promisify.custom`). */
  [kCustomPromisifiedSymbol]?: Promisified;
  /** Names for the callback's results when there is more than one (`fs.read`'s). */
  [kCustomPromisifyArgsSymbol]?: readonly string[];
}

/** What `promisify` returns: the function, with a promise in place of the callback. */
type Promisified = (...args: unknown[]) => Promise<unknown>;

function promisify(original: Promisifiable): Promisified {
  // Lazy-load to avoid a circular dependency.
  // Vela: the module held in a declared binding, as TypeScript needs to call an assertion.
  const validators: typeof import('node:internal/validators') = lazyValidators();
  const validateFunction: typeof validators.validateFunction = validators.validateFunction;

  validateFunction(original, 'original');

  if (original[kCustomPromisifiedSymbol]) {
    const fn = original[kCustomPromisifiedSymbol];

    validateFunction(fn, 'util.promisify.custom');

    return ObjectDefineProperty(fn, kCustomPromisifiedSymbol, {
      __proto__: null,
      value: fn, enumerable: false, writable: false, configurable: true,
    });
  }

  // Names to create an object from in case the callback receives multiple
  // arguments, e.g. ['bytesRead', 'buffer'] for fs.read.
  const argumentNames = original[kCustomPromisifyArgsSymbol];

  function fn(this: unknown, ...args: unknown[]): Promise<unknown> {
    return new Promise((resolve, reject) => {
      ArrayPrototypePush(args, (err: unknown, ...values: unknown[]) => {
        if (err) {
          return reject(err);
        }
        if (argumentNames !== undefined && values.length > 1) {
          const obj: Record<string, unknown> = {};
          for (let i = 0; i < argumentNames.length; i++)
            obj[argumentNames[i]] = values[i];
          resolve(obj);
        } else {
          resolve(values[0]);
        }
      });
      if (isPromise(ReflectApply(original, this, args))) {
        process.emitWarning('Calling promisify on a function that returns a Promise is likely a mistake.',
                            'DeprecationWarning', 'DEP0174');
      }
    });
  }

  ObjectSetPrototypeOf(fn, ObjectGetPrototypeOf(original));

  ObjectDefineProperty(fn, kCustomPromisifiedSymbol, {
    __proto__: null,
    value: fn, enumerable: false, writable: false, configurable: true,
  });

  const descriptors = ObjectGetOwnPropertyDescriptors(original);
  const propertiesValues = ObjectValues(descriptors);
  for (let i = 0; i < propertiesValues.length; i++) {
    // We want to use null-prototype objects to not rely on globally mutable
    // %Object.prototype%.
    ObjectSetPrototypeOf(propertiesValues[i], null);
  }
  return ObjectDefineProperties(fn, descriptors);
}

promisify.custom = kCustomPromisifiedSymbol;

// As `ArrayPrototypeSplice(list, index, 1)`, faster: no array of the removed items.
function spliceOne<T>(list: T[], index: number): void {
  for (; index + 1 < list.length; index++)
    list[index] = list[index + 1];
  list.pop();
}

/** What `once` takes: whether the wrapper keeps giving back the first call's value. */
interface OnceOptions {
  preserveReturnValue?: boolean;
}

function once<This, Args extends unknown[], R>(callback: (this: This, ...args: Args) => R,
                                               { preserveReturnValue = false }: OnceOptions = kEmptyObject):
  (this: This, ...args: Args) => R | undefined {
  let called = false;
  let returnValue: R | undefined;
  return function(this: This, ...args: Args): R | undefined {
    if (called) return returnValue;
    called = true;
    const result = ReflectApply(callback, this, args);
    returnValue = preserveReturnValue ? result : undefined;
    return result;
  };
}

/**
 * Helper function to lazy-load an initialize-once value.
 * @template T Return value of initializer
 * @param {()=>T} initializer Initializer of the lazily loaded value.
 * @returns {()=>T}
 */
function getLazy<T>(initializer: () => T): () => T {
  let value: T | undefined;
  let initialized = false;
  return function() {
    if (initialized === false) {
      value = initializer();
      initialized = true;
    }
    return value as T;
  };
}

/**
 * `load`, which loads what a program comes to only by one of `names`: a property, an import or a
 * string it has. A program with none of them is built without it (`load_for` in
 * crates/vela-ir/src/reach.rs), so the names have to be all there are, also where other library
 * code calls it for the program.
 */
function loadFor<T>(_names: readonly string[], load: () => T): () => T {
  return load;
}
export { loadFor };

/**
 * Defines `key` on `obj` as an own data property (writable, enumerable, configurable),
 * whatever setters the prototype chain has.
 */
function setOwnProperty<T>(obj: object, key: PropertyKey, value: T): T {
  ObjectDefineProperty(obj, key, {
    __proto__: null,
    configurable: true,
    enumerable: true,
    value,
    writable: true,
  });
  return value;
}

/**
 * A reference to an object that is weak while nothing counts on it (refCount 0) and
 * strong while something does.
 */
class WeakReference<T extends object> {
  #weak: WeakRef<T>;
  // eslint-disable-next-line no-unused-private-class-members
  #strong: T | null = null;
  #refCount = 0;
  constructor(object: T) {
    this.#weak = new SafeWeakRef(object);
  }

  incRef(): number {
    this.#refCount++;
    if (this.#refCount === 1) {
      const derefed = this.#weak.deref();
      if (derefed !== undefined) {
        this.#strong = derefed;
      }
    }
    return this.#refCount;
  }

  decRef(): number {
    this.#refCount--;
    if (this.#refCount === 0) {
      this.#strong = null;
    }
    return this.#refCount;
  }

  get(): T | undefined {
    return this.#weak.deref();
  }
}

/**
 * Names `fn` `name`, or `[description]` for a symbol, as Node's internal/util does.
 */
function assignFunctionName<T extends Function>(
  name: string | symbol,
  fn: T,
  descriptor: PropertyDescriptor = kEmptyObject,
): T {
  let functionName: string;
  if (typeof name !== 'string') {
    const symbolDescription = SymbolPrototypeGetDescription(name);
    assert(symbolDescription !== undefined, 'Attempted to name function after descriptionless Symbol');
    functionName = `[${symbolDescription}]`;
  } else {
    functionName = name;
  }
  return ObjectDefineProperty(fn, 'name', {
    __proto__: null,
    writable: false,
    enumerable: false,
    configurable: true,
    ...ObjectGetOwnPropertyDescriptor(fn, 'name'),
    ...descriptor,
    value: functionName,
  });
}

// Returns the number of ones in the binary representation of the decimal
// number.
function countBinaryOnes(n: number): number {
  // Count the number of bits set in parallel, which is faster than looping
  n = n - ((n >>> 1) & 0x55555555);
  n = (n & 0x33333333) + ((n >>> 2) & 0x33333333);
  return ((n + (n >>> 4) & 0xF0F0F0F) * 0x1010101) >>> 24;
}

function getCIDR(address: string, netmask: string, family: string): string | null {
  let ones = 0;
  let split = '.';
  let range = 10;
  let groupLength = 8;
  let hasZeros = false;
  let lastPos = 0;

  if (family === 'IPv6') {
    split = ':';
    range = 16;
    groupLength = 16;
  }

  for (let i = 0; i < netmask.length; i++) {
    if (netmask[i] !== split) {
      if (i + 1 < netmask.length) {
        continue;
      }
      i++;
    }
    const part = StringPrototypeSlice(netmask, lastPos, i);
    lastPos = i + 1;
    if (part !== '') {
      if (hasZeros) {
        if (part !== '0') {
          return null;
        }
      } else {
        const binary = NumberParseInt(part, range);
        const binaryOnes = countBinaryOnes(binary);
        ones += binaryOnes;
        if (binaryOnes !== groupLength) {
          if (StringPrototypeIncludes(binary.toString(2), '01')) {
            return null;
          }
          hasZeros = true;
        }
      }
    }
  }

  return `${address}/${ones}`;
}

const experimentalWarnings: Set<string> = new SafeSet();
function emitExperimentalWarning(feature: string): void {
  if (experimentalWarnings.has(feature)) return;
  const msg = `${feature} is an experimental feature and might change at any time`;
  experimentalWarnings.add(feature);
  process.emitWarning(msg, 'ExperimentalWarning');
}

function sleep(msec: number): void {
  const validators: InternalValidators = lazyValidators();
  const validateUint32: typeof validators.validateUint32 = validators.validateUint32;
  validateUint32(msec, 'msec');
  hostSleep(msec);
}

const handleTypes = ['TCP', 'TTY', 'UDP', 'FILE', 'PIPE', 'UNKNOWN'];
function guessHandleType(fd: number): string {
  return handleTypes[handleType(fd)];
}

let cachedURL: URL | undefined;
let cachedCWD: string | undefined;

/** The working directory as a URL; the root when it is gone. */
function getCWDURL(): URL {
  const { sep } = require('node:path') as typeof import('node:path');
  const { pathToFileURL } = require('node:internal/url') as typeof import('node:internal/url');
  let cwd: string | undefined;
  try {
    cwd = process.cwd();
  } catch {
    cachedURL ??= pathToFileURL(sep);
  }
  if (cwd !== undefined && cwd !== cachedCWD) {
    cachedURL = pathToFileURL(cwd + sep);
    cachedCWD = cwd;
  }
  return cachedURL as URL;
}

/** https://heycam.github.io/webidl/#define-the-operations */
function defineOperation(target: object, name: string, method: Function): void {
  ObjectDefineProperty(target, name, {
    __proto__: null,
    writable: true,
    enumerable: true,
    configurable: true,
    value: method,
  });
}

/** https://heycam.github.io/webidl/#es-interfaces */
function exposeInterface(target: object, name: string, interfaceObject: Function): void {
  ObjectDefineProperty(target, name, {
    __proto__: null,
    writable: true,
    enumerable: false,
    configurable: true,
    value: interfaceObject,
  });
}

export {
  defineOperation,
  exposeInterface,
  getCWDURL,
  guessHandleType,
  assignFunctionName,
  emitExperimentalWarning,
  getCIDR,
  WeakReference,
  convertProcessSignalToExitCode,
  convertToValidSignal,
  customInspectSymbol,
  deprecate,
  deprecateInstantiation,
  deprecateProperty,
  pendingDeprecate,
  getLazy,
  defineLazyProperties,
  exoticProxies,
  encodingsMap,
  kIsEncodingSymbol,
  lazyDOMException,
  lazyDOMExceptionClass,
  getSystemErrorMap,
  getSystemErrorMessage,
  getSystemErrorName,
  decorateErrorStack,
  isError,
  join,
  kCustomPromisifyArgsSymbol as customPromisifyArgs,
  getDeprecationWarningEmitter,
  promisify,
  removeColors,
  isWindows,
  isMacOS,
  once,
  SideEffectFreeRegExpPrototypeExec,
  kEmptyObject,
  kEnumerableProperty,
  makeEnumerable,
  defineToStringTag,
  getConstructorOf,
  SideEffectFreeRegExpPrototypeSymbolReplace,
  SideEffectFreeRegExpPrototypeSymbolSplit,
  normalizeEncoding,
  setOwnProperty,
  spliceOne,
  sleep,
};
